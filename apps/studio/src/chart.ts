// Histogram of one metric as plain SVG. Bars are derived only from `bins`.

import { s } from "./dom";
import { formatNumber, type Bin } from "./histogram";

export function histogramSvg(bins: readonly Bin[], label: string, unit: string): SVGElement {
  const width = 640;
  const height = 240;
  const pad = { left: 48, right: 12, top: 12, bottom: 40 };
  const plotW = width - pad.left - pad.right;
  const plotH = height - pad.top - pad.bottom;
  const maxCount = Math.max(1, ...bins.map((b) => b.count));
  const barW = bins.length > 0 ? plotW / bins.length : plotW;

  const svg = s("svg", {
    viewBox: `0 0 ${String(width)} ${String(height)}`,
    role: "img",
    "aria-label": `Histogram of ${label} (${unit}) over ${String(bins.reduce((a, b) => a + b.count, 0))} successful trajectories`,
    class: "histogram",
  });
  svg.append(s("line", { x1: pad.left, y1: pad.top + plotH, x2: pad.left + plotW, y2: pad.top + plotH, class: "axis" }));
  svg.append(s("line", { x1: pad.left, y1: pad.top, x2: pad.left, y2: pad.top + plotH, class: "axis" }));
  svg.append(s("text", { x: pad.left - 6, y: pad.top + 10, "text-anchor": "end", class: "tick" }, String(maxCount)));
  svg.append(s("text", { x: pad.left - 6, y: pad.top + plotH, "text-anchor": "end", class: "tick" }, "0"));

  bins.forEach((bin, i) => {
    const barH = (bin.count / maxCount) * plotH;
    const rect = s("rect", {
      x: pad.left + i * barW + 1,
      y: pad.top + plotH - barH,
      width: Math.max(1, barW - 2),
      height: barH,
      class: "bar",
      "data-count": bin.count,
    });
    rect.append(s("title", {}, `${formatNumber(bin.from)} – ${formatNumber(bin.to)}: ${String(bin.count)}`));
    svg.append(rect);
  });

  const first = bins[0];
  const last = bins[bins.length - 1];
  if (first && last) {
    svg.append(s("text", { x: pad.left, y: height - 22, class: "tick" }, formatNumber(first.from)));
    svg.append(s("text", { x: pad.left + plotW, y: height - 22, "text-anchor": "end", class: "tick" }, formatNumber(last.to)));
  }
  svg.append(s("text", { x: pad.left + plotW / 2, y: height - 6, "text-anchor": "middle", class: "axis-label" }, `${label}, ${unit}`));
  return svg;
}
