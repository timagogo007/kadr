//! Portable system diagnostics. Findings contain facts and stable keys, not
//! translated prose or executable operations.
mod copy;
pub mod events;
mod rules;
mod snapshot;
pub(crate) mod thresholds;

pub use copy::{Language, RuleCopies, RuleCopy, rule_copy};
pub use rules::{RULES, Rule};
pub use snapshot::*;

use kadr_platform::{Resolution, Tpm};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Problem,
    WorthFixing,
    GoodToKnow,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Windows,
    Graphics,
    Power,
    MemoryAndDisk,
    Background,
    Network,
    Game,
    OtherOptimizers,
    Tournament,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Millihertz,
    Millifps,
    Bytes,
    Percent,
    Days,
    Count,
    Lanes,
    MtPerSecond,
    MegabitsPerSecond,
    BytesPerSecond,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fact {
    Flag,
    Value {
        value: u64,
        unit: Unit,
    },
    Comparison {
        actual: u64,
        reference: u64,
        unit: Unit,
    },
    Resolutions {
        current: Resolution,
        native: Resolution,
    },
    Space {
        index: usize,
        free_bytes: u64,
        total_bytes: u64,
    },
    EventCount {
        count: usize,
        last_unix_ms: u64,
        days: u8,
    },
    Gateway {
        sent: u32,
        received: u32,
        jitter_ms: Option<u32>,
    },
    Tpm {
        state: Tpm,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "status", content = "facts", rename_all = "snake_case")]
pub enum Outcome {
    Finding(Vec<Fact>),
    Healthy(Vec<Fact>),
    Unknown,
    NotApplicable,
}

impl Outcome {
    fn finding(fact: Fact) -> Self {
        Self::Finding(vec![fact])
    }
    fn healthy() -> Self {
        Self::Healthy(Vec::new())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Remedy {
    Guide(String),
    Tweak(String),
    None,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Check {
    pub id: String,
    pub group: Group,
    pub severity: Severity,
    pub remedy: Remedy,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Analysis {
    pub snapshot: Snapshot,
    /// Severity order, then stable rule ID. No score or forecast of improvement.
    pub checks: Vec<Check>,
}

impl Analysis {
    /// Only live findings can qualify repairs for bulk selection. Native apply
    /// must still take a fresh preview and obey the engine's guards.
    pub fn diagnosed_repairs(&self) -> std::collections::BTreeSet<&str> {
        self.findings()
            .filter_map(|check| match &check.remedy {
                Remedy::Tweak(id) => Some(id.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn findings(&self) -> impl Iterator<Item = &Check> {
        self.checks
            .iter()
            .filter(|check| matches!(check.outcome, Outcome::Finding(_)))
    }
}

#[derive(Debug, Eq, PartialEq, thiserror::Error)]
#[error("unsupported diagnostic snapshot schema: {0}")]
pub struct SnapshotVersionError(pub u32);

pub fn analyze(snapshot: Snapshot) -> Result<Analysis, SnapshotVersionError> {
    if snapshot.schema != SNAPSHOT_SCHEMA {
        return Err(SnapshotVersionError(snapshot.schema));
    }
    let mut checks: Vec<_> = RULES.iter().map(|rule| rule.evaluate(&snapshot)).collect();
    checks.sort_unstable_by(|a, b| (a.severity, &a.id).cmp(&(b.severity, &b.id)));
    Ok(Analysis { snapshot, checks })
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Changes {
    pub resolved: Vec<String>,
    pub appeared: Vec<String>,
    pub regressed: Vec<String>,
}

/// Compare explicit outcomes. An unreadable or inapplicable check neither
/// proves a fix nor supports a claim that a setting regressed. A regression
/// requires an older finding and a confirmed healthy intervening scan.
pub fn compare(older: Option<&Analysis>, previous: &Analysis, current: &Analysis) -> Changes {
    let previous: BTreeMap<_, _> = previous
        .checks
        .iter()
        .map(|c| (&c.id, &c.outcome))
        .collect();
    let earlier = older.map(|analysis| {
        analysis
            .findings()
            .map(|c| &c.id)
            .collect::<std::collections::BTreeSet<_>>()
    });
    let mut diff = Changes::default();
    for check in &current.checks {
        match (previous.get(&check.id).copied(), &check.outcome) {
            (Some(Outcome::Finding(_)), Outcome::Healthy(_)) => {
                diff.resolved.push(check.id.clone())
            }
            (Some(Outcome::Healthy(_)), Outcome::Finding(_))
                if earlier.as_ref().is_some_and(|ids| ids.contains(&check.id)) =>
            {
                diff.regressed.push(check.id.clone())
            }
            (Some(Outcome::Healthy(_) | Outcome::NotApplicable), Outcome::Finding(_)) => {
                diff.appeared.push(check.id.clone())
            }
            _ => {}
        }
    }
    diff
}
