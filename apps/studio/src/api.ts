// HTTP client of the local Worlds API. Every response is decoded and
// validated; API errors surface as ApiFailure with the stable code.

import {
  decodeApiError,
  decodeMetricsPage,
  decodePack,
  decodePackList,
  decodeRun,
  decodeRunList,
  decodeTrajectoryEvents,
} from "./decode";
import type { ApiErrorBody, Intervention, MetricsPage, PackDetail, PackSummary, RunStatus, RunView, TrajectoryEvents } from "./types";

const BASE = "/api/v0.1";

export class ApiFailure extends Error {
  readonly status: number;
  readonly body: ApiErrorBody;
  constructor(status: number, body: ApiErrorBody) {
    super(`${body.code}: ${body.message}`);
    this.name = "ApiFailure";
    this.status = status;
    this.body = body;
  }
}

/** Converts anything thrown by the client into an error body for display. */
export function toErrorBody(e: unknown): ApiErrorBody {
  if (e instanceof ApiFailure) return e.body;
  const message = e instanceof Error ? e.message : String(e);
  return { code: "STUDIO_CLIENT", message, path: null };
}

async function request(path: string, init?: RequestInit): Promise<unknown> {
  let res: Response;
  try {
    res = await fetch(`${BASE}${path}`, init);
  } catch (e) {
    throw new ApiFailure(0, { code: "STUDIO_NETWORK", message: `Backend is not reachable: ${String(e)}`, path: null });
  }
  let body: unknown;
  try {
    body = await res.json();
  } catch {
    body = null;
  }
  if (!res.ok) {
    const err =
      typeof body === "object" && body !== null && "error" in body
        ? decodeApiError(body.error)
        : { code: `HTTP_${String(res.status)}`, message: res.statusText, path: null };
    throw new ApiFailure(res.status, err);
  }
  return body;
}

export async function listPacks(): Promise<PackSummary[]> {
  return decodePackList(await request("/packs"));
}

export async function getPack(id: string): Promise<PackDetail> {
  return decodePack(await request(`/packs/${encodeURIComponent(id)}`));
}

export interface CreateRun {
  requestId: string;
  experimentId: string;
  experimentRevisionHash: string;
  trajectoryCount: number;
  interventions: Intervention[];
}

export async function createRun(body: CreateRun): Promise<{ runId: string; status: RunStatus }> {
  const raw = await request("/runs", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const run = raw as { runId?: unknown; status?: unknown };
  if (typeof run.runId !== "string" || typeof run.status !== "string") {
    throw new ApiFailure(0, { code: "STUDIO_DECODE", message: "Unexpected run creation response", path: null });
  }
  return { runId: run.runId, status: run.status as RunStatus };
}

export async function getRun(runId: string): Promise<RunView> {
  return decodeRun(await request(`/runs/${encodeURIComponent(runId)}`));
}

export async function listRuns(): Promise<{ runs: RunView[]; broken: string[] }> {
  return decodeRunList(await request("/runs"));
}

export async function getMetrics(runId: string): Promise<MetricsPage> {
  return decodeMetricsPage(await request(`/runs/${encodeURIComponent(runId)}/metrics`));
}

export async function getEvents(runId: string, sampleIndex: number): Promise<TrajectoryEvents> {
  return decodeTrajectoryEvents(
    await request(`/runs/${encodeURIComponent(runId)}/events?sampleIndex=${String(sampleIndex)}`),
  );
}

export async function getManifest(runId: string): Promise<unknown> {
  return request(`/runs/${encodeURIComponent(runId)}/manifest`);
}

export function streamUrl(runId: string): string {
  return `${BASE}/runs/${encodeURIComponent(runId)}/stream`;
}
