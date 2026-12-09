//! Run status and counters (specification § 13.5, acceptance M0-AC-05).

use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, WorldsError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    /// Every requested trajectory succeeded.
    Completed,
    /// At least one trajectory succeeded and at least one failed.
    CompletedWithErrors,
    /// The run could not produce any successful trajectory or broke down.
    Failed,
}

impl RunStatus {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            RunStatus::Completed | RunStatus::CompletedWithErrors | RunStatus::Failed
        )
    }

    /// Allowed transitions: queued → running → terminal; queued → failed.
    pub fn can_transition_to(self, next: RunStatus) -> bool {
        match (self, next) {
            (RunStatus::Queued, RunStatus::Running) => true,
            (RunStatus::Queued, RunStatus::Failed) => true,
            (RunStatus::Running, s) => s.is_terminal(),
            _ => false,
        }
    }
}

/// Facts about finished trajectories. Only real completions move them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunCounters {
    pub total: u32,
    pub succeeded: u32,
    pub failed: u32,
}

impl RunCounters {
    pub fn new(total: u32) -> RunCounters {
        RunCounters {
            total,
            succeeded: 0,
            failed: 0,
        }
    }

    pub fn finished(&self) -> u32 {
        self.succeeded + self.failed
    }

    fn check_room(&self) -> Result<(), WorldsError> {
        if self.finished() >= self.total {
            return Err(WorldsError::new(
                ErrorCode::W0400,
                "more trajectories finished than requested",
            ));
        }
        Ok(())
    }

    pub fn record_success(&mut self) -> Result<(), WorldsError> {
        self.check_room()?;
        self.succeeded += 1;
        Ok(())
    }

    pub fn record_failure(&mut self) -> Result<(), WorldsError> {
        self.check_room()?;
        self.failed += 1;
        Ok(())
    }

    /// Terminal status once every trajectory has finished.
    pub fn terminal_status(&self) -> Result<RunStatus, WorldsError> {
        if self.finished() != self.total {
            return Err(WorldsError::new(
                ErrorCode::W0400,
                format!(
                    "{} of {} trajectories finished",
                    self.finished(),
                    self.total
                ),
            ));
        }
        Ok(if self.failed == 0 {
            RunStatus::Completed
        } else if self.succeeded == 0 {
            RunStatus::Failed
        } else {
            RunStatus::CompletedWithErrors
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_successful_is_completed() {
        let mut c = RunCounters::new(2);
        c.record_success().unwrap();
        c.record_success().unwrap();
        assert_eq!(c.terminal_status(), Ok(RunStatus::Completed));
    }

    #[test]
    fn mixed_is_completed_with_errors() {
        let mut c = RunCounters::new(2);
        c.record_success().unwrap();
        c.record_failure().unwrap();
        assert_eq!(c.terminal_status(), Ok(RunStatus::CompletedWithErrors));
        assert_eq!((c.succeeded, c.failed, c.finished()), (1, 1, 2));
    }

    #[test]
    fn all_failed_is_failed() {
        let mut c = RunCounters::new(1);
        c.record_failure().unwrap();
        assert_eq!(c.terminal_status(), Ok(RunStatus::Failed));
    }

    #[test]
    fn unfinished_run_has_no_terminal_status() {
        let mut c = RunCounters::new(3);
        c.record_success().unwrap();
        assert_eq!(c.terminal_status().unwrap_err().code, ErrorCode::W0400);
    }

    #[test]
    fn counters_cannot_exceed_total() {
        let mut c = RunCounters::new(1);
        c.record_success().unwrap();
        assert!(c.record_failure().is_err());
        assert_eq!(c.finished(), 1);
    }

    #[test]
    fn status_transitions_follow_lifecycle() {
        use RunStatus::*;
        assert!(Queued.can_transition_to(Running));
        assert!(Running.can_transition_to(CompletedWithErrors));
        assert!(!Completed.can_transition_to(Running));
        assert!(!Queued.can_transition_to(Completed));
        assert!(!Running.can_transition_to(Queued));
    }

    #[test]
    fn status_serializes_in_snake_case() {
        assert_eq!(
            serde_json::to_string(&RunStatus::CompletedWithErrors).unwrap(),
            "\"completed_with_errors\""
        );
    }
}
