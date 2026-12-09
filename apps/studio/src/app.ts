// Studio controller: one screen with Pack, Setup, Run, Result, Saved runs
// and Manifest. All results come from the API; the run is followed via SSE.

import * as api from "./api";
import { h, replace } from "./dom";
import { decodeStreamMessage } from "./decode";
import { isTerminal, reduceRun, type RunAction, type RunState } from "./runState";
import type { MetricsPage, PackDetail, PackSummary, RunView } from "./types";
import { checkParameter, checkTrajectoryCount, valueAtPointer } from "./validation";
import { errorBox, renderDistribution, renderPackInfo, renderRunState, renderSavedRuns, renderTrajectory } from "./views";

const STREAM_EVENTS = ["run_started", "trajectory_completed", "trajectory_failed", "run_completed", "run_failed"] as const;

export interface StudioDeps {
  /** EventSource factory; replaceable in tests. */
  openStream: (url: string) => EventSource;
  newRequestId: () => string;
}

const defaultDeps: StudioDeps = {
  openStream: (url) => new EventSource(url),
  newRequestId: () => crypto.randomUUID(),
};

function section(title: string, id: string): { root: HTMLElement; body: HTMLElement } {
  const body = h("div", { id: `${id}-body` });
  const root = h("section", { id, "aria-labelledby": `${id}-title` }, h("h2", { id: `${id}-title` }, title), body);
  return { root, body };
}

export class Studio {
  private readonly deps: StudioDeps;
  private readonly el = {
    packs: section("Pack", "pack"),
    setup: section("Setup", "setup"),
    run: section("Run", "run"),
    result: section("Result", "result"),
    saved: section("Saved runs", "saved"),
    manifest: section("Manifest", "manifest"),
  };
  private packs: PackSummary[] = [];
  private pack: PackDetail | null = null;
  private run: RunState = { kind: "idle" };
  private stream: EventSource | null = null;
  private metrics: MetricsPage | null = null;
  private metricId = "";
  private paramInput: HTMLInputElement | null = null;
  private nInput: HTMLInputElement | null = null;
  private runButton: HTMLButtonElement | null = null;

  constructor(private readonly root: HTMLElement, deps: Partial<StudioDeps> = {}) {
    this.deps = { ...defaultDeps, ...deps };
    replace(
      root,
      h("header", {}, h("h1", {}, "Probrel Worlds Studio"), h("p", { class: "muted" }, "M0 walking skeleton — real Probrel runs, one world, no shared noise, no Fork World.")),
      h("main", {}, ...Object.values(this.el).map((x) => x.root)),
    );
  }

  async start(): Promise<void> {
    replace(this.el.packs.body, h("p", { "aria-busy": "true" }, "Loading packs…"));
    try {
      this.packs = await api.listPacks();
    } catch (e) {
      replace(this.el.packs.body, errorBox(api.toErrorBody(e), "Cannot load packs"));
      return;
    }
    if (this.packs.length === 0) {
      replace(this.el.packs.body, h("p", { class: "empty" }, "No runnable packs were found by the backend."));
      return;
    }
    const first = this.packs[0];
    if (first) await this.selectPack(first.id);
    await this.refreshSaved();
    const fromHash = /^#run=([0-9A-Z]{26})$/.exec(window.location.hash)?.[1];
    if (fromHash) await this.openRun(fromHash);
  }

  private async selectPack(id: string): Promise<void> {
    try {
      this.pack = await api.getPack(id);
    } catch (e) {
      replace(this.el.packs.body, errorBox(api.toErrorBody(e), "Cannot load pack"));
      return;
    }
    const pack = this.pack;
    this.metricId = pack.primaryMetric;
    const select = h("select", { id: "pack-select" });
    for (const p of this.packs) {
      const opt = h("option", { value: p.id }, `${p.title} (${p.id})`);
      opt.selected = p.id === id;
      select.append(opt);
    }
    select.addEventListener("change", () => void this.selectPack(select.value));
    replace(this.el.packs.body, h("label", { for: "pack-select" }, "World Pack "), select, renderPackInfo(pack));
    this.renderSetup(pack);
    this.renderRun();
  }

  private renderSetup(pack: PackDetail): void {
    const param = pack.parameters[0];
    const nInput = h("input", { id: "n-input", type: "number", min: 1, max: pack.defaultExperiment.maxTrajectories, step: 1, value: pack.defaultExperiment.trajectories, inputmode: "numeric" });
    const nError = h("p", { id: "n-error", class: "field-error", "aria-live": "polite" });
    const runButton = h("button", { type: "submit", id: "run-button" }, "Run");
    const form = h("form", { novalidate: true });
    this.nInput = nInput;
    this.runButton = runButton;
    this.paramInput = null;

    if (param) {
      const current = valueAtPointer(pack.baseInput, param.path);
      const input = h("input", {
        id: "param-input",
        type: "number",
        min: param.minimum,
        max: param.maximum,
        step: param.type === "integer" ? 1 : "any",
        value: current ?? "",
        "aria-describedby": "param-help param-error",
      });
      this.paramInput = input;
      form.append(
        h("label", { for: "param-input" }, `${param.label} (${param.unit}, ${String(param.minimum)}–${String(param.maximum)})`),
        input,
        h("p", { id: "param-help", class: "muted small" }, `${param.path} — base value ${current === null ? "unknown" : String(current)}. ${param.description ?? ""}`),
        h("p", { id: "param-error", class: "field-error", "aria-live": "polite" }),
      );
      input.addEventListener("input", () => {
        this.validateSetup();
      });
    }
    form.append(
      h("label", { for: "n-input" }, `Trajectories N (1–${String(pack.defaultExperiment.maxTrajectories)})`),
      nInput,
      nError,
      runButton,
    );
    nInput.addEventListener("input", () => {
      this.validateSetup();
    });
    form.addEventListener("submit", (ev) => {
      ev.preventDefault();
      void this.submitRun();
    });
    replace(this.el.setup.body, form);
    this.validateSetup();
  }

  /** Validates inputs; returns the request parts, or null when invalid. */
  private validateSetup(): { n: number; value: number | null } | null {
    const pack = this.pack;
    if (!pack || !this.nInput || !this.runButton) return null;
    let ok = true;
    let value: number | null = null;
    const param = pack.parameters[0];
    if (param && this.paramInput) {
      const checked = checkParameter(param, this.paramInput.value);
      const msg = this.root.querySelector("#param-error");
      if (msg) msg.textContent = checked.ok ? "" : checked.message;
      this.paramInput.setAttribute("aria-invalid", String(!checked.ok));
      if (checked.ok) value = checked.value;
      else ok = false;
    }
    const n = checkTrajectoryCount(this.nInput.value, pack.defaultExperiment.maxTrajectories);
    const nMsg = this.root.querySelector("#n-error");
    if (nMsg) nMsg.textContent = n.ok ? "" : n.message;
    this.nInput.setAttribute("aria-invalid", String(!n.ok));
    if (!n.ok) ok = false;
    const busy = this.run.kind === "submitting" || (this.run.kind === "active" && !isTerminal(this.run.status));
    this.runButton.disabled = !ok || busy;
    return ok && n.ok ? { n: n.value, value } : null;
  }

  private dispatch(action: RunAction): void {
    this.run = reduceRun(this.run, action);
    this.renderRun();
    this.validateSetup();
  }

  private renderRun(): void {
    replace(this.el.run.body, renderRunState(this.run));
  }

  private async submitRun(): Promise<void> {
    const pack = this.pack;
    const setup = this.validateSetup();
    if (!pack || !setup) return;
    const param = pack.parameters[0];
    this.dispatch({ type: "submit" });
    try {
      const created = await api.createRun({
        requestId: this.deps.newRequestId(),
        experimentId: pack.defaultExperiment.id,
        experimentRevisionHash: pack.defaultExperiment.revisionHash,
        trajectoryCount: setup.n,
        interventions: param && setup.value !== null ? [{ op: "set", path: param.path, value: setup.value }] : [],
      });
      this.dispatch({ type: "accepted", runId: created.runId, status: created.status, counters: { total: setup.n, succeeded: 0, failed: 0 }, error: null });
      window.history.replaceState(null, "", `#run=${created.runId}`);
      this.clearResult("Waiting for the run to finish…");
      this.follow(created.runId);
      await this.refreshSaved();
    } catch (e) {
      this.dispatch({ type: "rejected", error: api.toErrorBody(e) });
    }
  }

  /** Follows real progress over SSE; loads results at the terminal event. */
  private follow(runId: string): void {
    this.stream?.close();
    const source = this.deps.openStream(api.streamUrl(runId));
    this.stream = source;
    for (const type of STREAM_EVENTS) {
      source.addEventListener(type, (ev) => {
        try {
          const message = decodeStreamMessage(type, (ev as MessageEvent<string>).data);
          this.dispatch({ type: "stream", message });
        } catch (e) {
          this.dispatch({ type: "rejected", error: api.toErrorBody(e) });
        }
        if (type === "run_completed" || type === "run_failed") {
          source.close();
          void this.afterTerminal(runId);
        }
      });
    }
    source.addEventListener("error", () => {
      // EventSource reconnects with Last-Event-ID by itself; a closed stream
      // is reported, not hidden, and the stored state is re-read.
      if (source.readyState === EventSource.CLOSED) void this.openRun(runId);
    });
  }

  private async afterTerminal(runId: string): Promise<void> {
    await this.loadResult(runId);
    await this.refreshSaved();
  }

  async openRun(runId: string): Promise<void> {
    let view: RunView;
    try {
      view = await api.getRun(runId);
    } catch (e) {
      this.dispatch({ type: "rejected", error: api.toErrorBody(e) });
      return;
    }
    if (this.pack?.id !== view.packId && this.packs.some((p) => p.id === view.packId)) {
      await this.selectPack(view.packId);
    }
    window.history.replaceState(null, "", `#run=${runId}`);
    this.dispatch({ type: "accepted", runId, status: view.status, counters: view.counters, error: view.error ?? view.integrity?.error ?? null });
    if (view.integrity && !view.integrity.ok) {
      this.clearResult(null);
      replace(this.el.result.body, errorBox(view.integrity.error ?? { code: "W0400", message: "Run is damaged or incomplete.", path: null }, "Run cannot be shown"));
      return;
    }
    if (isTerminal(view.status)) await this.loadResult(runId);
    else if (view.live) {
      this.clearResult("Waiting for the run to finish…");
      this.follow(runId);
    }
  }

  private clearResult(message: string | null): void {
    this.metrics = null;
    replace(this.el.result.body, message ? h("p", { class: "muted" }, message) : null);
    replace(this.el.manifest.body);
  }

  private async loadResult(runId: string): Promise<void> {
    const pack = this.pack;
    if (!pack) return;
    try {
      this.metrics = await api.getMetrics(runId);
    } catch (e) {
      replace(this.el.result.body, errorBox(api.toErrorBody(e), "Cannot load results"));
      return;
    }
    this.renderResult(runId, pack, this.metrics);
    this.renderManifestToggle(runId);
  }

  private renderResult(runId: string, pack: PackDetail, page: MetricsPage): void {
    const metricSelect = h("select", { id: "metric-select" });
    for (const m of pack.metrics) {
      const opt = h("option", { value: m.id }, m.label);
      opt.selected = m.id === this.metricId;
      metricSelect.append(opt);
    }
    const chart = h("div", { id: "distribution" }, renderDistribution(page, pack, this.metricId));
    metricSelect.addEventListener("change", () => {
      this.metricId = metricSelect.value;
      replace(chart, renderDistribution(page, pack, this.metricId));
    });

    const maxIndex = Math.max(0, page.denominator.requested - 1);
    const firstWithEvents = page.records.find((r) => r.eventCount > 0)?.sampleIndex ?? 0;
    const sampleInput = h("input", { id: "sample-input", type: "number", min: 0, max: maxIndex, step: 1, value: firstWithEvents });
    const failedIdx = page.records.filter((r) => r.status === "failed").map((r) => r.sampleIndex);
    const trajectory = h("div", { id: "trajectory", "aria-live": "polite" });
    const show = async (): Promise<void> => {
      const k = Number(sampleInput.value);
      if (!Number.isInteger(k) || k < 0 || k > maxIndex) {
        replace(trajectory, h("p", { class: "field-error" }, `sampleIndex must be between 0 and ${String(maxIndex)}.`));
        return;
      }
      replace(trajectory, h("p", { "aria-busy": "true" }, "Loading events…"));
      try {
        replace(trajectory, renderTrajectory(await api.getEvents(runId, k), pack));
      } catch (e) {
        replace(trajectory, errorBox(api.toErrorBody(e), "Cannot load events"));
      }
    };
    sampleInput.addEventListener("change", () => void show());
    const showButton = h("button", { type: "button" }, "Show events");
    showButton.addEventListener("click", () => void show());

    replace(
      this.el.result.body,
      h("label", { for: "metric-select" }, "Metric "),
      metricSelect,
      chart,
      h("h3", {}, "Trajectory events"),
      h("label", { for: "sample-input" }, `sampleIndex (0–${String(maxIndex)}) `),
      sampleInput,
      " ",
      showButton,
      failedIdx.length > 0 ? h("p", { class: "muted small" }, `Failed trajectories: ${failedIdx.slice(0, 20).join(", ")}${failedIdx.length > 20 ? "…" : ""}`) : null,
      trajectory,
    );
    void show();
  }

  private renderManifestToggle(runId: string): void {
    const pre = h("pre", { id: "manifest-json", tabindex: 0 });
    const button = h("button", { type: "button", "aria-controls": "manifest-json" }, "Show manifest.json");
    button.addEventListener("click", () => {
      void (async () => {
        try {
          pre.textContent = JSON.stringify(await api.getManifest(runId), null, 2);
        } catch (e) {
          replace(pre, errorBox(api.toErrorBody(e), "Cannot load manifest"));
        }
      })();
    });
    replace(this.el.manifest.body, button, pre);
  }

  private async refreshSaved(): Promise<void> {
    try {
      const { runs, broken } = await api.listRuns();
      replace(this.el.saved.body, renderSavedRuns(runs, broken, this.pack, (id) => void this.openRun(id)));
    } catch (e) {
      replace(this.el.saved.body, errorBox(api.toErrorBody(e), "Cannot list runs"));
    }
  }
}
