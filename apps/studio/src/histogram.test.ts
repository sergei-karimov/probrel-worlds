import { describe, expect, it } from "vitest";
import { defaultBinCount, histogram, summarize } from "./histogram";

describe("histogram", () => {
  it("bins every value exactly once", () => {
    const values = [1, 2, 2, 3, 10];
    const bins = histogram(values, 3);
    expect(bins.reduce((a, b) => a + b.count, 0)).toBe(values.length);
    expect(bins[0]?.from).toBe(1);
    expect(bins[2]?.to).toBe(10);
    expect(bins[2]?.count).toBe(1);
  });

  it("returns no bins for no values", () => {
    expect(histogram([], 5)).toEqual([]);
  });

  it("puts identical values into one bin", () => {
    expect(histogram([4, 4, 4], 5)).toEqual([{ from: 4, to: 4, count: 3 }]);
  });
});

describe("summarize", () => {
  it("handles odd and even counts", () => {
    expect(summarize([3, 1, 2])?.median).toBe(2);
    expect(summarize([4, 1, 2, 3])?.median).toBe(2.5);
    expect(summarize([1, 2, 3, 4])?.mean).toBe(2.5);
  });

  it("returns null for an empty set instead of zeros", () => {
    expect(summarize([])).toBeNull();
  });
});

describe("defaultBinCount", () => {
  it("grows with n and stays bounded", () => {
    expect(defaultBinCount(1)).toBe(1);
    expect(defaultBinCount(200)).toBe(9);
    expect(defaultBinCount(1e9)).toBe(30);
  });
});
