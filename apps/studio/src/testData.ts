// Explicit test data for component tests only. Never imported by production code.

import type { MetricsPage, PackDetail } from "./types";

export const PACK: PackDetail = {
  id: "m0-cyberfork",
  version: "0.1.0-m0",
  title: "M0 CyberFork",
  description: "Test pack <b>not html</b>",
  validation: { status: "synthetic", summary: "Not calibrated." },
  time: { tickLabel: "month", horizonTicks: 12 },
  parameters: [{ path: "/company/protection_score", label: "Protection score", type: "number", minimum: 0, maximum: 1, unit: "score 0..1", description: null }],
  metrics: [
    { id: "annual_loss", label: "Annual loss", unit: "units" },
    { id: "incident_count", label: "Incidents", unit: "incidents" },
  ],
  events: [{ kind: "incident.integrity", label: "Integrity incident", valueUnit: "units" }],
  primaryMetric: "annual_loss",
  baseInput: { company: { protection_score: 0.7 } },
  defaultExperiment: { id: "m0-cyberfork-default", revisionHash: "blake3:rev", trajectories: 20, maxTrajectories: 5000 },
};

export function page(values: (number | null)[]): MetricsPage {
  const records = values.map((v, i) =>
    v === null
      ? { sampleIndex: i, status: "failed" as const, metrics: {}, eventCount: 0, errorCode: "W0301" }
      : { sampleIndex: i, status: "success" as const, metrics: { annual_loss: v, incident_count: 1 }, eventCount: 1, errorCode: null },
  );
  const failed = values.filter((v) => v === null).length;
  return {
    runId: "01JTESTRUN0000000000000000",
    status: failed === 0 ? "completed" : failed === values.length ? "failed" : "completed_with_errors",
    denominator: { requested: values.length, succeeded: values.length - failed, failed },
    records,
    total: values.length,
  };
}
