// Runtime validation of API JSON. Anything unexpected throws DecodeError;
// nothing is defaulted into a plausible-looking value.

import type {
  ApiErrorBody,
  Counters,
  Intervention,
  MetricSpec,
  MetricsPage,
  MetricsRecord,
  PackDetail,
  PackSummary,
  ParameterSpec,
  RunStatus,
  RunView,
  StreamMessage,
  TrajectoryError,
  TrajectoryEvent,
  TrajectoryEvents,
  ValidationStatus,
  EventKindSpec,
} from "./types";

export class DecodeError extends Error {
  constructor(where: string, what: string) {
    super(`Unexpected API data at ${where}: ${what}`);
    this.name = "DecodeError";
  }
}

type Obj = Record<string, unknown>;

function obj(v: unknown, at: string): Obj {
  if (typeof v !== "object" || v === null || Array.isArray(v)) throw new DecodeError(at, "expected object");
  return v as Obj;
}

function arr(v: unknown, at: string): unknown[] {
  if (!Array.isArray(v)) throw new DecodeError(at, "expected array");
  return v;
}

function str(v: unknown, at: string): string {
  if (typeof v !== "string") throw new DecodeError(at, "expected string");
  return v;
}

function num(v: unknown, at: string): number {
  if (typeof v !== "number" || !Number.isFinite(v)) throw new DecodeError(at, "expected finite number");
  return v;
}

function int(v: unknown, at: string): number {
  const n = num(v, at);
  if (!Number.isInteger(n) || n < 0) throw new DecodeError(at, "expected non-negative integer");
  return n;
}

function optStr(v: unknown, at: string): string | null {
  return v === undefined || v === null ? null : str(v, at);
}

function oneOf<T extends string>(v: unknown, allowed: readonly T[], at: string): T {
  const s = str(v, at);
  if (!(allowed as readonly string[]).includes(s)) throw new DecodeError(at, `unexpected value "${s}"`);
  return s as T;
}

const VALIDATION: readonly ValidationStatus[] = ["synthetic", "unvalidated", "calibrated", "validated"];
const RUN_STATUS: readonly RunStatus[] = ["queued", "running", "completed", "completed_with_errors", "failed"];

export function decodeCounters(v: unknown, at = "counters"): Counters {
  const o = obj(v, at);
  return { total: int(o.total, `${at}.total`), succeeded: int(o.succeeded, `${at}.succeeded`), failed: int(o.failed, `${at}.failed`) };
}

export function decodeApiError(v: unknown, at = "error"): ApiErrorBody {
  const o = obj(v, at);
  return { code: str(o.code, `${at}.code`), message: str(o.message, `${at}.message`), path: optStr(o.path, `${at}.path`) };
}

function optApiError(v: unknown, at: string): ApiErrorBody | null {
  return v === undefined || v === null ? null : decodeApiError(v, at);
}

export function decodePackList(v: unknown): PackSummary[] {
  return arr(obj(v, "packs response").packs, "packs").map((p, i) => {
    const o = obj(p, `packs[${String(i)}]`);
    return {
      id: str(o.id, "pack.id"),
      version: str(o.version, "pack.version"),
      title: str(o.title, "pack.title"),
      description: str(o.description, "pack.description"),
      validationStatus: oneOf(o.validationStatus, VALIDATION, "pack.validationStatus"),
    };
  });
}

function decodeParameter(v: unknown, at: string): ParameterSpec {
  const o = obj(v, at);
  return {
    path: str(o.path, `${at}.path`),
    label: str(o.label, `${at}.label`),
    type: oneOf(o.type, ["integer", "number"] as const, `${at}.type`),
    minimum: num(o.minimum, `${at}.minimum`),
    maximum: num(o.maximum, `${at}.maximum`),
    unit: str(o.unit, `${at}.unit`),
    description: optStr(o.description, `${at}.description`),
  };
}

function decodeMetricSpec(v: unknown, at: string): MetricSpec {
  const o = obj(v, at);
  return { id: str(o.id, `${at}.id`), label: str(o.label, `${at}.label`), unit: str(o.unit, `${at}.unit`) };
}

function decodeEventKind(v: unknown, at: string): EventKindSpec {
  const o = obj(v, at);
  return { kind: str(o.kind, `${at}.kind`), label: str(o.label, `${at}.label`), valueUnit: str(o.valueUnit, `${at}.valueUnit`) };
}

export function decodePack(v: unknown): PackDetail {
  const o = obj(v, "pack");
  const validation = obj(o.validation, "pack.validation");
  const time = obj(o.time, "pack.time");
  const exp = obj(o.defaultExperiment, "pack.defaultExperiment");
  const base = obj(o.baseWorld, "pack.baseWorld");
  return {
    id: str(o.id, "pack.id"),
    version: str(o.version, "pack.version"),
    title: str(o.title, "pack.title"),
    description: str(o.description, "pack.description"),
    validation: {
      status: oneOf(validation.status, VALIDATION, "pack.validation.status"),
      summary: str(validation.summary, "pack.validation.summary"),
    },
    time: { tickLabel: str(time.tickLabel, "pack.time.tickLabel"), horizonTicks: int(time.horizonTicks, "pack.time.horizonTicks") },
    parameters: arr(o.parameters, "pack.parameters").map((p, i) => decodeParameter(p, `pack.parameters[${String(i)}]`)),
    metrics: arr(o.metrics, "pack.metrics").map((m, i) => decodeMetricSpec(m, `pack.metrics[${String(i)}]`)),
    events: arr(o.events, "pack.events").map((e, i) => decodeEventKind(e, `pack.events[${String(i)}]`)),
    primaryMetric: str(obj(o.presentation, "pack.presentation").primaryMetric, "pack.presentation.primaryMetric"),
    baseInput: base.input,
    defaultExperiment: {
      id: str(exp.id, "experiment.id"),
      revisionHash: str(exp.revisionHash, "experiment.revisionHash"),
      trajectories: int(exp.trajectories, "experiment.trajectories"),
      maxTrajectories: int(exp.maxTrajectories, "experiment.maxTrajectories"),
    },
  };
}

function decodeIntervention(v: unknown, at: string): Intervention {
  const o = obj(v, at);
  return { op: str(o.op, `${at}.op`), path: str(o.path, `${at}.path`), value: o.value };
}

export function decodeRun(v: unknown): RunView {
  const o = obj(v, "run");
  let integrity: RunView["integrity"] = null;
  if (o.integrity !== undefined && o.integrity !== null) {
    const i = obj(o.integrity, "run.integrity");
    if (typeof i.ok !== "boolean") throw new DecodeError("run.integrity.ok", "expected boolean");
    integrity = { ok: i.ok, error: optApiError(i.error, "run.integrity.error") };
  }
  return {
    runId: str(o.runId, "run.runId"),
    packId: str(o.packId, "run.packId"),
    status: oneOf(o.status, RUN_STATUS, "run.status"),
    counters: decodeCounters(o.counters, "run.counters"),
    createdAt: str(o.createdAt, "run.createdAt"),
    requestedTrajectories: int(o.requestedTrajectories, "run.requestedTrajectories"),
    interventions: arr(o.interventions, "run.interventions").map((x, i) => decodeIntervention(x, `run.interventions[${String(i)}]`)),
    validationStatus: oneOf(o.validationStatus, VALIDATION, "run.validationStatus"),
    live: o.live === true,
    error: optApiError(o.error, "run.error"),
    integrity,
  };
}

/** Saved runs; entries the server could not read are kept as broken. */
export function decodeRunList(v: unknown): { runs: RunView[]; broken: string[] } {
  const runs: RunView[] = [];
  const broken: string[] = [];
  for (const [i, item] of arr(obj(v, "runs response").runs, "runs").entries()) {
    const o = obj(item, `runs[${String(i)}]`);
    if (o.status === undefined) broken.push(str(o.runId, `runs[${String(i)}].runId`));
    else runs.push(decodeRun(o));
  }
  return { runs, broken };
}

function decodeMetricsRecord(v: unknown, at: string): MetricsRecord {
  const o = obj(v, at);
  const metrics: Record<string, number> = {};
  for (const [k, x] of Object.entries(obj(o.metrics, `${at}.metrics`))) metrics[k] = num(x, `${at}.metrics.${k}`);
  return {
    sampleIndex: int(o.sampleIndex, `${at}.sampleIndex`),
    status: oneOf(o.status, ["success", "failed"] as const, `${at}.status`),
    metrics,
    eventCount: int(o.eventCount, `${at}.eventCount`),
    errorCode: optStr(o.errorCode, `${at}.errorCode`),
  };
}

export function decodeMetricsPage(v: unknown): MetricsPage {
  const o = obj(v, "metrics");
  const d = obj(o.denominator, "metrics.denominator");
  return {
    runId: str(o.runId, "metrics.runId"),
    status: oneOf(o.status, RUN_STATUS, "metrics.status"),
    denominator: {
      requested: int(d.requested, "denominator.requested"),
      succeeded: int(d.succeeded, "denominator.succeeded"),
      failed: int(d.failed, "denominator.failed"),
    },
    records: arr(o.records, "metrics.records").map((r, i) => decodeMetricsRecord(r, `records[${String(i)}]`)),
    total: int(o.total, "metrics.total"),
  };
}

function decodeEvent(v: unknown, at: string): TrajectoryEvent {
  const o = obj(v, at);
  if (typeof o.tick !== "number" || !Number.isInteger(o.tick)) throw new DecodeError(`${at}.tick`, "expected integer");
  return { tick: o.tick, kind: str(o.kind, `${at}.kind`), entityId: str(o.entityId, `${at}.entityId`), value: num(o.value, `${at}.value`) };
}

function decodeTrajectoryError(v: unknown): TrajectoryError | null {
  if (v === undefined || v === null) return null;
  const o = obj(v, "trajectory.error");
  let line: number | null = null;
  if (o.sourceSpan !== undefined && o.sourceSpan !== null) line = int(obj(o.sourceSpan, "error.sourceSpan").line, "error.sourceSpan.line");
  return {
    code: str(o.code, "error.code"),
    probrelCode: optStr(o.probrelCode, "error.probrelCode"),
    stage: str(o.stage, "error.stage"),
    message: str(o.message, "error.message"),
    line,
  };
}

export function decodeTrajectoryEvents(v: unknown): TrajectoryEvents {
  const o = obj(v, "events");
  const t = obj(o.trajectory, "events.trajectory");
  return {
    sampleIndex: int(o.sampleIndex, "events.sampleIndex"),
    status: oneOf(t.status, ["success", "failed"] as const, "trajectory.status"),
    error: decodeTrajectoryError(o.error),
    events: arr(o.events, "events.events").map((e, i) => decodeEvent(e, `events[${String(i)}]`)),
  };
}

export function decodeStreamMessage(type: string, data: string): StreamMessage {
  const o = obj(JSON.parse(data) as unknown, `stream ${type}`);
  return {
    type,
    sequence: int(o.sequence, "stream.sequence"),
    status: o.status === undefined ? null : oneOf(o.status, RUN_STATUS, "stream.status"),
    counters: decodeCounters(o.counters, "stream.counters"),
    sampleIndex: o.sampleIndex === undefined ? null : int(o.sampleIndex, "stream.sampleIndex"),
    error: optApiError(o.error, "stream.error"),
  };
}
