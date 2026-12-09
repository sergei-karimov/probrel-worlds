import { describe, expect, it } from "vitest";
import { DecodeError, decodeMetricsPage, decodeStreamMessage, decodeTrajectoryEvents } from "./decode";

describe("decoders", () => {
  it("reject malformed metrics instead of defaulting", () => {
    expect(() => decodeMetricsPage({ runId: "R", status: "completed", denominator: { requested: 1, succeeded: 1, failed: 0 }, total: 1, records: [{ sampleIndex: 0, status: "success", metrics: { loss: "12" }, eventCount: 0 }] })).toThrow(DecodeError);
    expect(() => decodeMetricsPage({ runId: "R", status: "done", denominator: { requested: 1, succeeded: 1, failed: 0 }, total: 0, records: [] })).toThrow(DecodeError);
  });

  it("decodes a failed trajectory with its error and line", () => {
    const t = decodeTrajectoryEvents({
      runId: "R",
      sampleIndex: 1,
      trajectory: { status: "failed", errorCode: "W0301", eventCount: 0, metrics: {} },
      error: { code: "W0301", probrelCode: "P0506", stage: "execute", message: "bad shape", sourceSpan: { start: 1, end: 2, line: 8, column: 3 } },
      complete: false,
      events: [],
    });
    expect(t.status).toBe("failed");
    expect(t.error).toEqual({ code: "W0301", probrelCode: "P0506", stage: "execute", message: "bad shape", line: 8 });
  });

  it("decodes stream messages with counters", () => {
    const m = decodeStreamMessage("trajectory_completed", JSON.stringify({ type: "trajectory_completed", sequence: 4, status: "running", sampleIndex: 2, counters: { total: 10, succeeded: 3, failed: 0 }, runId: "R" }));
    expect(m).toMatchObject({ sequence: 4, status: "running", sampleIndex: 2, counters: { total: 10, succeeded: 3, failed: 0 } });
  });
});
