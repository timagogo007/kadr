//! Explicit process-entry CLI. Never dispatch these arguments from IPC or from
//! the single-instance callback. Analysis never creates Kadr's private store.
use kadr_core::{catalog, diagnostics, engine::Engine};
use kadr_platform::{PlatformError, journal::JournalStore, windows};
use std::{
    ffi::OsString,
    fs::OpenOptions,
    io::Write,
    path::Path,
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};

struct UnavailableHistory;
impl JournalStore for UnavailableHistory {
    fn records(&self) -> kadr_platform::Result<Vec<Vec<u8>>> {
        Err(PlatformError::Unavailable)
    }
    fn append(&mut self, _: usize, _: &[u8]) -> kadr_platform::Result<()> {
        Err(PlatformError::Unavailable)
    }
}

pub(super) fn now() -> Result<u64, Box<dyn std::error::Error>> {
    Ok(u64::try_from(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
    )?)
}

fn rollback_all() -> Result<(), Box<dyn std::error::Error>> {
    let Some(store) = windows::PrivateStore::open_existing()? else {
        return Ok(());
    };
    let Some(mut journal) = store.journal_existing()? else {
        return Ok(());
    };
    let mut platform = windows::WindowsPlatform::for_locked_user(&store)?;
    let catalog = catalog::production()?;
    let now = now()?;
    let mut engine = Engine::new(&mut platform, &mut journal, &catalog);
    engine.recover_pending(now)?;
    let previews = engine.preview_rollback_all()?;
    engine.rollback_all(&previews, now)?;
    Ok(())
}

pub(super) fn collect(
    progress: impl FnMut(diagnostics::Step),
) -> Result<diagnostics::Analysis, Box<dyn std::error::Error>> {
    let mut platform = windows::WindowsPlatform::default();
    let catalog = catalog::production()?;
    let now = now()?;
    // Collect a valid snapshot even if the lock or user's store is unavailable.
    let store = windows::PrivateStore::open_existing().ok().flatten();
    let history = store
        .as_ref()
        .and_then(|store| store.journal_existing().ok().flatten());
    let snapshot = match (store.as_ref(), history) {
        (Some(store), Some(mut history)) => {
            let mut platform = windows::WindowsPlatform::for_locked_user(store)?;
            diagnostics::collect(&mut platform, &mut history, &catalog, now, progress)
        }
        _ => diagnostics::collect(
            &mut platform,
            &mut UnavailableHistory,
            &catalog,
            now,
            progress,
        ),
    };
    Ok(diagnostics::analyze(snapshot)?)
}

fn analyze(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let analysis = collect(|_| {})?;
    let report = serde_json::json!({
        "schema": 1, "snapshot": analysis.snapshot, "checks": analysis.checks,
        "findings": analysis.findings().collect::<Vec<_>>(),
    });
    let document = serde_json::to_vec_pretty(&report)?;
    // Explicit output file only. Refuse existing files, including symlinks; no
    // overwrite, mkdir, recovery, or output paths from an untrusted WebView.
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(&document)?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn run(args: &[OsString]) -> ExitCode {
    match args {
        [command] if command == "--rollback-all" => {
            if !windows::supports_desktop() {
                return ExitCode::from(3);
            }
            match rollback_all() {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            }
        }
        [command, flag, out] if command == "--analyze" && flag == "--json" && !out.is_empty() => {
            // Allow read-only automated analysis on a current x64 Server runner;
            // GUI and mutations require a supported Windows 11 client.
            if !windows::supports_windows_x64() {
                return ExitCode::from(3);
            }
            match analyze(Path::new(out)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            }
        }
        _ => ExitCode::from(2),
    }
}
