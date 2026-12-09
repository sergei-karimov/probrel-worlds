import { describe, expect, it } from "vitest";
import { progressText, reduceRun, type RunState } from "./runState";
import type { StreamMessage } from "./types";

const counters = (total: number, succeeded: number, failed: number) => ({ total, succeeded, failed });

function msg(partial: Partial<StreamMessage> & Pick<StreamMessage, "type" | "sequence">): StreamMessage {
  return { status: null, counters: counters(3, 0, 0), sampleIndex: null, error: null, ...partial };
}

function accepted(): RunState {
  return reduceRun({ kind: "idle" }, { type: "accepted", runId: "R", status: "queued", counters: counters(3, 0, 0), error: null });
}

describe("reduceRun", () => {
  it("moves through queued, running and completed only on stream facts", () => {
    let s = accepted();
    expect(s.kind === "active" && s.status).toBe("queued");
    s = reduceRun(s, { type: "stream", message: msg({ type: "run_started", sequence: 1, status: "running" }) });
    s = reduceRun(s, { type: "stream", message: msg({ type: "trajectory_completed", sequence: 2, status: "running", counters: counters(3, 1, 0) }) });
    expect(s.kind === "active" && s.counters).toEqual(counters(3, 1, 0));
    s = reduceRun(s, { type: "stream", message: msg({ type: "run_completed", sequence: 3, status: "completed", counters: counters(3, 3, 0) }) });
    expect(s.kind === "active" && s.status).toBe("completed");
  });

  it("keeps a run error after a later heartbeat", () => {
    let s = accepted();
    const error = { code: "W0301", message: "every trajectory failed", path: null };
    s = reduceRun(s, { type: "stream", message: msg({ type: "run_failed", sequence: 1, status: "failed", error, counters: counters(3, 0, 3) }) });
    s = reduceRun(s, { type: "stream", message: msg({ type: "heartbeat", sequence: 99 }) });
    expect(s.kind === "active" && s.error).toEqual(error);
    expect(s.kind === "active" && s.status).toBe("failed");
  });

  it("ignores replayed sequences after reconnect", () => {
    let s = accepted();
    s = reduceRun(s, { type: "stream", message: msg({ type: "trajectory_completed", sequence: 2, status: "running", counters: counters(3, 2, 0) }) });
    s = reduceRun(s, { type: "stream", message: msg({ type: "trajectory_completed", sequence: 1, status: "running", counters: counters(3, 1, 0) }) });
    expect(s.kind === "active" && s.counters.succeeded).toBe(2);
  });

  it("does not leave a terminal state", () => {
    let s = accepted();
    s = reduceRun(s, { type: "stream", message: msg({ type: "run_completed", sequence: 1, status: "completed_with_errors", counters: counters(3, 2, 1) }) });
    s = reduceRun(s, { type: "stream", message: msg({ type: "trajectory_completed", sequence: 2, status: "running" }) });
    expect(s.kind === "active" && s.status).toBe("completed_with_errors");
  });

  it("records the latest trajectory failure", () => {
    let s = accepted();
    const error = { code: "W0301", message: "Gamma shape", path: null };
    s = reduceRun(s, { type: "stream", message: msg({ type: "trajectory_failed", sequence: 1, status: "running", error, counters: counters(3, 0, 1) }) });
    expect(s.kind === "active" && s.lastTrajectoryError).toEqual(error);
  });
});

describe("progressText", () => {
  it("reports finished, succeeded and failed from counters", () => {
    expect(progressText(counters(10, 6, 2))).toBe("8 of 10 trajectories finished — 6 succeeded, 2 failed");
  });
});
