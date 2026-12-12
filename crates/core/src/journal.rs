use crate::catalog::Catalog;
use kadr_platform::journal::JournalStore;
use kadr_platform::{PlatformError, Target, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Delta {
    pub target: Target,
    pub before: Value,
    pub after: Value,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Apply,
    Revert,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Verified,
    Compensated,
    Recovered,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case", tag = "event")]
pub enum Event {
    Prepared {
        action: Action,
        tweak: String,
        deltas: Vec<Delta>,
    },
    Finished {
        prepared: usize,
        outcome: Outcome,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub schema: u32,
    pub sequence: usize,
    pub unix_ms: u64,
    pub version: String,
    pub entry: Event,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum JournalError {
    #[error(transparent)]
    Storage(#[from] PlatformError),
    #[error("unrecognized journal schema {0}")]
    Schema(u64),
    #[error("invalid journal record at {0}")]
    Invalid(usize),
    #[error("journal record violates the catalog allowlist at {0}")]
    NotAllowed(usize),
    #[error("the last journal record is truncated; writes are blocked")]
    TruncatedTail,
}

#[derive(Clone, Debug)]
pub(crate) struct Intent {
    pub sequence: usize,
    pub action: Action,
    pub tweak: String,
    pub deltas: Vec<Delta>,
}

#[derive(Debug, Default)]
pub struct History {
    pub records: Vec<Record>,
    pub truncated_tail: bool,
    pub(crate) active: BTreeMap<String, Intent>,
    pub(crate) pending: Option<Intent>,
}

impl History {
    /// True for a verified apply that has not been reverted.
    pub fn active_sequence(&self, sequence: usize) -> bool {
        self.active
            .values()
            .any(|intent| intent.sequence == sequence)
    }

    pub fn is_active(&self, tweak: &str) -> bool {
        self.active.contains_key(tweak)
    }

    pub fn incomplete(&self) -> bool {
        self.truncated_tail || self.pending.is_some()
    }
}

/// Read only the valid prefix if the final JSON document was interrupted. Unknown
/// versions, invalid interior records and semantically invalid entries fail closed.
pub fn load(store: &impl JournalStore, catalog: &Catalog) -> Result<History, JournalError> {
    let rows = store.records()?;
    let mut history = History::default();
    for (i, raw) in rows.iter().enumerate() {
        let json: serde_json::Value = match serde_json::from_slice(raw) {
            Ok(json) => json,
            Err(error) if i + 1 == rows.len() && error.is_eof() => {
                history.truncated_tail = true;
                break;
            }
            Err(_) => return Err(JournalError::Invalid(i)),
        };
        let schema = json
            .get("schema")
            .and_then(serde_json::Value::as_u64)
            .ok_or(JournalError::Invalid(i))?;
        if schema != u64::from(SCHEMA) {
            return Err(JournalError::Schema(schema));
        }
        // Decode from the original bytes to reject duplicate object fields.
        let record: Record = serde_json::from_slice(raw).map_err(|_| JournalError::Invalid(i))?;
        if record.sequence != i || record.version.is_empty() {
            return Err(JournalError::Invalid(i));
        }
        history.validate(&record, catalog)?;
        history.records.push(record);
    }
    Ok(history)
}

impl History {
    fn validate(&mut self, record: &Record, catalog: &Catalog) -> Result<(), JournalError> {
        let seq = record.sequence;
        let allowed = JournalError::NotAllowed(seq);
        match &record.entry {
            Event::Prepared {
                action,
                tweak,
                deltas,
            } => {
                if self.pending.is_some()
                    || (*action == Action::Apply
                        && !deltas.iter().any(|delta| delta.before != delta.after))
                {
                    return Err(JournalError::Invalid(seq));
                }
                let definition = catalog.get(tweak).ok_or(JournalError::NotAllowed(seq))?;
                if deltas.iter().any(|delta| {
                    !delta.target.accepts(&delta.before) || !delta.target.accepts(&delta.after)
                }) {
                    return Err(allowed);
                }
                match action {
                    Action::Apply => {
                        if self.active.contains_key(tweak)
                            || definition.operations.len() != deltas.len()
                            || definition.operations.iter().zip(deltas).any(|(op, delta)| {
                                op.target() != delta.target
                                    || op.desired(&delta.before).as_ref() != Ok(&delta.after)
                            })
                        {
                            return Err(allowed);
                        }
                    }
                    Action::Revert => {
                        let Some(previous) = self.active.get(tweak) else {
                            return Err(allowed);
                        };
                        let changed: Vec<_> = previous
                            .deltas
                            .iter()
                            .filter(|d| d.before != d.after)
                            .collect();
                        if changed.len() != deltas.len()
                            || changed.iter().zip(deltas).any(|(orig, delta)| {
                                orig.target != delta.target
                                    || orig.before != delta.after
                                    || matches!(delta.before, Value::FileReadOnly(None))
                            })
                        {
                            return Err(allowed);
                        }
                    }
                }
                self.pending = Some(Intent {
                    sequence: seq,
                    action: *action,
                    tweak: tweak.clone(),
                    deltas: deltas.clone(),
                });
            }
            Event::Finished { prepared, outcome } => {
                let intent = self
                    .pending
                    .take()
                    .filter(|p| p.sequence == *prepared)
                    .ok_or(JournalError::Invalid(seq))?;
                if *outcome == Outcome::Verified {
                    match intent.action {
                        Action::Apply => {
                            self.active.insert(intent.tweak.clone(), intent);
                        }
                        Action::Revert => {
                            self.active.remove(&intent.tweak);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn append(
    store: &mut impl JournalStore,
    sequence: usize,
    unix_ms: u64,
    entry: Event,
) -> Result<(), JournalError> {
    let record = Record {
        schema: SCHEMA,
        sequence,
        unix_ms,
        version: env!("CARGO_PKG_VERSION").into(),
        entry,
    };
    let raw = serde_json::to_vec(&record).map_err(|_| JournalError::Invalid(sequence))?;
    store.append(sequence, &raw)?;
    Ok(())
}
