//! Initialize the immutable baseline without blocking WebView startup. Never
//! recover or apply a tweak on startup; the first write entry point must also
//! ensure the baseline under the same lock or fail closed.
use kadr_core::{backup, catalog};
use kadr_platform::windows::{PrivateStore, WindowsPlatform};

fn initialize_baseline() -> Result<(), Box<dyn std::error::Error>> {
    let store = PrivateStore::open_or_create()?;
    let mut platform = WindowsPlatform::for_locked_user(&store)?;
    let _journal = store.journal()?;
    let mut baseline = store.baseline()?;
    let catalog = catalog::production()?;
    backup::ensure_initial(&catalog, &mut platform, &mut baseline, super::cli::now()?)?;
    Ok(())
}

pub(super) fn start() {
    // No thread or polling persists in idle. The UI can display this failure
    // as an unavailable baseline when the real command layer is connected.
    let _ = std::thread::Builder::new()
        .name("kadr-baseline".into())
        .spawn(|| {
            if let Err(error) = initialize_baseline() {
                eprintln!("Initial backup is unavailable: {error}");
            }
        });
}
