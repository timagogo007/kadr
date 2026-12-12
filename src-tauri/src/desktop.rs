//! Read-only desktop IPC for system settings. No WebView payload can name a
//! native target, path, command line, or value used to mutate Windows.
use kadr_core::{
    backup, catalog,
    diagnostics::{self, Analysis, Step},
    journal::{self, Action, Delta, Event, Outcome},
    preferences::{Preferences, Theme},
};
use kadr_platform::{
    AcPowerMode, PowerScheme, Target, Value as NativeValue, journal::JournalStore,
    windows::PrivateStore,
};
use serde_json::{Value, json};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use tauri::{Manager, WebviewWindow, ipc::Channel, window::Color};

const UNAVAILABLE: &str = "unavailable";

#[derive(Default)]
pub(super) struct Desktop {
    settings: Mutex<Preferences>,
    scans: Mutex<(Option<Analysis>, Option<Analysis>)>,
    scanning: AtomicBool,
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
    })).collect();
    let settings = *state.settings.lock().map_err(|_| UNAVAILABLE)?;
    Ok(
        json!({ "version": env!("CARGO_PKG_VERSION"), "catalog": catalog, "settings": settings, "can_write": false }),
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
    let saved = tauri::async_runtime::spawn_blocking(move || {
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
