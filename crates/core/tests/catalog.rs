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
