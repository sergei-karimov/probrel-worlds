// Component tests of the Studio controller. The API is stubbed here on
// purpose (allowed for component tests); the real path is covered by the
// backend API tests and the manual/browser scenario.

import { afterEach, describe, expect, it, vi } from "vitest";
import { Studio } from "./app";
import { PACK, page } from "./testData";

const RUN_ID = "01JTESTRUN0000000000000000";

const packJson = {
  id: PACK.id, version: PACK.version, title: PACK.title, description: PACK.description, abiVersion: "0.1-m0", entrypoint: "simulate",
  validation: { status: "synthetic", summary: "Not calibrated.", documentHash: "blake3:v" },
  computeHash: "blake3:c", distributionHash: "blake3:d",
  time: PACK.time, parameters: PACK.parameters.map((p) => ({ ...p, description: undefined })), metrics: PACK.metrics.map((m) => ({ ...m, aggregation: "distribution", direction: "lower_is_better" })),
  events: PACK.events, presentation: { primaryMetric: "annual_loss" },
  baseWorld: { id: "base", title: "Base", input: PACK.baseInput },
  defaultExperiment: { ...PACK.defaultExperiment, title: "Default", horizonTicks: 12, metricIds: ["annual_loss"], noise: { mode: "empty", namespace: "ns" } },
};

const runJson = {
  runId: RUN_ID, requestId: "r", packId: PACK.id, packVersion: PACK.version, experimentId: "m0-cyberfork-default",
  status: "completed_with_errors", counters: { total: 3, succeeded: 2, failed: 1 }, createdAt: "2026-12-07T00:00:00Z", finishedAt: "2026-12-07T00:00:01Z",
  requestedTrajectories: 3, interventions: [{ op: "set", path: "/company/protection_score", value: 0.3 }], resolvedHash: "blake3:r",
  validationStatus: "synthetic", results: {}, error: null, live: false, integrity: { ok: true },
};

function stubApi(overrides: Record<string, unknown> = {}): ReturnType<typeof vi.fn> {
  const routes: Record<string, unknown> = {
    "/api/v0.1/packs": { packs: [{ id: PACK.id, version: PACK.version, title: PACK.title, description: PACK.description, validationStatus: "synthetic" }], unavailable: [] },
    [`/api/v0.1/packs/${PACK.id}`]: packJson,
    "/api/v0.1/runs": { runs: [runJson] },
    [`/api/v0.1/runs/${RUN_ID}`]: runJson,
    [`/api/v0.1/runs/${RUN_ID}/metrics`]: { ...page([100, null, 300]), metricIds: ["annual_loss"], offset: 0, limit: 10000 },
    [`/api/v0.1/runs/${RUN_ID}/events?sampleIndex=0`]: { runId: RUN_ID, sampleIndex: 0, trajectory: { status: "success", errorCode: null, eventCount: 1, metrics: {} }, error: null, complete: true, events: [{ worldId: "base", sampleIndex: 0, tick: 2, kind: "incident.integrity", entityId: "company", value: 100 }] },
    ...overrides,
  };
  const fetchMock = vi.fn((url: string) => {
    const body = routes[url];
    if (body === undefined) return Promise.resolve(new Response(JSON.stringify({ error: { code: "API_NOT_FOUND", message: "nope" } }), { status: 404 }));
    if (body instanceof Response) return Promise.resolve(body);
    return Promise.resolve(new Response(JSON.stringify(body), { status: 200 }));
  });
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

async function settle(): Promise<void> {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
}

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
});

describe("Studio", () => {
  it("opens a saved run after reload and shows distribution, denominator and events", async () => {
    stubApi();
    window.history.replaceState(null, "", `/#run=${RUN_ID}`);
    const root = document.createElement("div");
    document.body.append(root);
    await new Studio(root).start();
    await settle();

    expect(root.querySelector("[data-testid=run-status]")?.textContent).toBe("Completed with errors");
    expect(root.querySelector("[data-testid=denominator]")?.textContent).toContain("2 successful of 3 requested");
    expect(root.querySelectorAll("#trajectory tbody tr")).toHaveLength(1);
    expect(root.querySelector("#saved-body")?.textContent).toContain("Protection score = 0.3");
  });

  it("disables Run for an invalid parameter", async () => {
    stubApi();
    const root = document.createElement("div");
    document.body.append(root);
    await new Studio(root).start();
    const input = root.querySelector<HTMLInputElement>("#param-input");
    const button = root.querySelector<HTMLButtonElement>("#run-button");
    expect(input?.value).toBe("0.7");
    expect(button?.disabled).toBe(false);
    if (!input) throw new Error("no input");
    input.value = "1.5";
    input.dispatchEvent(new Event("input"));
    expect(button?.disabled).toBe(true);
    expect(root.querySelector("#param-error")?.textContent).toContain("between 0 and 1");
  });

  it("shows an API error instead of results", async () => {
    stubApi({ "/api/v0.1/packs": new Response(JSON.stringify({ error: { code: "W0400", message: "disk broken" } }), { status: 500 }) });
    const root = document.createElement("div");
    document.body.append(root);
    await new Studio(root).start();
    expect(root.querySelector("[role=alert]")?.textContent).toContain("W0400");
  });

  it("shows a damaged saved run as an error, not as a result", async () => {
    stubApi({ [`/api/v0.1/runs/${RUN_ID}`]: { ...runJson, integrity: { ok: false, error: { code: "W0400", message: "events.jsonl does not match eventsHash" } } } });
    const root = document.createElement("div");
    document.body.append(root);
    const studio = new Studio(root);
    await studio.start();
    await studio.openRun(RUN_ID);
    await settle();
    expect(root.querySelector("#result-body")?.textContent).toContain("eventsHash");
    expect(root.querySelector("#result-body svg")).toBeNull();
  });
});
