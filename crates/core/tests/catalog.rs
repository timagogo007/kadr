use kadr_core::catalog::{self, Catalog, Kind};
use kadr_core::diagnostics::Language;
use kadr_core::engine::{Engine, Execution, State};
use kadr_platform::fake::{Failure, FakePlatform, MemoryJournal};
use kadr_platform::{AcPowerMode, PowerScheme};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn copy_covers_every_catalog_row_in_both_languages() {
    let catalog = catalog::production().unwrap();
    for language in [Language::English, Language::Russian] {
        let copy: BTreeMap<String, String> =
            serde_json::from_str(catalog::copy_json(language)).unwrap();
        let expected: BTreeSet<_> = catalog
            .iter()
            .flat_map(|t| [t.name_key, t.summary_key, t.details_key])
            .collect();
        assert_eq!(
            copy.keys().map(String::as_str).collect::<BTreeSet<_>>(),
            expected
        );
        for t in catalog.iter() {
            assert!(t.sources.iter().all(|s| s.starts_with("https://")));
            assert!(copy[t.summary_key].chars().count() <= 80, "{}", t.id);
            for key in [t.name_key, t.summary_key, t.details_key] {
                assert!(!copy[key].trim().is_empty());
                assert!(!copy[key].contains('!'));
            }
        }
    }
    let expected = [
        "windows",
        "drivers",
        "power",
        "background",
        "storage",
        "security",
        "hardware",
        "optimizer_residue",
    ];
    let groups = catalog
        .iter()
        .take_while(|t| t.category == "fps" && t.subcategory != "game")
        .map(|t| t.subcategory)
        .fold(Vec::new(), |mut groups, group| {
            if groups.last() != Some(&group) {
                groups.push(group);
            }
            groups
        });
    assert_eq!(groups, expected);
    assert_ne!(catalog.get("win.mpo_off").unwrap().kind, Kind::Auto);
    assert!(catalog.get("sec.memory_integrity_off").is_none());
    assert!(catalog.get("sec.vmp_off").is_none());
}

const PLAN: &str = "power.high_performance";
const MODE: &str = "power.mode_best";

fn power_fake(plan: bool, matching: bool) -> FakePlatform {
    let mut fake = FakePlatform::default();
    fake.state.scheme = if plan && matching {
        PowerScheme::HIGH_PERFORMANCE
    } else {
        PowerScheme::BALANCED
    };
    fake.state.ac_mode = Some(if !plan && matching {
        AcPowerMode::Performance
    } else {
        AcPowerMode::Efficiency
    });
    fake.installed_schemes.push(PowerScheme::BALANCED);
    if plan {
        fake.installed_schemes.push(PowerScheme::HIGH_PERFORMANCE);
    }
    fake
}

fn round_trip(catalog: &Catalog, id: &str, mut fake: FakePlatform, expected: State) {
    let before = fake.state.clone();
    let mut store = MemoryJournal::default();
    let mut engine = Engine::new(&mut fake, &mut store, catalog);
    let preview = engine.detect(id).unwrap();
    assert_eq!(preview.state, expected);
    if expected == State::NotApplied {
        assert_eq!(engine.apply(&preview, 0), Ok(Execution::Applied));
        let applied = engine.detect(id).unwrap();
        assert_eq!(applied.state, State::Applied);
        assert_eq!(engine.apply(&applied, 1), Ok(Execution::NoChange));
        let revert = engine.preview_revert(id).unwrap();
        assert_eq!(engine.revert(&revert, false, 2), Ok(Execution::Reverted));
        assert_eq!(store.entries.len(), 4);
    } else if expected == State::Applied {
        assert_eq!(engine.apply(&preview, 0), Ok(Execution::NoChange));
        assert!(store.entries.is_empty());
    } else {
        assert!(engine.apply(&preview, 0).is_err());
        assert!(store.entries.is_empty());
    }
    assert_eq!(fake.state, before);
}

#[test]
fn power_actions_are_exclusive_and_restore_exact_state() {
    let catalog = catalog::production().unwrap();
    for (id, plan) in [(PLAN, true), (MODE, false)] {
        round_trip(&catalog, id, power_fake(plan, false), State::NotApplied);
        round_trip(&catalog, id, power_fake(plan, true), State::Applied);
        round_trip(&catalog, id, power_fake(!plan, false), State::Unavailable);
    }
    let mut fake = power_fake(false, false);
    fake.state.ac_mode = None;
    round_trip(&catalog, MODE, fake, State::Unavailable);
    let mut fake = power_fake(false, false);
    fake.state.scheme = PowerScheme([8; 16]);
    round_trip(&catalog, MODE, fake, State::Unavailable);
}

#[test]
fn production_power_failures_compensate() {
    let catalog = catalog::production().unwrap();
    for (id, plan) in [(PLAN, true), (MODE, false)] {
        for failure in [
            Failure::WriteBefore,
            Failure::WriteAfter,
            Failure::IgnoreWrite,
        ] {
            let mut fake = power_fake(plan, false);
            let before = fake.state.clone();
            let mut store = MemoryJournal::default();
            fake.fail_on(failure, 1);
            let mut engine = Engine::new(&mut fake, &mut store, &catalog);
            let preview = engine.detect(id).unwrap();
            assert!(engine.apply(&preview, 0).is_err());
            assert_eq!(fake.state, before);
            assert!(
                !kadr_core::journal::load(&store, &catalog)
                    .unwrap()
                    .truncated_tail
            );
        }
    }
}

#[test]
fn bulk_uses_only_applicable_automatic_rows() {
    let catalog = catalog::production().unwrap();
    let mut fake = power_fake(false, false);
    let mut store = MemoryJournal::default();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let previews = [engine.detect(PLAN).unwrap(), engine.detect(MODE).unwrap()];
    let selected = catalog::select_safe(&catalog, &previews, &BTreeSet::new(), Default::default());
    assert_eq!(selected, vec![&previews[1]]);
}

#[test]
fn read_only_fix_is_evidence_gated_and_never_edits_file_bytes() {
    use kadr_core::diagnostics::{Readout, Snapshot, TweakStatus, analyze};
    use kadr_platform::{FileId, FileValue, Game};
    let catalog = catalog::production().unwrap();
    const ID: &str = "fn.ini_readonly_fix";
    let mut fake = FakePlatform::default();
    let mut store = MemoryJournal::default();
    let file = FileId::FortniteUserSettings;
    round_trip(&catalog, ID, FakePlatform::default(), State::Unavailable);
    fake.state.files.insert(
        file,
        FileValue {
            bytes: b"\xef\xbb\xbf[Example]\r\nUnknown=abc\r\n".to_vec(),
            read_only: true,
        },
    );
    let before = fake.state.clone();
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    let previews = [engine.detect(ID).unwrap()];
    let mut snapshot = Snapshot {
        game: Readout::Known(Game {
            installed: Some(true),
            ini_read_only: Some(true),
            ..Game::default()
        }),
        ..Snapshot::default()
    };
    snapshot.tweaks.insert(ID.into(), TweakStatus::NotApplied);
    let analysis = analyze(snapshot).unwrap();
    let diagnosed = analysis.diagnosed_repairs();
    assert_eq!(diagnosed, BTreeSet::from([ID]));
    assert!(catalog::select_safe(&catalog, &previews, &diagnosed, Default::default()).is_empty());
    let options = catalog::SelectionOptions {
        game_settings: true,
        visual_changes: false,
    };
    assert!(catalog::select_safe(&catalog, &previews, &BTreeSet::new(), options).is_empty());
    assert_eq!(
        catalog::select_safe(&catalog, &previews, &diagnosed, options),
        vec![&previews[0]]
    );
    assert_eq!(engine.apply(&previews[0], 1), Ok(Execution::Applied));
    assert_eq!(fake.state.files[&file].bytes, before.files[&file].bytes);
    assert!(!fake.state.files[&file].read_only);
    fake.fortnite = true;
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    assert_eq!(
        engine.detect(ID).unwrap().unavailable,
        Some(kadr_platform::PlatformError::GameRunning)
    );
    let preview = engine.preview_revert(ID).unwrap();
    assert!(engine.revert(&preview, false, 2).is_err());
    assert!(!fake.state.files[&file].read_only);
    fake.fortnite = false;
    let mut engine = Engine::new(&mut fake, &mut store, &catalog);
    assert_eq!(engine.revert(&preview, false, 3), Ok(Execution::Reverted));
    assert_eq!(fake.state, before);
}

fn nv_fake(
    setting: kadr_platform::DriverSetting,
    origin: kadr_platform::DriverOrigin,
) -> FakePlatform {
    use kadr_platform::{DisplayRefresh, DriverValue};
    let mut fake = FakePlatform::default();
    fake.state.driver.insert(
        setting,
        DriverValue {
            profile: [0x42; 32],
            origin,
        },
    );
    fake.display.push(DisplayRefresh {
        primary: true,
        current_millihz: Some(144_000),
        ..Default::default()
    });
    fake
}

#[test]
fn nvidia_round_trips_missing_user_and_inherited_settings() {
    use kadr_platform::{DriverOrigin::*, DriverSetting::*};
    let catalog = catalog::production().unwrap();
    for (id, setting, initial) in [
        ("nv.power_max", Power, Absent),
        ("nv.power_max", Power, Predefined(5)),
        ("nv.power_max", Power, Base(2)),
        ("nv.power_max", Power, User(0)),
        ("nv.power_max", Power, Global(1)),
        ("nv.vsync_app", Vsync, Global(0x47814940)),
        ("nv.vsync_app", Vsync, User(0x08416747)),
        ("nv.frame_limit_fix", FrameLimit, Default(60)),
        ("nv.frame_limit_fix", FrameLimit, User(0)),
    ] {
        let no_change =
            initial.dword() == Some(setting.recommended()) || initial == User(0x08416747);
        round_trip(
            &catalog,
            id,
            nv_fake(setting, initial),
            if no_change {
                State::Applied
            } else {
                State::NotApplied
            },
        );
    }
    assert_eq!(catalog.get("nv.shader_cache_on").unwrap().kind, Kind::Guide);
}

#[test]
fn nvidia_checks_display_game_profile_identity_and_compensates_on_failures() {
    use kadr_platform::{DriverOrigin::*, DriverSetting::*};
    let catalog = catalog::production().unwrap();
    for (id, setting, initial) in [
        ("nv.power_max", Power, Absent),
        ("nv.vsync_app", Vsync, Global(0x47814940)),
        ("nv.frame_limit_fix", FrameLimit, User(60)),
    ] {
        for failure in [
            Failure::WriteBefore,
            Failure::WriteAfter,
            Failure::IgnoreWrite,
        ] {
            let mut fake = nv_fake(setting, initial);
            let before = fake.state.clone();
            fake.fail_on(failure, 1);
            let mut journal = MemoryJournal::default();
            let mut engine = Engine::new(&mut fake, &mut journal, &catalog);
            let preview = engine.detect(id).unwrap();
            assert!(engine.apply(&preview, 0).is_err());
            assert_eq!(fake.state, before);
            assert!(
                !kadr_core::journal::load(&journal, &catalog)
                    .unwrap()
                    .incomplete()
            );
        }
    }
    let id = "nv.frame_limit_fix";
    let mut fake = nv_fake(FrameLimit, User(60));
    let mut journal = MemoryJournal::default();
    let mut engine = Engine::new(&mut fake, &mut journal, &catalog);
    let preview = engine.detect(id).unwrap();
    assert!(
        catalog::select_safe(
            &catalog,
            std::slice::from_ref(&preview),
            &BTreeSet::from([id]),
            catalog::SelectionOptions::default()
        )
        .is_empty()
    );
    fake.display[0].current_millihz = Some(60_000);
    assert!(
        Engine::new(&mut fake, &mut journal, &catalog)
            .apply(&preview, 0)
            .is_err()
    );
    fake.display[0].current_millihz = Some(144_000);
    fake.fortnite = true;
    assert!(
        Engine::new(&mut fake, &mut journal, &catalog)
            .apply(&preview, 0)
            .is_err()
    );
    assert_eq!(fake.writes(), 0);
    fake.fortnite = false;
    assert_eq!(
        Engine::new(&mut fake, &mut journal, &catalog).apply(&preview, 0),
        Ok(Execution::Applied)
    );
    let revert = Engine::new(&mut fake, &mut journal, &catalog)
        .preview_revert(id)
        .unwrap();
    fake.state.driver.get_mut(&FrameLimit).unwrap().profile = [0x2b; 32];
    let mut engine = Engine::new(&mut fake, &mut journal, &catalog);
    assert_eq!(engine.detect(id).unwrap().state, State::Drifted);
    assert!(engine.preview_revert(id).is_err());
    assert!(engine.revert(&revert, true, 1).is_err());
    assert_eq!(fake.writes(), 1);
}
