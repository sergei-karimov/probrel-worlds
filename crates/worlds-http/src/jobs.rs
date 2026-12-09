//! Live runs of this server process: status, counters and the sequenced SSE
//! log built only from real runner progress events.

use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};
use tokio::sync::broadcast;
use worlds_core::error::WorldsError;
use worlds_core::status::{RunCounters, RunStatus};
use worlds_runner::ProgressEvent;

/// One SSE message. `sequence` is strictly increasing per run, starting at 1.
#[derive(Clone, Debug, PartialEq)]
pub struct SseMessage {
    pub sequence: u64,
    pub event: String,
    pub data: Value,
    pub terminal: bool,
}

#[derive(Debug)]
pub struct LiveState {
    pub status: RunStatus,
    pub counters: RunCounters,
    pub error: Option<WorldsError>,
    pub log: Vec<SseMessage>,
}

/// A run executed (or queued) by this process.
#[derive(Debug)]
pub struct Job {
    pub run_id: String,
    state: Mutex<LiveState>,
    tx: broadcast::Sender<SseMessage>,
}

impl Job {
    pub fn new(run_id: String, counters: RunCounters) -> Arc<Job> {
        let (tx, _) = broadcast::channel(1024);
        Arc::new(Job {
            run_id,
            state: Mutex::new(LiveState {
                status: RunStatus::Queued,
                counters,
                error: None,
                log: Vec::new(),
            }),
            tx,
        })
    }

    pub fn state(&self) -> MutexGuard<'_, LiveState> {
        // A poisoned lock only means a panic elsewhere; the data stays usable.
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Applies a runner event: updates status/counters and appends to the log.
    pub fn apply(&self, event: &ProgressEvent) {
        let mut state = self.state();
        let (status, counters, error, terminal) = match event {
            ProgressEvent::RunStarted { counters } => (RunStatus::Running, *counters, None, false),
            ProgressEvent::TrajectoryCompleted { counters, .. }
            | ProgressEvent::TrajectoryFailed { counters, .. } => {
                (state.status, *counters, None, false)
            }
            ProgressEvent::RunCompleted { status, counters } => (*status, *counters, None, true),
            ProgressEvent::RunFailed {
                status,
                counters,
                error,
            } => (*status, *counters, Some(error.clone()), true),
        };
        state.status = status;
        state.counters = counters;
        if error.is_some() {
            state.error = error;
        }
        let mut data = serde_json::to_value(event).unwrap_or_else(|_| json!({}));
        let event_name = data
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let sequence = state.log.len() as u64 + 1;
        data["sequence"] = json!(sequence);
        data["runId"] = json!(self.run_id);
        if !matches!(
            event,
            ProgressEvent::RunCompleted { .. } | ProgressEvent::RunFailed { .. }
        ) {
            data["status"] = json!(status);
        }
        let message = SseMessage {
            sequence,
            event: event_name,
            data,
            terminal,
        };
        state.log.push(message.clone());
        // No receivers is fine; the log keeps the message.
        let _ = self.tx.send(message);
    }

    /// Messages after `last_sequence`, whether the run is terminal, and a
    /// receiver subscribed *before* the snapshot so nothing falls in between.
    pub fn subscribe_after(
        &self,
        last_sequence: u64,
    ) -> (Vec<SseMessage>, bool, broadcast::Receiver<SseMessage>) {
        let state = self.state();
        let rx = self.tx.subscribe();
        let backlog = state
            .log
            .iter()
            .filter(|m| m.sequence > last_sequence)
            .cloned()
            .collect();
        (backlog, state.status.is_terminal(), rx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequences_are_monotonic_and_terminal_is_last() {
        let job = Job::new("R".into(), RunCounters::new(1));
        let mut c = RunCounters::new(1);
        job.apply(&ProgressEvent::RunStarted { counters: c });
        c.record_success().unwrap();
        job.apply(&ProgressEvent::TrajectoryCompleted {
            sample_index: 0,
            counters: c,
        });
        job.apply(&ProgressEvent::RunCompleted {
            status: RunStatus::Completed,
            counters: c,
        });
        let (log, terminal, _) = job.subscribe_after(0);
        assert!(terminal);
        assert_eq!(
            log.iter().map(|m| m.sequence).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(log.iter().filter(|m| m.terminal).count(), 1);
        assert_eq!(log[1].data["status"], "running");
        assert_eq!(log[1].data["counters"]["succeeded"], 1);
        let (after, _, _) = job.subscribe_after(2);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].event, "run_completed");
    }

    #[test]
    fn failure_keeps_error_in_state() {
        let job = Job::new("R".into(), RunCounters::new(1));
        let err = WorldsError::new(worlds_core::ErrorCode::W0302, "bad");
        job.apply(&ProgressEvent::RunFailed {
            status: RunStatus::Failed,
            counters: RunCounters::new(1),
            error: err.clone(),
        });
        assert_eq!(job.state().status, RunStatus::Failed);
        assert_eq!(job.state().error, Some(err));
    }
}
