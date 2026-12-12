use crate::catalog::{Catalog, Kind, Tweak};
use crate::journal::{self, Action, Delta, Event, History, JournalError, Outcome};
use kadr_platform::journal::JournalStore;
use kadr_platform::{MutationPlatform, PlatformError};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Applied,
    NotApplied,
    Partial,
    Unavailable,
    Drifted,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Preview {
    pub tweak: String,
    pub state: State,
    pub changes: Vec<Delta>,
    pub unavailable: Option<PlatformError>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevertPreview {
    pub tweak: String,
    pub applied_sequence: usize,
    pub changes: Vec<Delta>,
    pub drifted: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Execution {
    NoChange,
    Applied,
    Reverted,
    Recovered,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum StepFailure {
    #[error(transparent)]
    Platform(#[from] PlatformError),
    #[error("target changed since preview")]
    Stale,
    #[error("readback did not match requested value")]
    Verify,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum EngineError {
    #[error(transparent)]
    Journal(#[from] JournalError),
    #[error(transparent)]
    Platform(#[from] PlatformError),
    #[error("tweak ID not found")]
    UnknownTweak,
    #[error("tweak has no automatic operation")]
    NotAutomatic,
    #[error("no verified application to revert")]
    NotApplied,
    #[error("preview changed; read and confirm a fresh preview")]
    StalePreview,
    #[error("external change requires explicit confirmation")]
    Drift,
    #[error("application failed and prior changes were reverted: {0}")]
    Compensated(StepFailure),
    #[error("an unresolved journal intent blocks further changes: sequence {0}")]
    Pending(usize),
    #[error("could not safely restore a target; the intent is still pending: {0}")]
    RecoveryFailed(StepFailure),
}

/// One mutation engine per writer. A future system adapter must serialize GUI
/// and CLI access with a process-wide lock before taking these references.
pub struct Engine<'a, P, J> {
    platform: &'a mut P,
    store: &'a mut J,
    catalog: &'a Catalog,
}

impl<'a, P: MutationPlatform, J: JournalStore> Engine<'a, P, J> {
    pub fn new(platform: &'a mut P, store: &'a mut J, catalog: &'a Catalog) -> Self {
        Self {
            platform,
            store,
            catalog,
        }
    }

    pub fn detect(&mut self, id: &str) -> Result<Preview, EngineError> {
        let history = journal::load(self.store, self.catalog)?;
        self.inspect(id, &history)
    }

    pub fn verify(&mut self, id: &str) -> Result<State, EngineError> {
        self.detect(id).map(|preview| preview.state)
    }

    /// Read all previews using one journal read. Never reconciles pending writes.
    pub(crate) fn inspect_catalog(&mut self) -> Vec<(&'a Tweak, Result<Preview, EngineError>)> {
        let history = journal::load(self.store, self.catalog)
            .ok()
            .filter(|history| !history.truncated_tail && history.pending.is_none());
        self.catalog
            .iter()
            .map(|tweak| {
                // Without history, reporting an apparent match could hide drift.
                let result = history.as_ref().map_or_else(
                    || Err(PlatformError::Unavailable.into()),
                    |history| self.inspect(tweak.id, history),
                );
                (tweak, result)
            })
            .collect()
    }

    pub fn apply(&mut self, expected: &Preview, unix_ms: u64) -> Result<Execution, EngineError> {
        let history = self.ready()?;
        let actual = self.inspect(&expected.tweak, &history)?;
        if actual != *expected {
            return Err(EngineError::StalePreview);
        }
        match actual.state {
            State::Applied => return Ok(Execution::NoChange),
            State::Drifted => return Err(EngineError::Drift),
            State::Unavailable => {
                return Err(actual
                    .unavailable
                    .unwrap_or(PlatformError::Unavailable)
                    .into());
            }
            State::NotApplied | State::Partial => {}
        }
        self.store.reserve_transaction(
            history.records.len(),
            history.active.len() + usize::from(!history.active.contains_key(&actual.tweak)),
        )?;
        self.transact(
            history.records.len(),
            Action::Apply,
            actual.tweak,
            actual.changes,
            unix_ms,
        )?;
        Ok(Execution::Applied)
    }

    pub fn preview_revert(&mut self, id: &str) -> Result<RevertPreview, EngineError> {
        let history = journal::load(self.store, self.catalog)?;
        self.inspect_revert(id, &history)
    }

    /// Confirmation is valid only for the exact observed values in `expected`.
    pub fn revert(
        &mut self,
        expected: &RevertPreview,
        confirm_drift: bool,
        unix_ms: u64,
    ) -> Result<Execution, EngineError> {
        let history = self.ready()?;
        let actual = self.inspect_revert(&expected.tweak, &history)?;
        if actual != *expected {
            return Err(EngineError::StalePreview);
        }
        if actual.drifted && !confirm_drift {
            return Err(EngineError::Drift);
        }
        self.store.reserve_transaction(
            history.records.len(),
            history.active.len().saturating_sub(1),
        )?;
        self.transact(
            history.records.len(),
            Action::Revert,
            actual.tweak,
            actual.changes,
            unix_ms,
        )?;
        Ok(Execution::Reverted)
    }

    /// Read the active private-journal entries in reverse order of application.
    /// A clean preview never grants blanket consent to overwrite external drift.
    pub fn preview_rollback_all(&mut self) -> Result<Vec<RevertPreview>, EngineError> {
        let history = self.ready()?;
        let mut active: Vec<_> = history.active.values().collect();
        active.sort_unstable_by_key(|intent| std::cmp::Reverse(intent.sequence));
        active
            .into_iter()
            .map(|intent| self.inspect_revert(&intent.tweak, &history))
            .collect()
    }

    /// Abort before the first write if any preview is stale or has drift. Each
    /// subsequent revert remains a separate transaction. If one fails, the
    /// caller can reload history to see completed and remaining entries.
    pub fn rollback_all(
        &mut self,
        expected: &[RevertPreview],
        unix_ms: u64,
    ) -> Result<usize, EngineError> {
        if self.preview_rollback_all()? != expected {
            return Err(EngineError::StalePreview);
        }
        if expected.iter().any(|preview| preview.drifted) {
            return Err(EngineError::Drift);
        }
        for preview in expected {
            self.revert(preview, false, unix_ms)?;
        }
        Ok(expected.len())
    }

    /// Abort an interrupted transaction. Only values matching its saved before
    /// or after state can be recovered automatically. Never overwrite unknown drift.
    pub fn recover_pending(&mut self, unix_ms: u64) -> Result<Execution, EngineError> {
        let history = self.load_writable()?;
        let Some(intent) = history.pending else {
            return Ok(Execution::NoChange);
        };
        let mut changed: Vec<_> = intent
            .deltas
            .iter()
            .filter(|d| d.before != d.after)
            .collect();
        if intent.action == Action::Revert {
            changed.reverse();
        }
        for delta in &changed {
            let current = self
                .platform
                .read(&delta.target)
                .map_err(StepFailure::from)
                .map_err(EngineError::RecoveryFailed)?;
            if current != delta.before && current != delta.after {
                return Err(EngineError::RecoveryFailed(StepFailure::Stale));
            }
        }
        self.compensate(&changed)
            .map_err(EngineError::RecoveryFailed)?;
        self.finish(
            history.records.len(),
            intent.sequence,
            unix_ms,
            Outcome::Recovered,
        )?;
        Ok(Execution::Recovered)
    }

    fn check_auto(&self, id: &str) -> Result<&'a Tweak, EngineError> {
        let tweak = self.catalog.get(id).ok_or(EngineError::UnknownTweak)?;
        if tweak.kind != Kind::Auto {
            return Err(EngineError::NotAutomatic);
        }
        Ok(tweak)
    }

    fn inspect(&mut self, id: &str, history: &History) -> Result<Preview, EngineError> {
        let tweak = self.check_auto(id)?;
        let mut changes = Vec::new();
        for op in &tweak.operations {
            let target = op.target();
            let values = op
                .check_apply(self.platform)
                .and_then(|()| self.platform.read(&target))
                .and_then(|before| {
                    let after = op.desired(&before)?;
                    op.check_values(self.platform, &before, &after)?;
                    Ok((before, after))
                });
            match values {
                Ok((before, after)) => changes.push(Delta {
                    target,
                    before,
                    after,
                }),
                Err(reason) => {
                    return Ok(Preview {
                        tweak: id.into(),
                        state: State::Unavailable,
                        changes: Vec::new(),
                        unavailable: Some(reason),
                    });
                }
            }
        }
        let matching = changes
            .iter()
            .filter(|delta| delta.before == delta.after)
            .count();
        let driver_drift = history.active.get(id).is_some_and(|intent| {
            intent
                .deltas
                .iter()
                .zip(&changes)
                .any(|(applied, current)| {
                    matches!(current.target, kadr_platform::Target::FortniteDriver(_))
                        && applied.after != current.before
                })
        });
        let state = if driver_drift {
            State::Drifted
        } else if matching == changes.len() {
            State::Applied
        } else if history.active.contains_key(id) {
            State::Drifted
        } else if matching == 0 {
            State::NotApplied
        } else {
            State::Partial
        };
        Ok(Preview {
            tweak: id.into(),
            state,
            changes,
            unavailable: None,
        })
    }

    fn inspect_revert(
        &mut self,
        id: &str,
        history: &History,
    ) -> Result<RevertPreview, EngineError> {
        self.check_auto(id)?;
        let intent = history.active.get(id).ok_or(EngineError::NotApplied)?;
        let mut changes = Vec::new();
        let mut drifted = false;
        for delta in intent.deltas.iter().filter(|d| d.before != d.after) {
            let current = self.platform.read(&delta.target)?;
            if matches!(current, kadr_platform::Value::FileReadOnly(None)) {
                return Err(PlatformError::Unavailable.into());
            }
            if !delta.target.same_binding(&current, &delta.after) {
                return Err(PlatformError::Unavailable.into());
            }
            drifted |= current != delta.after;
            changes.push(Delta {
                target: delta.target.clone(),
                before: current,
                after: delta.before.clone(),
            });
        }
        Ok(RevertPreview {
            tweak: id.into(),
            applied_sequence: intent.sequence,
            changes,
            drifted,
        })
    }

    fn load_writable(&self) -> Result<History, EngineError> {
        let history = journal::load(self.store, self.catalog)?;
        if history.truncated_tail {
            return Err(JournalError::TruncatedTail.into());
        }
        Ok(history)
    }

    fn ready(&self) -> Result<History, EngineError> {
        let history = self.load_writable()?;
        if let Some(intent) = &history.pending {
            return Err(EngineError::Pending(intent.sequence));
        }
        Ok(history)
    }

    fn transact(
        &mut self,
        sequence: usize,
        action: Action,
        tweak: String,
        changes: Vec<Delta>,
        unix_ms: u64,
    ) -> Result<(), EngineError> {
        journal::append(
            self.store,
            sequence,
            unix_ms,
            Event::Prepared {
                action,
                tweak,
                deltas: changes.clone(),
            },
        )?;
        let mut attempted = Vec::new();
        match self.run_steps(&changes, action, &mut attempted) {
            Ok(()) => self.finish(sequence + 1, sequence, unix_ms, Outcome::Verified),
            Err(failure) => {
                self.compensate(&attempted)
                    .map_err(EngineError::RecoveryFailed)?;
                self.finish(sequence + 1, sequence, unix_ms, Outcome::Compensated)?;
                Err(EngineError::Compensated(failure))
            }
        }
    }

    fn run_steps<'d>(
        &mut self,
        changes: &'d [Delta],
        action: Action,
        attempted: &mut Vec<&'d Delta>,
    ) -> Result<(), StepFailure> {
        // Undo multiple statements in the opposite order in which we applied them.
        let count = changes.len();
        for i in 0..count {
            let delta = &changes[if action == Action::Apply {
                i
            } else {
                count - 1 - i
            }];
            if self.platform.read(&delta.target)? != delta.before {
                return Err(StepFailure::Stale);
            }
            if delta.before != delta.after {
                // A platform operation may report an error after some or all of its effect.
                attempted.push(delta);
                self.platform
                    .write(&delta.target, &delta.before, &delta.after)?;
            }
        }
        for delta in changes {
            if self.platform.read(&delta.target)? != delta.after {
                return Err(StepFailure::Verify);
            }
        }
        Ok(())
    }

    fn compensate(&mut self, attempted: &[&Delta]) -> Result<(), StepFailure> {
        let mut first_error = None;
        for delta in attempted.iter().rev() {
            let result = (|| {
                let current = self.platform.read(&delta.target)?;
                if current == delta.before {
                    return Ok(());
                }
                if current != delta.after {
                    return Err(StepFailure::Stale);
                }
                self.platform
                    .write(&delta.target, &delta.after, &delta.before)?;
                if self.platform.read(&delta.target)? != delta.before {
                    return Err(StepFailure::Verify);
                }
                Ok(())
            })();
            if let Err(error) = result {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn finish(
        &mut self,
        sequence: usize,
        prepared: usize,
        unix_ms: u64,
        outcome: Outcome,
    ) -> Result<(), EngineError> {
        // If I/O fails here, the terminal record may already be present. Do not
        // mutate again blindly; reload and recover only if the intent is pending.
        journal::append(
            self.store,
            sequence,
            unix_ms,
            Event::Finished { prepared, outcome },
        )?;
        Ok(())
    }
}
