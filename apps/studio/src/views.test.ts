import { describe, expect, it } from "vitest";
import { PACK, page } from "./testData";
import { renderDistribution, renderPackInfo, renderRunState, renderTrajectory } from "./views";

describe("renderDistribution", () => {
  it("draws bars from the passed API data and shows the denominator", () => {
    const el = renderDistribution(page([10, 20, 20, 30, null]), PACK, "annual_loss");
    const bars = [...el.querySelectorAll("rect.bar")];
    const total = bars.reduce((a, b) => a + Number(b.getAttribute("data-count")), 0);
    expect(total).toBe(4);
    expect(el.querySelector("[data-testid=denominator]")?.textContent).toBe(
      "Based on 4 successful of 5 requested trajectories (1 failed and excluded).",
    );
  });

  it("changes when the data changes (no constants in the chart)", () => {
    const a = renderDistribution(page([1, 2, 3]), PACK, "annual_loss");
    const b = renderDistribution(page([1, 1, 1, 1, 1, 1, 9]), PACK, "annual_loss");
    const counts = (el: HTMLElement) => [...el.querySelectorAll("rect.bar")].map((r) => r.getAttribute("data-count"));
    expect(counts(a)).not.toEqual(counts(b));
  });

  it("shows an empty state, not zeros, when nothing succeeded", () => {
    const el = renderDistribution(page([null, null]), PACK, "annual_loss");
    expect(el.querySelector("svg")).toBeNull();
    expect(el.textContent).toContain("No successful trajectories");
    expect(el.textContent).toContain("0 successful of 2 requested");
  });
});

describe("renderRunState", () => {
  it("shows status and real counters", () => {
    const el = renderRunState({ kind: "active", runId: "R", status: "running", counters: { total: 10, succeeded: 3, failed: 1 }, lastSequence: 5, error: null, lastTrajectoryError: null });
    expect(el.querySelector("[data-testid=run-status]")?.textContent).toBe("Running");
    expect(el.querySelector("progress")?.getAttribute("value")).toBe("4");
    expect(el.querySelector("[data-testid=progress-text]")?.textContent).toContain("4 of 10");
  });

  it("shows a rejected request with its code", () => {
    const el = renderRunState({ kind: "rejected", error: { code: "W0101", message: "out of range", path: "/company/protection_score" } });
    expect(el.getAttribute("role")).toBe("alert");
    expect(el.textContent).toContain("W0101");
    expect(el.textContent).toContain("/company/protection_score");
  });

  it("distinguishes completed_with_errors", () => {
    const el = renderRunState({ kind: "active", runId: "R", status: "completed_with_errors", counters: { total: 3, succeeded: 2, failed: 1 }, lastSequence: 5, error: null, lastTrajectoryError: null });
    expect(el.textContent).toContain("Completed with errors");
  });
});

describe("renderTrajectory", () => {
  it("lists events with pack labels", () => {
    const el = renderTrajectory({ sampleIndex: 3, status: "success", error: null, events: [{ tick: 4, kind: "incident.integrity", entityId: "company", value: 1234.5 }] }, PACK);
    expect(el.querySelectorAll("tbody tr")).toHaveLength(1);
    expect(el.textContent).toContain("Integrity incident");
  });

  it("shows a failed trajectory's error instead of empty data", () => {
    const el = renderTrajectory({ sampleIndex: 1, status: "failed", error: { code: "W0301", probrelCode: "P0506", stage: "execute", message: "bad", line: 8 }, events: [] }, PACK);
    expect(el.querySelector("[role=alert]")?.textContent).toContain("P0506");
    expect(el.textContent).toContain("line 8");
  });
});

describe("renderPackInfo", () => {
  it("shows validation status and escapes pack text", () => {
    const el = renderPackInfo(PACK);
    expect(el.querySelector("[data-testid=validation-status]")?.textContent).toContain("Synthetic");
    expect(el.querySelector("b")).toBeNull();
    expect(el.textContent).toContain("<b>not html</b>");
  });
});
