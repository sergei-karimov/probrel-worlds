// Presentation of one metric's empirical distribution. Values always come
// from API data; nothing here invents or fills values.

export interface Bin {
  from: number;
  to: number;
  count: number;
}

export interface Summary {
  n: number;
  mean: number;
  min: number;
  max: number;
  median: number;
}

export function summarize(values: readonly number[]): Summary | null {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const n = sorted.length;
  const mid = Math.floor(n / 2);
  const median = n % 2 === 1 ? (sorted[mid] ?? 0) : ((sorted[mid - 1] ?? 0) + (sorted[mid] ?? 0)) / 2;
  const sum = sorted.reduce((a, b) => a + b, 0);
  return { n, mean: sum / n, min: sorted[0] ?? 0, max: sorted[n - 1] ?? 0, median };
}

/** Equal-width bins over [min, max]; the last bin includes max. */
export function histogram(values: readonly number[], binCount: number): Bin[] {
  if (values.length === 0 || binCount < 1) return [];
  const min = Math.min(...values);
  const max = Math.max(...values);
  if (min === max) return [{ from: min, to: max, count: values.length }];
  const width = (max - min) / binCount;
  const bins: Bin[] = Array.from({ length: binCount }, (_, i) => ({
    from: min + i * width,
    to: i === binCount - 1 ? max : min + (i + 1) * width,
    count: 0,
  }));
  for (const v of values) {
    const i = Math.min(binCount - 1, Math.floor((v - min) / width));
    const bin = bins[i];
    if (bin) bin.count += 1;
  }
  return bins;
}

/** Sturges' rule, clamped to [1, 30]. */
export function defaultBinCount(n: number): number {
  if (n <= 1) return 1;
  return Math.max(1, Math.min(30, Math.ceil(Math.log2(n) + 1)));
}

export function formatNumber(x: number): string {
  if (Number.isInteger(x)) return x.toLocaleString("en-US");
  const abs = Math.abs(x);
  if (abs >= 1000) return x.toLocaleString("en-US", { maximumFractionDigits: 0 });
  if (abs >= 1) return x.toLocaleString("en-US", { maximumFractionDigits: 2 });
  return x.toPrecision(3);
}
