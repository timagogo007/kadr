use kadr_core::backup::{BackupError, CapturedValue, PortableTarget, Snapshot};
use kadr_core::catalog;
use kadr_core::engine::{Engine, EngineError, Execution};
use kadr_platform::fake::{FakePlatform, MemoryJournal};
use kadr_platform::{AcPowerMode, FileId, FileValue, PowerScheme};

fn fixture() -> FakePlatform {
    let mut fake = FakePlatform::default();
    fake.state.scheme = PowerScheme::BALANCED;
    fake.state.ac_mode = Some(AcPowerMode::Efficiency);
    fake.state.files.insert(
        FileId::FortniteUserSettings,
        FileValue {
            bytes: b"; original\r\n".to_vec(),
            read_only: true,
        },
    );
    fake
}

#[test]
fn capture_export_import_round_trip_is_read_only() {
    let catalog = catalog::production().unwrap();
    let mut fake = fixture();
    let before = fake.state.clone();
    let snapshot = Snapshot::capture(&catalog, &mut fake, "До настройки", 127).unwrap();
    let raw = snapshot.export().unwrap();
    assert_eq!(Snapshot::import(&catalog, &raw), Ok(snapshot.clone()));
    assert_eq!(snapshot.name(), "До настройки");
    assert_eq!(snapshot.captured_at_unix_ms(), 127);
    assert_eq!(snapshot.entries().len(), 6);
    assert_eq!(
        snapshot.entries()[2].target,
        PortableTarget::FortniteIniReadOnly
    );
    assert_eq!(
        snapshot.entries()[2].value,
        CapturedValue::ReadOnly(Some(true))
    );
    assert_eq!(fake.state, before);
    assert_eq!(fake.writes(), 0);
}

#[test]
fn unavailable_and_missing_are_separate() {
    let catalog = catalog::production().unwrap();
    let mut fake = FakePlatform::default();
    let snapshot = Snapshot::capture(&catalog, &mut fake, "Baseline", 0).unwrap();
    assert_eq!(snapshot.entries()[1].value, CapturedValue::Unavailable);
    assert_eq!(snapshot.entries()[2].value, CapturedValue::ReadOnly(None));
}

#[test]
fn import_rejects_wrong_type_extra_targets_and_future_schema() {
    let catalog = catalog::production().unwrap();
    let mut fake = fixture();
    let raw = Snapshot::capture(&catalog, &mut fake, "Baseline", 0)
        .unwrap()
        .export()
        .unwrap();
    let original: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    for (updated, error) in [
        (("schema", 255.into()), BackupError::Schema),
        (("name", "\n".into()), BackupError::Name),
        (("raw_path", "unexpected".into()), BackupError::Format),
    ] {
        let mut modified = original.clone();
        modified[updated.0] = updated.1;
        assert_eq!(
            Snapshot::import(&catalog, &serde_json::to_vec(&modified).unwrap()),
            Err(error)
        );
    }
    let read_only = original["entries"][2].clone();
    let mut bad_type = read_only.clone();
    bad_type["target"] = "active_power_scheme".into();
    let mut raw_target = read_only.clone();
    raw_target["target"] = serde_json::json!({"registry": {"path": "arbitrary"}});
    for (entry, error) in [
        (read_only, BackupError::NotAllowed),
        (bad_type, BackupError::NotAllowed),
        (raw_target, BackupError::Format),
    ] {
        let mut modified = original.clone();
        modified["entries"].as_array_mut().unwrap().push(entry);
        assert_eq!(
            Snapshot::import(&catalog, &serde_json::to_vec(&modified).unwrap()),
            Err(error)
        );
    }
    assert_eq!(
        Snapshot::import(&catalog, &vec![0; 65_537]),
        Err(BackupError::Size)
    );
    assert_eq!(fake.writes(), 0);
}

#[test]
fn whole_rollback_uses_private_journal_and_refuses_drift() {
    let catalog = catalog::production().unwrap();
    let mut fake = fixture();
    let original = fake.state.clone();
    let mut store = MemoryJournal::default();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    for id in ["power.mode_best", "fn.ini_readonly_fix"] {
        let preview = engine.detect(id).unwrap();
        assert_eq!(engine.apply(&preview, 0), Ok(Execution::Applied));
    }
    let preview = engine.preview_rollback_all().unwrap();
    assert_eq!(preview[0].tweak, "fn.ini_readonly_fix");
    assert_eq!(preview[1].tweak, "power.mode_best");
    fake.state.ac_mode = Some(AcPowerMode::Balanced);
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    assert_eq!(
        engine.rollback_all(&preview, 1),
        Err(EngineError::StalePreview)
    );
    let drift = engine.preview_rollback_all().unwrap();
    assert_eq!(engine.rollback_all(&drift, 1), Err(EngineError::Drift));
    assert_eq!(fake.writes(), 2);
    fake.state.ac_mode = Some(AcPowerMode::Performance);
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    assert_eq!(engine.rollback_all(&preview, 2), Ok(2));
    assert!(engine.preview_rollback_all().unwrap().is_empty());
    assert_eq!(fake.state, original);
}

#[test]
fn initial_snapshot_is_persisted_once_and_never_silently_replaced() {
    use kadr_core::backup::{BaselineError, ensure_initial};
    use kadr_platform::journal::{FileJournal, JournalStore};
    let catalog = catalog::production().unwrap();
    let mut fake = fixture();
    let path = tempfile::tempdir().unwrap();
    let first = {
        let mut store = FileJournal::open(path.path()).unwrap();
        ensure_initial(&catalog, &mut fake, &mut store, 10).unwrap()
    };
    let mut store = FileJournal::open(path.path()).unwrap();
    fake.state.ac_mode = Some(AcPowerMode::Performance);
    assert_eq!(
        ensure_initial(&catalog, &mut fake, &mut store, 11),
        Ok(first)
    );
    assert_eq!(store.records().unwrap().len(), 1);
    std::fs::write(path.path().join("00000000000000000000.json"), b"{").unwrap();
    assert_eq!(
        ensure_initial(&catalog, &mut fake, &mut store, 12),
        Err(BaselineError::Backup(BackupError::Format))
    );
    assert_eq!(store.records().unwrap(), vec![b"{".to_vec()]);
    assert_eq!(fake.writes(), 0);
}

#[test]
fn old_initial_snapshot_remains_readable_without_authorizing_driver_targets() {
    let catalog = catalog::production().unwrap();
    let raw = Snapshot::capture(&catalog, &mut fixture(), "Baseline", 0)
        .unwrap()
        .export()
        .unwrap();
    let mut snapshot: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    snapshot["entries"].as_array_mut().unwrap().truncate(3);
    let old = Snapshot::import(&catalog, &serde_json::to_vec(&snapshot).unwrap()).unwrap();
    assert_eq!(old.entries().len(), 3);
}
