import { describe, expect, it } from "vitest";
import type { ParameterSpec } from "./types";
import { checkParameter, checkTrajectoryCount, valueAtPointer } from "./validation";

const protection: ParameterSpec = { path: "/company/protection_score", label: "Protection score", type: "number", minimum: 0, maximum: 1, unit: "score", description: null };
const chargers: ParameterSpec = { ...protection, path: "/depot/chargers", label: "Chargers", type: "integer", minimum: 1, maximum: 200 };

describe("checkParameter", () => {
  it("accepts values inside the declared range", () => {
    expect(checkParameter(protection, "0.25")).toEqual({ ok: true, value: 0.25 });
    expect(checkParameter(protection, "1")).toEqual({ ok: true, value: 1 });
  });

  it("rejects out-of-range, empty and non-numeric input", () => {
    expect(checkParameter(protection, "1.5").ok).toBe(false);
    expect(checkParameter(protection, "-0.1").ok).toBe(false);
    expect(checkParameter(protection, "").ok).toBe(false);
    expect(checkParameter(protection, "high").ok).toBe(false);
  });

  it("rejects fractions for integer parameters", () => {
    expect(checkParameter(chargers, "2.5").ok).toBe(false);
    expect(checkParameter(chargers, "32")).toEqual({ ok: true, value: 32 });
  });
});

describe("checkTrajectoryCount", () => {
  it("enforces 1..max whole numbers", () => {
    expect(checkTrajectoryCount("10", 5000)).toEqual({ ok: true, value: 10 });
    expect(checkTrajectoryCount("0", 5000).ok).toBe(false);
    expect(checkTrajectoryCount("5001", 5000).ok).toBe(false);
    expect(checkTrajectoryCount("2.5", 5000).ok).toBe(false);
  });
});

describe("valueAtPointer", () => {
  it("reads nested numbers and returns null when absent", () => {
    const input = { company: { protection_score: 0.7, country: "EE" } };
    expect(valueAtPointer(input, "/company/protection_score")).toBe(0.7);
    expect(valueAtPointer(input, "/company/country")).toBeNull();
    expect(valueAtPointer(input, "/nope/x")).toBeNull();
  });
});
