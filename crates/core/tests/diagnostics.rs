use kadr_core::catalog::{Catalog, Effect, Kind, Operation, Risk, Tweak};
use kadr_core::diagnostics::events::parse_event_xml;
use kadr_core::diagnostics::*;
use kadr_platform::fake::{Failure, FakePlatform, MemoryJournal};
use kadr_platform::{FileId, Game, SystemSnapshot, Utilization, WindowsSettings};
use std::collections::BTreeSet;

const HEALTHY: &str = include_str!("fixtures/diagnostics/healthy.json");
const ISSUES: &str = include_str!("fixtures/diagnostics/issues.json");
const SYSTEM_ISSUE: &str = include_str!("fixtures/diagnostics/system-issue.json");
const POWER_ISSUE: &str = include_str!("fixtures/diagnostics/power-issue.json");
const GAME_ISSUE: &str = include_str!("fixtures/diagnostics/game-issue.json");

fn fixture(json: &str) -> Snapshot {
    serde_json::from_str(json).unwrap()
}
fn outcome<'a>(analysis: &'a Analysis, id: &str) -> &'a Outcome {
    &analysis.checks.iter().find(|c| c.id == id).unwrap().outcome
}

#[test]
fn every_rule_has_an_issue_and_a_confirmed_healthy_fixture() {
    let healthy = fixture(HEALTHY);
    let issues = [ISSUES, SYSTEM_ISSUE, POWER_ISSUE, GAME_ISSUE].map(fixture);
    let mut seen = BTreeSet::new();
    for rule in RULES {
        assert!(seen.insert(rule.id), "duplicate {}", rule.id);
        assert!(
            matches!(rule.evaluate(&healthy).outcome, Outcome::Healthy(_)),
            "{}: {:?}",
            rule.id,
            rule.evaluate(&healthy).outcome
        );
        assert!(
            issues.iter().any(
                |s| matches!(rule.evaluate(s).outcome, Outcome::Finding(ref f) if !f.is_empty())
            ),
            "{} has no positive fixture",
            rule.id
        );
    }
}

#[test]
fn analysis_sorts_and_round_trips_only_structured_data() {
    let report = analyze(fixture(ISSUES)).unwrap();
    assert_eq!(report.checks.len(), RULES.len());
    assert!(
        report
            .checks
            .windows(2)
            .all(|p| (p[0].severity, &p[0].id) < (p[1].severity, &p[1].id))
    );
    let json = serde_json::to_string(&report).unwrap();
    assert_eq!(report, serde_json::from_str::<Analysis>(&json).unwrap());
    assert!(!json.contains("Game Mode"));
    let result = analyze(Snapshot {
        schema: 999,
        ..Snapshot::default()
    });
    assert_eq!(result, Err(SnapshotVersionError(999)));
}

#[test]
fn absence_is_unknown_not_healthy_and_cannot_confirm_a_fix() {
    let missing = analyze(Snapshot::default()).unwrap();
    assert!(missing.checks.iter().all(|c| c.outcome == Outcome::Unknown));
    let healthy = analyze(fixture(HEALTHY)).unwrap();
    let issues = analyze(fixture(ISSUES)).unwrap();
    assert!(compare(None, &issues, &missing).resolved.is_empty());
    assert!(compare(None, &missing, &issues).appeared.is_empty());
    assert!(
        compare(None, &issues, &healthy)
            .resolved
            .contains(&"win.refresh".into())
    );
    assert!(
        compare(None, &healthy, &issues)
            .appeared
            .contains(&"win.refresh".into())
    );
    let regressed = compare(Some(&issues), &healthy, &issues);
    assert!(regressed.regressed.contains(&"win.refresh".into()));
    assert!(regressed.appeared.is_empty());
}

#[test]
fn refresh_does_not_compare_against_other_resolutions_or_dynamic_refresh() {
    let mut s = fixture(ISSUES);
    let Readout::Known(displays) = &mut s.displays else {
        panic!()
    };
    displays[0].dynamic_refresh = Some(true);
    let report = analyze(s.clone()).unwrap();
    assert_eq!(*outcome(&report, "win.refresh"), Outcome::NotApplicable);
    let Readout::Known(displays) = &mut s.displays else {
        panic!()
    };
    displays[0].dynamic_refresh = Some(false);
    displays[0].current_millihz = Some(59_940);
    displays[0].max_at_current_resolution_millihz = Some(60_000);
    assert!(matches!(
        outcome(&analyze(s).unwrap(), "win.refresh"),
        Outcome::Healthy(_)
    ));
}

#[test]
fn event_xml_uses_namespace_system_header_and_provider_plus_id() {
    let xml = include_str!("fixtures/diagnostics/display.xml");
    let display = parse_event_xml(xml).unwrap();
    let foreign = parse_event_xml(include_str!("fixtures/diagnostics/foreign.xml")).unwrap();
    assert_eq!(display.unix_ms, foreign.unix_ms);
    assert_eq!(display.id, foreign.id);
    assert!(
        !serde_json::to_string(&display)
            .unwrap()
            .contains("DO-NOT-EXPORT")
    );
    let report = analyze(Snapshot {
        captured_at_unix_ms: display.unix_ms,
        events: Readout::Known(vec![foreign, display.clone()]),
        ..Snapshot::default()
    })
    .unwrap();
    assert_eq!(
        *outcome(&report, "gpu.display_events"),
        Outcome::Finding(vec![Fact::EventCount {
            count: 1,
            days: 30,
            last_unix_ms: display.unix_ms
        }])
    );
    assert!(
        parse_event_xml(&xml.replace("</System>", "<EventID>4101</EventID></System>")).is_err()
    );
    assert!(parse_event_xml(&xml.replace("2026-08-18", "2026-02-30")).is_err());
    assert!(
        parse_event_xml(&xml.replace(
            "http://schemas.microsoft.com/win/2004/08/events/event",
            "urn:other"
        ))
        .is_err()
    );
    assert!(parse_event_xml(&xml.replace("</Event>", "")).is_err());
}

#[test]
fn event_window_is_inclusive_and_foreign_future_and_old_events_do_not_count() {
    let s = fixture(ISSUES);
    let last_unix_ms = s.captured_at_unix_ms - 2 * 86_400_000;
    let report = analyze(s).unwrap();
    assert_eq!(
        *outcome(&report, "gpu.display_events"),
        Outcome::Finding(vec![Fact::EventCount {
            count: 2,
            days: 30,
            last_unix_ms
        }])
    );
    assert_eq!(
        *outcome(&report, "disk.events"),
        Outcome::Finding(vec![Fact::EventCount {
            count: 2,
            days: 30,
            last_unix_ms
        }])
    );
}

#[test]
fn collector_is_read_only_and_reports_independent_failures_and_steps() {
    let mut f = FakePlatform::default();
    f.fortnite = true;
    f.system_info = Some(SystemSnapshot {
        windows_build: Some(26100),
        ..SystemSnapshot::default()
    });
    f.utilization = Some(Utilization {
        cpu_percent: Some(50),
        ..Utilization::default()
    });
    f.game = Some(Game {
        installed: Some(true),
        vsync: Some(true),
        ..Game::default()
    });
    let tweak = Tweak {
        id: "fake.test",
        category: "test",
        subcategory: "test",
        name_key: "name",
        summary_key: "summary",
        details_key: "details",
        sources: &["https://example.test/"],
        kind: Kind::Auto,
        risk: Risk::Safe,
        effect: Effect::Low,
        flags: &[],
        operations: vec![Operation::FileReadOnly(FileId::FortniteUserSettings, false)],
    };
    let mut journal = MemoryJournal::default();
    let catalog = Catalog::new([tweak]).unwrap();
    let before = f.state.clone();
    f.fail_on(Failure::Read, 1);
    let mut steps = Vec::new();
    let report = analyze(collect(&mut f, &mut journal, &catalog, 1, |step| {
        steps.push(step)
    }))
    .unwrap();
    assert_eq!(
        steps,
        [
            Step::System,
            Step::Graphics,
            Step::MemoryAndStorage,
            Step::Background,
            Step::GameAndNetwork,
            Step::EventsAndSecurity,
            Step::Catalog
        ]
    );
    assert_eq!(
        report.snapshot.windows,
        Readout::<WindowsSettings>::Missing(Missing::Unavailable)
    );
    assert_eq!(report.snapshot.idle, Readout::Missing(Missing::GameRunning));
    assert_eq!(
        report.snapshot.gateway,
        Readout::Missing(Missing::NotCollected)
    );
    assert_eq!(
        report.snapshot.tweaks["fake.test"],
        TweakStatus::Unavailable(Missing::GameRunning)
    );
    assert!(matches!(outcome(&report, "fn.vsync"), Outcome::Finding(_)));
    assert_eq!(f.state, before);
    assert_eq!(f.writes(), 0);
    assert!(journal.entries.is_empty());
}

#[test]
fn all_remedies_resolve_and_saved_findings_can_be_relocalized() {
    let en = rule_copy(Language::default()).unwrap();
    let ru = rule_copy(Language::Russian).unwrap();
    let expected: BTreeSet<_> = RULES.iter().map(|rule| rule.id).collect();
    for locale in [&en, &ru] {
        assert_eq!(expected, locale.keys().map(String::as_str).collect());
        for rule in RULES {
            let copy = &locale[rule.id];
            assert!(!copy.title.trim().is_empty() && !copy.detail.trim().is_empty());
            assert!(!copy.title.contains('!') && !copy.detail.contains('!'));
            if let Some(guide) = rule.guide {
                assert!(
                    locale[guide]
                        .action
                        .as_ref()
                        .is_some_and(|x| !x.trim().is_empty())
                );
            } else {
                assert!(copy.action.is_none());
            }
        }
    }
    let report = analyze(fixture(ISSUES)).unwrap();
    let saved = serde_json::to_string(&report).unwrap();
    let report: Analysis = serde_json::from_str(&saved).unwrap();
    for check in report.findings() {
        assert_ne!(en[&check.id].title, ru[&check.id].title);
        match &check.remedy {
            Remedy::Guide(id) => assert!(en[id].action.is_some() && ru[id].action.is_some()),
            Remedy::None => assert!(en[&check.id].action.is_none()),
            Remedy::Tweak(id) => {
                assert!(kadr_core::catalog::production().unwrap().get(id).is_some())
            }
        }
    }
}
