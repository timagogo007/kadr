//! Desktop IPC for observation and reviewed power changes. No payload can name a
//! native target, path, command line, or value used to mutate Windows.
use kadr_core::{
    backup, catalog,
    diagnostics::{self, Analysis, Step},
    engine::{Engine, EngineError, Execution, Preview, RevertPreview, State},
    journal::{self, Action, Delta, Event, Outcome},
    ping,
    preferences::{Preferences, Theme},
};
use kadr_platform::{
    AcPowerMode, LocalLink, PlatformError, PowerScheme, Processes, Target, Value as NativeValue,
    journal::JournalStore,
    windows::{LocalProbe, PrivateStore, WindowsPlatform},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use tauri::{Manager, WebviewWindow, ipc::Channel, window::Color};

const UNAVAILABLE: &str = "unavailable";

#[derive(Default)]
pub(super) struct Desktop {
    settings: Mutex<Preferences>,
    scans: Mutex<(Option<Analysis>, Option<Analysis>)>,
    scanning: AtomicBool,
    plan: Mutex<Option<StoredPlan>>,
    sequence: AtomicU64,
}

pub(super) fn open(app: &tauri::App) -> tauri::Result<()> {
    let stored = PrivateStore::open_existing()
        .ok()
        .flatten()
        .and_then(|store| store.read_settings().ok().flatten());
    let settings = Preferences::decode(stored.as_deref());
    app.manage(Desktop {
        settings: Mutex::new(settings),
        ..Desktop::default()
    });
    let config = app
        .config()
        .app
        .windows
        .first()
        .ok_or(tauri::Error::WindowNotFound)?;
    let (theme, bg) = theme(settings.theme);
    // The script contains only typed Preferences, serialized from closed enums.
    // At document start the root element may not exist yet.
    let init = format!(
        r#"
        (() => {{
        const settings = {};
        Object.defineProperty(window, '__KADR_INITIAL__', {{ value: settings }});
        const paint = () => {{ if (!document.documentElement) return false;
          document.documentElement.dataset.theme = settings.theme;
          document.documentElement.lang = settings.language;
          return true;
        }};
        if (!paint()) {{ const watch = new MutationObserver(() => {{ if (paint()) watch.disconnect(); }});
          watch.observe(document, {{ childList: true }});
        }}
        }})();
    "#,
        json!(settings)
    );
    tauri::WebviewWindowBuilder::from_config(app, config)?
        .initialization_script(init)
        .on_navigation(|url| {
            (url.scheme() == "http"
                && url.host_str() == Some("tauri.localhost")
                && url.port().is_none())
                || (url.scheme() == "http"
                    && url.host_str() == Some("127.0.0.1")
                    && url.port() == Some(1420)
                    && tauri::is_dev())
        })
        .background_color(bg)
        .theme(Some(theme))
        .build()?;
    super::startup::start();
    Ok(())
}

fn theme(theme: Theme) -> (tauri::Theme, Color) {
    match theme {
        Theme::Dark => (tauri::Theme::Dark, Color(20, 20, 21, 255)),
        Theme::Light => (tauri::Theme::Light, Color(250, 250, 250, 255)),
    }
}

#[tauri::command]
pub(super) fn bootstrap(state: tauri::State<'_, Desktop>) -> Result<Value, &'static str> {
    let catalog = catalog::production().map_err(|_| UNAVAILABLE)?;
    let catalog: Vec<_> = catalog.iter().map(|t| json!({
        "id": t.id, "category": t.category, "subcategory": t.subcategory,
        "kind": t.kind, "risk": t.risk, "effect": t.effect, "flags": t.flags, "sources": t.sources,
        "can_write": opposite(t.id).is_ok(),
    })).collect();
    let settings = *state.settings.lock().map_err(|_| UNAVAILABLE)?;
    Ok(
        json!({ "version": env!("CARGO_PKG_VERSION"), "catalog": catalog, "settings": settings, "can_write": true }),
    )
}

#[tauri::command]
pub(super) async fn save_settings(
    window: WebviewWindow,
    settings: Preferences,
) -> Result<Preferences, &'static str> {
    if !settings.supported() {
        return Err(UNAVAILABLE);
    }
    let saved =
        tauri::async_runtime::spawn_blocking(move || -> Result<Preferences, &'static str> {
            let store = PrivateStore::open_or_create().map_err(|_| UNAVAILABLE)?;
            let bytes = serde_json::to_vec(&settings).map_err(|_| UNAVAILABLE)?;
            store.write_settings(&bytes).map_err(|_| UNAVAILABLE)?;
            Ok(settings)
        })
        .await
        .map_err(|_| UNAVAILABLE)??;
    *window
        .state::<Desktop>()
        .settings
        .lock()
        .map_err(|_| UNAVAILABLE)? = saved;
    let (theme, bg) = theme(saved.theme);
    // The app settings were already committed. Do not roll back the WebView
    // theme if the native title bar cannot update on this Windows build.
    let _ = window.set_theme(Some(theme));
    let _ = window.set_background_color(Some(bg));
    Ok(saved)
}

struct ScanGuard<'a>(&'a AtomicBool);
impl Drop for ScanGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[tauri::command]
pub(super) async fn analyze_pc(
    window: WebviewWindow,
    on_progress: Channel<Step>,
) -> Result<Value, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = window.state::<Desktop>();
        if state.scanning.swap(true, Ordering::AcqRel) {
            return Err(UNAVAILABLE);
        }
        let _guard = ScanGuard(&state.scanning);
        let analysis = super::cli::collect(|step| {
            let _ = on_progress.send(step);
        })
        .map_err(|_| UNAVAILABLE)?;
        let mut scans = state.scans.lock().map_err(|_| UNAVAILABLE)?;
        let diff = scans
            .0
            .as_ref()
            .map(|previous| diagnostics::compare(scans.1.as_ref(), previous, &analysis));
        let response = json!({ "analysis": analysis, "diff": diff });
        scans.1 = scans.0.replace(analysis);
        Ok(response)
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

fn can_measure() -> Result<(), &'static str> {
    match WindowsPlatform::default().fortnite_running() {
        Ok(false) => Ok(()),
        Ok(true) => Err("game_running"),
        Err(_) => Err(UNAVAILABLE),
    }
}

#[tauri::command]
pub(super) async fn measure_epic(
    window: WebviewWindow,
    on_reading: Channel<Value>,
) -> Result<ping::RegionalReport, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = window.state::<Desktop>();
        if state.scanning.swap(true, Ordering::AcqRel) {
            return Err(UNAVAILABLE);
        }
        let _guard = ScanGuard(&state.scanning);
        can_measure()?;
        Ok(ping::test_epic(WindowsPlatform::default, |reading| {
            let _ = on_reading.send(json!(reading));
        }))
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

#[derive(Serialize)]
pub(super) struct LocalReport {
    link: Option<LocalLink>,
    gateway: ping::Sample,
    gateway_warning: bool,
    traffic_warning: bool,
}

#[tauri::command]
pub(super) async fn measure_local(
    window: WebviewWindow,
    on_link: Channel<Option<LocalLink>>,
) -> Result<LocalReport, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = window.state::<Desktop>();
        if state.scanning.swap(true, Ordering::AcqRel) {
            return Err(UNAVAILABLE);
        }
        let _guard = ScanGuard(&state.scanning);
        can_measure()?;
        let probe = LocalProbe::open().ok();
        let mut link = probe.as_ref().and_then(|p| p.sample_link().ok());
        let _ = on_link.send(link.clone());
        let mut gateway = ping::measure(
            probe
                .as_ref()
                .ok_or(PlatformError::Unavailable)
                .and_then(LocalProbe::open_gateway),
        );
        if !probe.as_ref().is_some_and(LocalProbe::is_current) {
            link = None;
            gateway = ping::Sample::Unavailable;
        }
        Ok(LocalReport {
            traffic_warning: ping::traffic_warning(
                link.as_ref().and_then(|item| item.traffic_bytes_per_second),
            ),
            gateway_warning: gateway.gateway_warning(),
            link,
            gateway,
        })
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

fn guid(PowerScheme(bytes): PowerScheme) -> String {
    let hex = format!("{:032x}", u128::from_be_bytes(bytes));
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

fn present(value: &NativeValue) -> Option<Value> {
    let id = match value {
        NativeValue::ActivePowerScheme(PowerScheme::BALANCED) => "balanced",
        NativeValue::ActivePowerScheme(PowerScheme::HIGH_PERFORMANCE) => "high_performance",
        NativeValue::ActivePowerScheme(scheme) => {
            return Some(json!({ "kind": "literal", "value": guid(*scheme) }));
        }
        NativeValue::ConfiguredAcPowerMode(AcPowerMode::Efficiency) => "best_efficiency",
        NativeValue::ConfiguredAcPowerMode(AcPowerMode::Balanced) => "balanced",
        NativeValue::ConfiguredAcPowerMode(AcPowerMode::Performance) => "best_performance",
        NativeValue::FileReadOnly(Some(true)) => "on",
        NativeValue::FileReadOnly(Some(false)) => "off",
        NativeValue::FileReadOnly(None) => "absent",
        NativeValue::Registry(_) => return None,
    };
    Some(json!({ "kind": "label", "id": id }))
}

fn change(delta: &Delta) -> Option<Value> {
    let target = match delta.target {
        Target::ActivePowerScheme => "active_power_scheme",
        Target::ConfiguredAcPowerMode => "configured_ac_power_mode",
        Target::FileReadOnly(_) => "file_read_only",
        Target::Registry(_) => return None,
    };
    Some(
        json!({ "target": target, "before": present(&delta.before)?, "after": present(&delta.after)? }),
    )
}

#[tauri::command]
pub(super) async fn get_history() -> Result<Value, &'static str> {
    tauri::async_runtime::spawn_blocking(|| {
        let empty = |baseline| json!({ "rows": [], "baseline": baseline, "incomplete": false });
        let Some(store) = PrivateStore::open_existing().map_err(|_| UNAVAILABLE)? else { return Ok(empty(false)) };
        let catalog = catalog::production().map_err(|_| UNAVAILABLE)?;
        let baseline = store.baseline_existing().ok().flatten().and_then(|baseline| baseline.records().ok())
            .is_some_and(|rows| matches!(rows.as_slice(), [bytes] if backup::Snapshot::import(&catalog, bytes).is_ok()));
        let Some(log) = store.journal_existing().map_err(|_| UNAVAILABLE)? else { return Ok(empty(baseline)) };
        let history = journal::load(&log, &catalog).map_err(|_| UNAVAILABLE)?;
        let mut rows = Vec::new();
        for record in history.records.iter().rev() {
            if let Event::Finished { prepared, outcome: Outcome::Verified } = record.entry
                && let Some(preparation) = history.records.get(prepared)
                && let Event::Prepared { action, tweak, deltas } = &preparation.entry {
                let changes = deltas.iter().map(change).collect::<Option<Vec<_>>>().ok_or(UNAVAILABLE)?;
                rows.push(json!({ "id": tweak, "changes": changes, "sequence": prepared, "when": record.unix_ms,
                    "action": match action { Action::Apply => "apply", Action::Revert => "revert" },
                    "active": history.active_sequence(prepared) }));
            }
        }
        Ok(json!({ "rows": rows, "baseline": baseline, "incomplete": history.incomplete() }))
    }).await.map_err(|_| UNAVAILABLE)?
}

const HIGH: &str = "power.high_performance";
const MODE: &str = "power.mode_best";

fn opposite(id: &str) -> Result<&'static str, &'static str> {
    match id {
        HIGH => Ok(MODE),
        MODE => Ok(HIGH),
        _ => Err(UNAVAILABLE),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Options {
    game_settings: bool,
    visual_changes: bool,
}

struct StoredPlan {
    token: String,
    previews: PlanPreviews,
}

enum PlanPreviews {
    Apply(Vec<Preview>),
    Revert(Vec<RevertPreview>),
}

fn deltas(values: &[Delta]) -> Result<Vec<Value>, &'static str> {
    values
        .iter()
        .map(change)
        .collect::<Option<Vec<_>>>()
        .ok_or(UNAVAILABLE)
}

fn remember(state: &Desktop, previews: PlanPreviews) -> Result<Value, &'static str> {
    let (action, rows) = match &previews {
        PlanPreviews::Apply(items) => ("apply", items.iter().map(|item| Ok(json!({
            "id": item.tweak, "changes": deltas(&item.changes)?,
        }))).collect::<Result<Vec<_>, &'static str>>()?),
        PlanPreviews::Revert(items) => ("revert", items.iter().map(|item| Ok(json!({
            "id": item.tweak, "changes": deltas(&item.changes)?, "drifted": item.drifted,
        }))).collect::<Result<Vec<_>, &'static str>>()?),
    };
    let token = state.sequence.fetch_add(1, Ordering::Relaxed).to_string();
    let response = json!({ "token": token, "action": action, "rows": rows });
    *state.plan.lock().map_err(|_| UNAVAILABLE)? = Some(StoredPlan { token, previews });
    Ok(response)
}

#[tauri::command]
pub(super) async fn preview_apply(
    window: WebviewWindow,
    ids: Vec<String>,
    bulk: bool,
    options: Options,
) -> Result<Value, &'static str> {
    // Only the native power adapters are cleared for GUI writes. Never route
    // a guide, registry key, file path or a generic catalog target to a setter.
    let [id] = ids.as_slice() else {
        return Err(if ids.len() > 1 {
            "power_conflict"
        } else {
            UNAVAILABLE
        });
    };
    let alternative = opposite(id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = window.state::<Desktop>();
        let scans = state.scans.lock().map_err(|_| UNAVAILABLE)?;
        let scan = scans.0.as_ref().ok_or(UNAVAILABLE)?;
        let store = PrivateStore::open_existing()
            .map_err(|_| UNAVAILABLE)?
            .ok_or(UNAVAILABLE)?;
        store
            .require_single_profile()
            .map_err(|_| "profile_conflict")?;
        let mut platform = WindowsPlatform::for_locked_user(&store).map_err(|_| UNAVAILABLE)?;
        let mut log = store.journal().map_err(|_| UNAVAILABLE)?;
        let catalog = catalog::production().map_err(|_| UNAVAILABLE)?;
        let history = journal::load(&log, &catalog).map_err(|_| UNAVAILABLE)?;
        if history.incomplete() || history.is_active(alternative) {
            return Err("power_conflict");
        }
        let mut engine = Engine::new(&mut platform, &mut log, &catalog);
        let preview = engine.detect(&ids[0]).map_err(|_| UNAVAILABLE)?;
        if !matches!(preview.state, State::NotApplied | State::Partial) {
            return Err(UNAVAILABLE);
        }
        if bulk
            && catalog::select_safe(
                &catalog,
                std::slice::from_ref(&preview),
                &scan.diagnosed_repairs(),
                catalog::SelectionOptions {
                    game_settings: options.game_settings,
                    visual_changes: options.visual_changes,
                },
            )
            .is_empty()
        {
            return Err(UNAVAILABLE);
        }
        remember(&state, PlanPreviews::Apply(vec![preview]))
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

#[tauri::command]
pub(super) async fn preview_revert(
    window: WebviewWindow,
    id: Option<String>,
) -> Result<Value, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = PrivateStore::open_existing()
            .map_err(|_| UNAVAILABLE)?
            .ok_or(UNAVAILABLE)?;
        let mut platform = WindowsPlatform::for_locked_user(&store).map_err(|_| UNAVAILABLE)?;
        let mut log = store
            .journal_existing()
            .map_err(|_| UNAVAILABLE)?
            .ok_or(UNAVAILABLE)?;
        let catalog = catalog::production().map_err(|_| UNAVAILABLE)?;
        if journal::load(&log, &catalog)
            .map_err(|_| UNAVAILABLE)?
            .incomplete()
        {
            return Err(UNAVAILABLE);
        }
        let mut engine = Engine::new(&mut platform, &mut log, &catalog);
        let previews = match id {
            Some(id) => {
                opposite(&id)?;
                vec![engine.preview_revert(&id).map_err(|_| UNAVAILABLE)?]
            }
            None => engine.preview_rollback_all().map_err(|_| UNAVAILABLE)?,
        };
        for preview in &previews {
            opposite(&preview.tweak)?;
        }
        remember(&window.state::<Desktop>(), PlanPreviews::Revert(previews))
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

fn engine_reason(error: EngineError) -> &'static str {
    match error {
        EngineError::StalePreview => "stale",
        EngineError::Drift => "external_change",
        EngineError::Compensated(_) => "compensated",
        EngineError::Pending(_) | EngineError::RecoveryFailed(_) => "pending",
        _ => UNAVAILABLE,
    }
}

#[tauri::command]
pub(super) async fn execute_plan(
    window: WebviewWindow,
    token: String,
    ids: Vec<String>,
    confirm_drift: bool,
    on_progress: Channel<String>,
) -> Result<Value, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = window.state::<Desktop>();
        // Hold the scan gate until preview consumption AND post-write refresh.
        if state.scanning.swap(true, Ordering::AcqRel) { return Err(UNAVAILABLE) }
        let _guard = ScanGuard(&state.scanning);
        let stored = state.plan.lock().map_err(|_| UNAVAILABLE)?.take().ok_or(UNAVAILABLE)?;
        let [id] = ids.as_slice() else { return Err(UNAVAILABLE) };
        let alternative = opposite(id)?;
        if stored.token != token || !match &stored.previews {
            PlanPreviews::Apply(items) => items.iter().any(|item| item.tweak == *id),
            PlanPreviews::Revert(items) => items.iter().any(|item| item.tweak == *id),
        } { return Err(UNAVAILABLE) }
        let now = super::cli::now().map_err(|_| UNAVAILABLE)?;
        let catalog = catalog::production().map_err(|_| UNAVAILABLE)?;
        let (result, local_snapshot) = {
            let store = PrivateStore::open_existing().map_err(|_| UNAVAILABLE)?.ok_or(UNAVAILABLE)?;
            let mut platform = WindowsPlatform::for_locked_user(&store).map_err(|_| UNAVAILABLE)?;
            let mut log = store.journal().map_err(|_| UNAVAILABLE)?;
            let history = journal::load(&log, &catalog).map_err(|_| UNAVAILABLE)?;
            if history.incomplete() { return Err(UNAVAILABLE) }
            let _ = on_progress.send(id.clone());
            let result = match stored.previews {
                PlanPreviews::Apply(items) => {
                    store.require_single_profile().map_err(|_| "profile_conflict")?;
                    if history.is_active(alternative) { return Err("power_conflict") }
                    let mut baseline = store.baseline().map_err(|_| UNAVAILABLE)?;
                    let initial = backup::ensure_initial(&catalog, &mut platform, &mut baseline, now).map_err(|_| UNAVAILABLE)?;
                    let expected = items.iter().find(|item| item.tweak == *id).ok_or(UNAVAILABLE)?;
                    let target = if id == HIGH { backup::PortableTarget::ActivePowerScheme } else { backup::PortableTarget::ConfiguredAcPowerMode };
                    if !initial.entries().iter().any(|entry| entry.target == target && entry.value != backup::CapturedValue::Unavailable) {
                        return Err(UNAVAILABLE);
                    }
                    Engine::new(&mut platform, &mut log, &catalog).apply(expected, now)
                }
                PlanPreviews::Revert(items) => {
                    let expected = items.iter().find(|item| item.tweak == *id).ok_or(UNAVAILABLE)?;
                    Engine::new(&mut platform, &mut log, &catalog).revert(expected, confirm_drift, now)
                }
            };
            let mut scans = state.scans.lock().map_err(|_| UNAVAILABLE)?;
            let analysis = if let Some(previous) = scans.0.as_ref() {
                let mut snapshot = previous.snapshot.clone();
                // Update only the facts actually collected again under the lock.
                use kadr_platform::DiagnosticSettings;
                snapshot.power = platform.power_details().into();
                diagnostics::refresh_tweak_status(&mut snapshot, &mut platform, &mut log, &catalog);
                diagnostics::analyze(snapshot).ok()
            } else { None };
            if let Some(updated) = analysis.as_ref() { scans.0 = Some(updated.clone()); }
            (result, analysis)
        };
        let (status, reason) = match result {
            Ok(Execution::Applied) => ("applied", None),
            Ok(Execution::Reverted) => ("reverted", None),
            Ok(_) => ("skipped", None),
            Err(error) => ("failed", Some(engine_reason(error))),
        };
        let preferences = state.settings.lock().map_err(|_| UNAVAILABLE)?;
        let restore = if status == "applied" && preferences.restore_point { Some("unavailable") } else { None };
        Ok(json!({ "batch": { "results": [{ "id": id, "status": status, "reason": reason }], "reboot": false, "restore": restore }, "analysis": local_snapshot }))
    }).await.map_err(|_| UNAVAILABLE)?
}

#[tauri::command]
pub(super) async fn export_report(window: WebviewWindow) -> Result<bool, &'static str> {
    let owner = window.hwnd().map_err(|_| UNAVAILABLE)?.0 as isize;
    tauri::async_runtime::spawn_blocking(move || {
        use diagnostics::{Outcome, Severity};
        use kadr_core::preferences::Language;
        use std::{collections::BTreeMap, fmt::Write};
        let state = window.state::<Desktop>();
        let language = state.settings.lock().map_err(|_| UNAVAILABLE)?.language;
        let (locale, copy) = match language {
            Language::En => (
                diagnostics::Language::English,
                include_str!("../locales/report.en.json"),
            ),
            Language::Ru => (
                diagnostics::Language::Russian,
                include_str!("../locales/report.ru.json"),
            ),
        };
        let copy: BTreeMap<String, String> = serde_json::from_str(copy).map_err(|_| UNAVAILABLE)?;
        let text = |key| copy.get(key).map(String::as_str).ok_or(UNAVAILABLE);
        let rules = diagnostics::rule_copy(locale).map_err(|_| UNAVAILABLE)?;
        let document = {
            let scans = state.scans.lock().map_err(|_| UNAVAILABLE)?;
            let scan = scans.0.as_ref().ok_or(UNAVAILABLE)?;
            let mut document = format!("{}\r\n\r\n", text("title")?);
            let checked = scan
                .checks
                .iter()
                .filter(|c| matches!(c.outcome, Outcome::Finding(_) | Outcome::Healthy(_)))
                .count();
            let unknown = scan
                .checks
                .iter()
                .filter(|c| c.outcome == Outcome::Unknown)
                .count();
            let count = text("counts")?
                .replace("{checked}", &checked.to_string())
                .replace("{unknown}", &unknown.to_string())
                .replace(
                    "{skipped}",
                    &(scan.checks.len() - checked - unknown).to_string(),
                );
            write!(document, "{count}\r\n\r\n").map_err(|_| UNAVAILABLE)?;
            if scan.findings().next().is_none() {
                write!(document, "{}\r\n", text("none")?).map_err(|_| UNAVAILABLE)?;
            }
            // Render only bundled prose and scalar counts. Do not export raw
            // observations, names, paths, hardware IDs, or addresses.
            for finding in scan.findings() {
                let label = match finding.severity {
                    Severity::Problem => "problem",
                    Severity::WorthFixing => "worth_fixing",
                    Severity::GoodToKnow => "good_to_know",
                };
                let info = rules.get(&finding.id).ok_or(UNAVAILABLE)?;
                write!(
                    document,
                    "{} · {}\r\n{}\r\n\r\n",
                    text(label)?,
                    info.title,
                    info.detail
                )
                .map_err(|_| UNAVAILABLE)?;
            }
            document
        };
        kadr_platform::windows::save_report(owner, text("save")?, document.as_bytes())
            .map_err(|_| UNAVAILABLE)
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}
