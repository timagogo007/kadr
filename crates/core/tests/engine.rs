use kadr_core::catalog::{Catalog, CatalogError, Effect, Kind, Operation, Risk, Tweak};
use kadr_core::engine::{Engine, EngineError, Execution, State, StepFailure};
use kadr_core::journal::{self, Event, JournalError, Outcome};
use kadr_platform::fake::{Failure, FakePlatform, MemoryJournal};
use kadr_platform::journal::{FileJournal, JournalStore};
use kadr_platform::{
    FileId, FileValue, PlatformError, PowerScheme, RegistryHive, RegistryKey, RegistryValue,
};

const FAKE_REG: &str = "fixture.registry_pair";
const FAKE_POWER: &str = "fixture.power";
const FAKE_FILE: &str = "fixture.file_attribute";
const SCHEME: PowerScheme = PowerScheme([7; 16]);
const FILE: FileId = FileId::FortniteUserSettings;

fn key(name: &str) -> RegistryKey {
    RegistryKey {
        hive: RegistryHive::InteractiveUser,
        subkey: r"Software\Kadr-Fake".into(),
        name: name.into(),
    }
}

fn desired() -> RegistryValue {
    RegistryValue {
        kind: 4,
        bytes: vec![1, 0, 0, 0],
    }
}
fn unusual() -> RegistryValue {
    RegistryValue {
        kind: 0xa1,
        bytes: vec![0, 0xff, 7, 0, 0, 0],
    }
}

fn fixture(id: &'static str, operations: Vec<Operation>) -> Tweak {
    Tweak {
        id,
        category: "test",
        subcategory: "test",
        name_key: "test.name",
        summary_key: "test.summary",
        details_key: "test.details",
        sources: &["https://example.invalid/fake-only"],
        kind: Kind::Auto,
        risk: Risk::Safe,
        effect: Effect::Low,
        flags: &[],
        operations,
    }
}

fn catalog() -> Catalog {
    Catalog::new([
        fixture(
            FAKE_REG,
            vec![
                Operation::RegistrySet(key("Setting"), desired()),
                Operation::RegistryDelete(key("Legacy")),
            ],
        ),
        fixture(FAKE_POWER, vec![Operation::PowerSchemeActivate(SCHEME)]),
        fixture(FAKE_FILE, vec![Operation::FileReadOnly(FILE, false)]),
    ])
    .unwrap()
}

#[derive(Clone, Copy, Debug)]
enum Initial {
    Default,
    Already,
    Different,
    Mixed,
}

fn platform(initial: Initial) -> FakePlatform {
    let mut fake = FakePlatform::default();
    if matches!(
        initial,
        Initial::Already | Initial::Different | Initial::Mixed
    ) {
        let already = matches!(initial, Initial::Already);
        let mixed = matches!(initial, Initial::Mixed);
        fake.state.scheme = if already {
            SCHEME
        } else {
            PowerScheme([2; 16])
        };
        fake.state.registry.insert(
            key("Setting"),
            if already || mixed {
                desired()
            } else {
                unusual()
            },
        );
        if !already {
            fake.state.registry.insert(key("Legacy"), unusual());
        }
        fake.state.files.insert(
            FILE,
            FileValue {
                bytes: b"\xef\xbb\xbf[Example]\r\nUnknown=1\r\n".to_vec(),
                read_only: !already,
            },
        );
    }
    fake.installed_schemes = vec![fake.state.scheme, SCHEME];
    fake
}

#[test]
fn every_fixture_round_trips_exactly_and_reapply_keeps_original_backup() {
    let catalog = catalog();
    for tweak in catalog.iter() {
        for initial in [
            Initial::Default,
            Initial::Already,
            Initial::Different,
            Initial::Mixed,
        ] {
            let mut store = MemoryJournal::default();
            let mut fake = platform(initial);
            let original = fake.state.clone();
            let mut engine = Engine::new(&mut fake, &mut store, &catalog);
            let preview = engine.detect(tweak.id).unwrap();
            if tweak.id == FAKE_FILE && matches!(initial, Initial::Default) {
                assert_eq!(preview.state, State::Unavailable);
                assert_eq!(
                    engine.apply(&preview, 1),
                    Err(PlatformError::Unavailable.into())
                );
            } else if matches!(initial, Initial::Already) {
                assert_eq!(preview.state, State::Applied);
                assert_eq!(engine.apply(&preview, 1), Ok(Execution::NoChange));
                assert_eq!(
                    engine.preview_revert(tweak.id),
                    Err(EngineError::NotApplied)
                );
            } else {
                assert_eq!(
                    engine.apply(&preview, 1),
                    Ok(Execution::Applied),
                    "{} {initial:?}",
                    tweak.id
                );
                assert_eq!(engine.verify(tweak.id), Ok(State::Applied));
                let applied = engine.detect(tweak.id).unwrap();
                assert_eq!(engine.apply(&applied, 2), Ok(Execution::NoChange));
                let undo = engine.preview_revert(tweak.id).unwrap();
                assert!(!undo.drifted);
                assert_eq!(engine.revert(&undo, false, 3), Ok(Execution::Reverted));
                assert_eq!(engine.verify(tweak.id), Ok(preview.state));
            }
            assert_eq!(fake.state, original);
            assert_eq!(
                store.entries.len(),
                if !matches!(initial, Initial::Already)
                    && !(tweak.id == FAKE_FILE && matches!(initial, Initial::Default))
                {
                    4
                } else {
                    0
                }
            );
        }
    }
}

#[test]
fn write_failures_and_ignored_writes_at_every_step_compensate() {
    let catalog = catalog();
    for tweak in catalog.iter() {
        for step in 1..=tweak.operations.len() {
            for failure in [
                Failure::WriteBefore,
                Failure::WriteAfter,
                Failure::IgnoreWrite,
            ] {
                let mut fake = platform(Initial::Different);
                let original = fake.state.clone();
                fake.fail_on(failure, step);
                let mut store = MemoryJournal::default();
                let mut engine = Engine::new(&mut fake, &mut store, &catalog);
                let preview = engine.detect(tweak.id).unwrap();
                let reason = if failure == Failure::IgnoreWrite {
                    StepFailure::Verify
                } else {
                    StepFailure::Platform(PlatformError::Injected)
                };
                assert_eq!(
                    engine.apply(&preview, 1),
                    Err(EngineError::Compensated(reason))
                );
                assert_eq!(
                    fake.state, original,
                    "{}: {failure:?} at step {step}",
                    tweak.id
                );
                let log = journal::load(&store, &catalog).unwrap();
                assert!(matches!(
                    log.records.last().unwrap().entry,
                    Event::Finished {
                        outcome: Outcome::Compensated,
                        ..
                    }
                ));
            }
        }
    }
}

#[test]
fn read_failures_during_apply_and_verification_compensate() {
    let catalog = catalog();
    for tweak in catalog.iter() {
        let n = tweak.operations.len();
        for offset in 1..=2 * n {
            let mut fake = platform(Initial::Different);
            let original = fake.state.clone();
            let mut store = MemoryJournal::default();
            let preview = Engine::new(&mut fake, &mut store, &catalog)
                .detect(tweak.id)
                .unwrap();
            fake.fail_on(Failure::Read, n + offset); // skip revalidating the preview
            let result = Engine::new(&mut fake, &mut store, &catalog).apply(&preview, 1);
            assert_eq!(
                result,
                Err(EngineError::Compensated(PlatformError::Injected.into()))
            );
            assert_eq!(fake.state, original);
        }
    }
}

#[test]
fn revert_failure_rolls_back_to_applied_state_and_can_retry() {
    let catalog = catalog();
    let mut fake = platform(Initial::Different);
    let original = fake.state.clone();
    let mut store = MemoryJournal::default();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let preview = engine.detect(FAKE_REG).unwrap();
    engine.apply(&preview, 1).unwrap();
    let applied = fake.state.clone();
    fake.fail_on(Failure::WriteAfter, 2);
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let undo = engine.preview_revert(FAKE_REG).unwrap();
    assert_eq!(
        engine.revert(&undo, false, 2),
        Err(EngineError::Compensated(PlatformError::Injected.into()))
    );
    assert_eq!(fake.state, applied);
    assert_eq!(
        Engine::new(&mut fake, &mut store, &catalog).revert(&undo, false, 3),
        Ok(Execution::Reverted)
    );
    assert_eq!(fake.state, original);
}

#[test]
fn apply_and_revert_reject_stale_previews_and_drift_needs_exact_consent() {
    let catalog = catalog();
    let mut fake = platform(Initial::Different);
    let mut store = MemoryJournal::default();
    let stale = Engine::new(&mut fake, &mut store, &catalog)
        .detect(FAKE_REG)
        .unwrap();
    fake.state.registry.remove(&key("Setting"));
    let original = fake.state.clone();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    assert_eq!(engine.apply(&stale, 1), Err(EngineError::StalePreview));
    let fresh = engine.detect(FAKE_REG).unwrap();
    assert_eq!(engine.apply(&fresh, 2), Ok(Execution::Applied));
    let before_drift = engine.preview_revert(FAKE_REG).unwrap();
    fake.state.registry.insert(key("Setting"), unusual());
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let drift = engine.detect(FAKE_REG).unwrap();
    assert_eq!(drift.state, State::Drifted);
    assert_eq!(engine.apply(&drift, 3), Err(EngineError::Drift));
    assert_eq!(
        engine.revert(&before_drift, true, 4),
        Err(EngineError::StalePreview)
    );
    let undo = engine.preview_revert(FAKE_REG).unwrap();
    assert!(undo.drifted);
    assert_eq!(engine.revert(&undo, false, 5), Err(EngineError::Drift));
    assert_eq!(engine.revert(&undo, true, 6), Ok(Execution::Reverted));
    assert_eq!(fake.state, original);
}

#[test]
fn reverting_skips_targets_kadr_never_wrote() {
    let catalog = catalog();
    let mut fake = platform(Initial::Mixed);
    let mut store = MemoryJournal::default();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let preview = engine.detect(FAKE_REG).unwrap();
    assert_eq!(preview.state, State::Partial);
    engine.apply(&preview, 1).unwrap();
    fake.state.registry.insert(key("Setting"), unusual());
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let undo = engine.preview_revert(FAKE_REG).unwrap();
    assert!(!undo.drifted);
    assert_eq!(undo.changes.len(), 1);
    engine.revert(&undo, false, 2).unwrap();
    assert_eq!(fake.state.registry.get(&key("Setting")), Some(&unusual()));
    assert_eq!(fake.state.registry.get(&key("Legacy")), Some(&unusual()));
}

#[test]
fn reverting_values_already_externally_restored_clears_the_active_intent() {
    let catalog = catalog();
    let mut fake = platform(Initial::Different);
    let original = fake.state.clone();
    let mut store = MemoryJournal::default();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let preview = engine.detect(FAKE_POWER).unwrap();
    engine.apply(&preview, 1).unwrap();
    fake.state = original;
    let writes = fake.writes();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let undo = engine.preview_revert(FAKE_POWER).unwrap();
    assert!(undo.drifted);
    engine.revert(&undo, true, 2).unwrap();
    assert_eq!(
        engine.preview_revert(FAKE_POWER),
        Err(EngineError::NotApplied)
    );
    assert_eq!(fake.writes(), writes);
}

#[test]
fn cannot_write_until_prepared_record_is_saved() {
    let catalog = catalog();
    let mut fake = platform(Initial::Different);
    let mut store = MemoryJournal {
        entries: Vec::new(),
        fail_next_append: true,
    };
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let preview = engine.detect(FAKE_REG).unwrap();
    assert_eq!(
        engine.apply(&preview, 1),
        Err(JournalError::Storage(PlatformError::Injected).into())
    );
    assert_eq!(fake.writes(), 0);
    assert!(store.entries.is_empty());
}

#[derive(Default)]
struct FinishFault {
    journal: MemoryJournal,
    persisted: bool,
}
impl JournalStore for FinishFault {
    fn records(&self) -> kadr_platform::Result<Vec<Vec<u8>>> {
        self.journal.records()
    }
    fn append(&mut self, sequence: usize, record: &[u8]) -> kadr_platform::Result<()> {
        if sequence == 1 {
            if self.persisted {
                self.journal.append(sequence, record)?;
            }
            return Err(PlatformError::Injected);
        }
        self.journal.append(sequence, record)
    }
}

#[test]
fn terminal_io_failure_is_reconciled_from_durable_history() {
    let catalog = catalog();
    for persisted in [false, true] {
        let mut fake = platform(Initial::Different);
        let original = fake.state.clone();
        let mut store = FinishFault {
            persisted,
            ..Default::default()
        };
        let mut engine = Engine::new(&mut fake, &mut store, &catalog);
        let preview = engine.detect(FAKE_REG).unwrap();
        assert_eq!(
            engine.apply(&preview, 1),
            Err(JournalError::Storage(PlatformError::Injected).into())
        );
        let mut engine = Engine::new(&mut fake, &mut store.journal, &catalog);
        let new_preview = engine.detect(FAKE_REG).unwrap();
        if persisted {
            assert_eq!(engine.apply(&new_preview, 2), Ok(Execution::NoChange));
            assert_eq!(engine.recover_pending(3), Ok(Execution::NoChange));
            let undo = engine.preview_revert(FAKE_REG).unwrap();
            engine.revert(&undo, false, 4).unwrap();
        } else {
            assert_eq!(engine.apply(&new_preview, 2), Err(EngineError::Pending(0)));
            assert_eq!(engine.recover_pending(3), Ok(Execution::Recovered));
            assert_eq!(
                engine.preview_revert(FAKE_REG),
                Err(EngineError::NotApplied)
            );
        }
        assert_eq!(fake.state, original);
    }
}

#[test]
fn incomplete_compensation_blocks_writes_and_recovery_will_not_clobber_drift() {
    let catalog = catalog();
    let mut fake = platform(Initial::Different);
    let mut store = MemoryJournal::default();
    fake.fail_on(Failure::WriteAfter, 1);
    fake.fail_on(Failure::WriteBefore, 2);
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let preview = engine.detect(FAKE_REG).unwrap();
    assert_eq!(
        engine.apply(&preview, 1),
        Err(EngineError::RecoveryFailed(PlatformError::Injected.into()))
    );
    fake.state.registry.remove(&key("Setting"));
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    assert_eq!(
        engine.recover_pending(2),
        Err(EngineError::RecoveryFailed(StepFailure::Stale))
    );
    let another = engine.detect(FAKE_POWER).unwrap();
    assert_eq!(engine.apply(&another, 3), Err(EngineError::Pending(0)));
    assert!(!fake.state.registry.contains_key(&key("Setting")));
}

#[test]
fn disk_records_survive_reopen_and_truncated_tail_blocks_mutation() {
    let catalog = catalog();
    let mut fake = platform(Initial::Different);
    let original = fake.state.clone();
    let dir = tempfile::tempdir().unwrap();
    let mut store = FileJournal::open(dir.path()).unwrap();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let preview = engine.detect(FAKE_REG).unwrap();
    engine.apply(&preview, 12).unwrap();
    let mut store = FileJournal::open(dir.path()).unwrap();
    let history = journal::load(&store, &catalog).unwrap();
    assert!(!history.truncated_tail);
    assert_eq!(history.records.len(), 2);
    assert_eq!(history.records[0].unix_ms, 12);
    assert_eq!(history.records[0].version, env!("CARGO_PKG_VERSION"));
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let undo = engine.preview_revert(FAKE_REG).unwrap();
    engine.revert(&undo, false, 23).unwrap();
    assert_eq!(fake.state, original);
    let tail = dir.path().join("00000000000000000004.json");
    std::fs::write(&tail, b"{\"schema\":1,").unwrap();
    let history = journal::load(&store, &catalog).unwrap();
    assert!(history.truncated_tail);
    assert_eq!(history.records.len(), 4);
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    assert_eq!(
        engine.apply(&preview, 34),
        Err(JournalError::TruncatedTail.into())
    );
    std::fs::rename(&tail, dir.path().join("00000000000000000005.json")).unwrap();
    assert_eq!(
        journal::load(&store, &catalog).unwrap_err(),
        JournalError::Storage(PlatformError::SequenceConflict)
    );
}

#[test]
fn journal_rejects_unknown_schema_and_role_inappropriate_or_unlisted_targets() {
    let catalog = catalog();
    let mut fake = platform(Initial::Different);
    let mut store = MemoryJournal::default();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let preview = engine.detect(FAKE_REG).unwrap();
    engine.apply(&preview, 1).unwrap();
    let row: serde_json::Value = serde_json::from_slice(&store.entries[0]).unwrap();
    let writes = fake.writes();
    for (field, value, error) in [
        ("schema", serde_json::json!(99), JournalError::Schema(99)),
        (
            "entry/deltas/0/target/registry/name",
            serde_json::json!("Unlisted"),
            JournalError::NotAllowed(0),
        ),
        (
            "entry/deltas/0/after",
            serde_json::json!({"registry": {"kind": 4,"bytes":[2,0,0,0]}}),
            JournalError::NotAllowed(0),
        ),
    ] {
        let mut mutated = row.clone();
        *mutated.pointer_mut(&format!("/{field}")).unwrap() = value;
        store.entries[0] = serde_json::to_vec(&mutated).unwrap();
        let result = Engine::new(&mut fake, &mut store, &catalog).apply(&preview, 2);
        assert_eq!(result, Err(error.into()));
        assert_eq!(fake.writes(), writes);
    }
}

#[test]
fn catalog_rejects_case_aliases_and_non_automatic_operations() {
    let one = fixture("test.one", vec![Operation::RegistryDelete(key("Actual"))]);
    let two = fixture("test.two", vec![Operation::RegistryDelete(key("actual"))]);
    assert!(matches!(
        Catalog::new([one.clone(), two]),
        Err(CatalogError::DuplicateTarget("test.two"))
    ));
    assert!(matches!(
        Catalog::new([one.clone(), one.clone()]),
        Err(CatalogError::Id("test.one"))
    ));
    assert!(matches!(
        Catalog::new([Tweak {
            kind: Kind::Guide,
            ..one
        }]),
        Err(CatalogError::Operations("test.one"))
    ));
}
