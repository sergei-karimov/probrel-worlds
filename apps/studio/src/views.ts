// Pure render functions: data in, DOM out. No fetching, no timers.

import { histogramSvg } from "./chart";
import { h } from "./dom";
import { defaultBinCount, formatNumber, histogram, summarize } from "./histogram";
import { isTerminal, progressText, type RunState } from "./runState";
import type { ApiErrorBody, MetricsPage, PackDetail, RunStatus, RunView, TrajectoryEvents, ValidationStatus } from "./types";

const STATUS_TEXT: Record<RunStatus, string> = {
  queued: "Queued",
  running: "Running",
  completed: "Completed",
  completed_with_errors: "Completed with errors",
  failed: "Failed",
};

const VALIDATION_TEXT: Record<ValidationStatus, string> = {
  synthetic: "Synthetic model — not calibrated to data",
  unvalidated: "Unvalidated model",
  calibrated: "Calibrated model",
  validated: "Validated model",
};

export function errorBox(error: ApiErrorBody, prefix = "Error"): HTMLElement {
  return h(
    "div",
    { class: "error", role: "alert" },
    h("strong", {}, `${prefix} ${error.code}: `),
    error.message,
    error.path ? h("span", { class: "muted" }, ` (at ${error.path})`) : null,
  );
}

export function validationBadge(status: ValidationStatus): HTMLElement {
  return h("span", { class: `badge validation-${status}`, "data-testid": "validation-status" }, VALIDATION_TEXT[status]);
}

export function statusBadge(status: RunStatus): HTMLElement {
  return h("span", { class: `badge status-${status}`, "data-testid": "run-status" }, STATUS_TEXT[status]);
}

export function renderPackInfo(pack: PackDetail): HTMLElement {
  return h(
    "div",
    {},
    h("h2", {}, `${pack.title} `, h("span", { class: "muted" }, `v${pack.version}`)),
    h("p", {}, pack.description),
    h("p", {}, validationBadge(pack.validation.status)),
    h("p", { class: "muted small" }, pack.validation.summary),
  );
}

export function renderRunState(state: RunState): HTMLElement {
  switch (state.kind) {
    case "idle":
      return h("p", { class: "muted" }, "No run in progress. Start a run or open a saved run.");
    case "submitting":
      return h("p", { "aria-busy": "true" }, "Submitting run request…");
    case "rejected":
      return errorBox(state.error, "Run rejected");
    case "active": {
      const c = state.counters;
      return h(
        "div",
        {},
        h("p", {}, statusBadge(state.status), " ", h("code", {}, state.runId)),
        // The bar value is the number of trajectories that really finished.
        h("progress", { max: c.total, value: c.succeeded + c.failed, "aria-label": "Finished trajectories" }),
        h("p", { "data-testid": "progress-text" }, progressText(c)),
        state.lastTrajectoryError && !isTerminal(state.status)
          ? errorBox(state.lastTrajectoryError, "Latest trajectory failure")
          : null,
        state.error ? errorBox(state.error, "Run error") : null,
      );
    }
  }
}

/** Distribution of one metric over successful trajectories, with denominator. */
export function renderDistribution(page: MetricsPage, pack: PackDetail, metricId: string): HTMLElement {
  const spec = pack.metrics.find((m) => m.id === metricId);
  const label = spec?.label ?? metricId;
  const unit = spec?.unit ?? "";
  const values = page.records
    .filter((r) => r.status === "success")
    .map((r) => r.metrics[metricId])
    .filter((v): v is number => v !== undefined);
  const d = page.denominator;
  const denominator = h(
    "p",
    { "data-testid": "denominator" },
    `Based on ${String(values.length)} successful of ${String(d.requested)} requested trajectories`,
    d.failed > 0 ? ` (${String(d.failed)} failed and excluded)` : "",
    ".",
  );
  const stats = summarize(values);
  if (!stats) {
    return h("div", {}, denominator, h("p", { class: "empty" }, "No successful trajectories: there is no distribution to show."));
  }
  return h(
    "div",
    {},
    denominator,
    histogramSvg(histogram(values, defaultBinCount(values.length)), label, unit),
    h(
      "dl",
      { class: "stats" },
      h("dt", {}, "n"), h("dd", {}, String(stats.n)),
      h("dt", {}, "mean"), h("dd", {}, formatNumber(stats.mean)),
      h("dt", {}, "median"), h("dd", {}, formatNumber(stats.median)),
      h("dt", {}, "min"), h("dd", {}, formatNumber(stats.min)),
      h("dt", {}, "max"), h("dd", {}, formatNumber(stats.max)),
    ),
    h("p", { class: "muted small" }, "Empirical distribution of the model output. It describes the model, not the real world; with few trajectories the tails are unreliable."),
  );
}

export function renderTrajectory(t: TrajectoryEvents, pack: PackDetail): HTMLElement {
  const header = h("p", {}, `Trajectory ${String(t.sampleIndex)}: `, h("strong", {}, t.status === "success" ? "succeeded" : "failed"));
  if (t.status === "failed") {
    const e = t.error;
    return h(
      "div",
      {},
      header,
      e
        ? errorBox(
            { code: e.code, message: `${e.message}${e.probrelCode ? ` [Probrel ${e.probrelCode}]` : ""}${e.line !== null ? ` (model line ${String(e.line)})` : ""}`, path: null },
            `Trajectory failed (${e.stage})`,
          )
        : h("p", { class: "error" }, "Trajectory failed; no diagnostic was stored."),
      h("p", { class: "muted small" }, "A failed trajectory has no metrics and no events; it is excluded from the distribution."),
    );
  }
  if (t.events.length === 0) {
    return h("div", {}, header, h("p", { class: "empty" }, "This trajectory produced no events."));
  }
  const labelOf = (kind: string): string => pack.events.find((e) => e.kind === kind)?.label ?? kind;
  const unitOf = (kind: string): string => pack.events.find((e) => e.kind === kind)?.valueUnit ?? "";
  return h(
    "div",
    {},
    header,
    h(
      "table",
      { class: "events" },
      h("caption", {}, `${String(t.events.length)} events`),
      h(
        "thead",
        {},
        h("tr", {}, h("th", { scope: "col" }, pack.time.tickLabel), h("th", { scope: "col" }, "Event"), h("th", { scope: "col" }, "Entity"), h("th", { scope: "col", class: "num" }, "Value")),
      ),
      h(
        "tbody",
        {},
        ...t.events.map((e) =>
          h(
            "tr",
            {},
            h("td", {}, String(e.tick)),
            h("td", { title: e.kind }, labelOf(e.kind)),
            h("td", {}, e.entityId === "" ? "—" : e.entityId),
            h("td", { class: "num" }, `${formatNumber(e.value)} ${unitOf(e.kind)}`),
          ),
        ),
      ),
    ),
  );
}

function describeInterventions(run: RunView, pack: PackDetail | null): string {
  if (run.interventions.length === 0) return "base input";
  return run.interventions
    .map((iv) => {
      const label = pack?.parameters.find((p) => p.path === iv.path)?.label ?? iv.path;
      return `${label} = ${JSON.stringify(iv.value)}`;
    })
    .join(", ");
}

export function renderSavedRuns(
  runs: readonly RunView[],
  broken: readonly string[],
  pack: PackDetail | null,
  onOpen: (runId: string) => void,
): HTMLElement {
  if (runs.length === 0 && broken.length === 0) {
    return h("p", { class: "empty" }, "No saved runs in this workspace yet.");
  }
  const list = h("ul", { class: "runs" });
  for (const run of runs) {
    const button = h("button", { type: "button", "data-run-id": run.runId }, "Open");
    button.addEventListener("click", () => {
      onOpen(run.runId);
    });
    const damaged = run.integrity && !run.integrity.ok;
    list.append(
      h(
        "li",
        {},
        button,
        " ",
        statusBadge(run.status),
        " ",
        h("code", {}, run.runId),
        ` — ${run.packId}, N = ${String(run.requestedTrajectories)}, ${describeInterventions(run, pack)}, ${run.createdAt}`,
        damaged ? h("span", { class: "error-inline" }, " — damaged or incomplete (W0400)") : null,
      ),
    );
  }
  for (const id of broken) list.append(h("li", { class: "error-inline" }, `${id}: manifest unreadable`));
  return list;
}
