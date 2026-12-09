// Types of the Worlds M0 API (`/api/v0.1`). Values are produced by
// `decode.ts`, which validates every external JSON document at the boundary.

export type ValidationStatus = "synthetic" | "unvalidated" | "calibrated" | "validated";

export type RunStatus =
  | "queued"
  | "running"
  | "completed"
  | "completed_with_errors"
  | "failed";

export const TERMINAL_STATUSES: readonly RunStatus[] = ["completed", "completed_with_errors", "failed"];

export interface PackSummary {
  id: string;
  version: string;
  title: string;
  description: string;
  validationStatus: ValidationStatus;
}

export interface ParameterSpec {
  path: string;
  label: string;
  type: "integer" | "number";
  minimum: number;
  maximum: number;
  unit: string;
  description: string | null;
}

export interface MetricSpec {
  id: string;
  label: string;
  unit: string;
}

export interface EventKindSpec {
  kind: string;
  label: string;
  valueUnit: string;
}

export interface PackDetail {
  id: string;
  version: string;
  title: string;
  description: string;
  validation: { status: ValidationStatus; summary: string };
  time: { tickLabel: string; horizonTicks: number };
  parameters: ParameterSpec[];
  metrics: MetricSpec[];
  events: EventKindSpec[];
  primaryMetric: string;
  baseInput: unknown;
  defaultExperiment: {
    id: string;
    revisionHash: string;
    trajectories: number;
    maxTrajectories: number;
  };
}

export interface Counters {
  total: number;
  succeeded: number;
  failed: number;
}

export interface ApiErrorBody {
  code: string;
  message: string;
  path: string | null;
}

export interface Intervention {
  op: string;
  path: string;
  value: unknown;
}

export interface RunView {
  runId: string;
  packId: string;
  status: RunStatus;
  counters: Counters;
  createdAt: string;
  requestedTrajectories: number;
  interventions: Intervention[];
  validationStatus: ValidationStatus;
  live: boolean;
  error: ApiErrorBody | null;
  integrity: { ok: boolean; error: ApiErrorBody | null } | null;
}

export interface MetricsRecord {
  sampleIndex: number;
  status: "success" | "failed";
  metrics: Record<string, number>;
  eventCount: number;
  errorCode: string | null;
}

export interface MetricsPage {
  runId: string;
  status: RunStatus;
  denominator: { requested: number; succeeded: number; failed: number };
  records: MetricsRecord[];
  total: number;
}

export interface TrajectoryEvent {
  tick: number;
  kind: string;
  entityId: string;
  value: number;
}

export interface TrajectoryError {
  code: string;
  probrelCode: string | null;
  stage: string;
  message: string;
  line: number | null;
}

export interface TrajectoryEvents {
  sampleIndex: number;
  status: "success" | "failed";
  error: TrajectoryError | null;
  events: TrajectoryEvent[];
}

/** One message of the run SSE stream. */
export interface StreamMessage {
  type: string;
  sequence: number;
  status: RunStatus | null;
  counters: Counters;
  sampleIndex: number | null;
  error: ApiErrorBody | null;
}
