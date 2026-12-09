// Client-side checks driven by pack.json bounds, so invalid input is rejected
// before a run is requested. The backend validates again and is authoritative.

import type { ParameterSpec } from "./types";

export type Checked<T> = { ok: true; value: T } | { ok: false; message: string };

export function checkParameter(spec: ParameterSpec, raw: string): Checked<number> {
  const text = raw.trim();
  if (text === "") return { ok: false, message: `${spec.label} is required.` };
  const value = Number(text);
  if (!Number.isFinite(value)) return { ok: false, message: `${spec.label} must be a number.` };
  if (spec.type === "integer" && !Number.isInteger(value)) {
    return { ok: false, message: `${spec.label} must be a whole number.` };
  }
  if (value < spec.minimum || value > spec.maximum) {
    return { ok: false, message: `${spec.label} must be between ${String(spec.minimum)} and ${String(spec.maximum)}.` };
  }
  return { ok: true, value };
}

export function checkTrajectoryCount(raw: string, max: number): Checked<number> {
  const text = raw.trim();
  const value = Number(text);
  if (text === "" || !Number.isInteger(value)) return { ok: false, message: "N must be a whole number." };
  if (value < 1 || value > max) return { ok: false, message: `N must be between 1 and ${String(max)}.` };
  return { ok: true, value };
}

/** Reads the current value of a JSON pointer in the base input, if numeric. */
export function valueAtPointer(input: unknown, pointer: string): number | null {
  let node: unknown = input;
  for (const raw of pointer.split("/").slice(1)) {
    const key = raw.replaceAll("~1", "/").replaceAll("~0", "~");
    if (typeof node !== "object" || node === null || !(key in node)) return null;
    node = (node as Record<string, unknown>)[key];
  }
  return typeof node === "number" ? node : null;
}
