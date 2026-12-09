// Run state as a discriminated union. It changes only on facts reported by the
// backend (API responses and SSE messages), never on timers.

import { TERMINAL_STATUSES } from "./types";
import type { ApiErrorBody, Counters, RunStatus, StreamMessage } from "./types";

export type RunState =
  | { kind: "idle" }
  | { kind: "submitting" }
  | { kind: "rejected"; error: ApiErrorBody }
  | {
      kind: "active";
      runId: string;
      status: RunStatus;
      counters: Counters;
      lastSequence: number;
      error: ApiErrorBody | null;
      lastTrajectoryError: ApiErrorBody | null;
    };

export type RunAction =
  | { type: "submit" }
  | { type: "rejected"; error: ApiErrorBody }
  | { type: "accepted"; runId: string; status: RunStatus; counters: Counters; error: ApiErrorBody | null }
  | { type: "stream"; message: StreamMessage }
  | { type: "reset" };

export function isTerminal(status: RunStatus): boolean {
  return TERMINAL_STATUSES.includes(status);
}

export function reduceRun(state: RunState, action: RunAction): RunState {
  switch (action.type) {
    case "reset":
      return { kind: "idle" };
    case "submit":
      return { kind: "submitting" };
    case "rejected":
      return { kind: "rejected", error: action.error };
    case "accepted":
      return {
        kind: "active",
        runId: action.runId,
        status: action.status,
        counters: action.counters,
        lastSequence: 0,
        error: action.error,
        lastTrajectoryError: null,
      };
    case "stream": {
      if (state.kind !== "active") return state;
      const m = action.message;
      // Heartbeats carry no progress; replays of old sequences are ignored.
      if (m.type === "heartbeat" || m.sequence <= state.lastSequence) return state;
      // A terminal state is final.
      if (isTerminal(state.status)) return state;
      return {
        ...state,
        status: m.status ?? state.status,
        counters: m.counters,
        lastSequence: m.sequence,
        error: m.type === "run_failed" ? m.error : state.error,
        lastTrajectoryError: m.type === "trajectory_failed" ? m.error : state.lastTrajectoryError,
      };
    }
  }
}

/** Human summary of real counters: finished / total, with successes and failures. */
export function progressText(c: Counters): string {
  const finished = c.succeeded + c.failed;
  return `${String(finished)} of ${String(c.total)} trajectories finished — ${String(c.succeeded)} succeeded, ${String(c.failed)} failed`;
}
