<script lang="ts">
  // Single-series time chart: 2px line over a faint area, recessive grid,
  // crosshair + tooltip on hover. The title names the series, so no legend.
  import { HISTORY_LENGTH } from "../store.svelte";

  let {
    title,
    data,
    color,
    format,
    min = 0,
    max,
    intervalMs,
  }: {
    title: string;
    data: (number | null)[];
    color: string;
    format: (v: number | null) => string;
    min?: number;
    /** Fixed upper bound; omitted means "auto" with headroom. */
    max?: number;
    intervalMs: number;
  } = $props();

  const H = 150;
  const PAD = { top: 10, right: 8, bottom: 20, left: 46 };

  let width = $state(400);
  let hover = $state<number | null>(null);

  const values = $derived(data.filter((v): v is number => v != null));
  const latest = $derived(data.length ? data[data.length - 1] : null);
  const yMax = $derived.by(() => {
    if (max != null) return max;
    const peak = values.length ? Math.max(...values) : 1;
    return niceCeil(peak * 1.15 || 1);
  });

  function niceCeil(v: number): number {
    const mag = 10 ** Math.floor(Math.log10(v));
    for (const step of [1, 2, 2.5, 5, 10]) if (step * mag >= v) return step * mag;
    return 10 * mag;
  }

  const plotW = $derived(Math.max(10, width - PAD.left - PAD.right));
  const plotH = H - PAD.top - PAD.bottom;
  // Newest sample is pinned to the right edge; the window is HISTORY_LENGTH samples.
  const xAt = (i: number) => PAD.left + plotW - ((data.length - 1 - i) / (HISTORY_LENGTH - 1)) * plotW;
  const yAt = (v: number) => PAD.top + plotH - ((v - min) / (yMax - min || 1)) * plotH;

  const segments = $derived.by(() => {
    const segs: { x: number; y: number }[][] = [];
    let cur: { x: number; y: number }[] = [];
    data.forEach((v, i) => {
      if (v == null) {
        if (cur.length) segs.push(cur);
        cur = [];
      } else cur.push({ x: xAt(i), y: yAt(Math.min(v, yMax)) });
    });
    if (cur.length) segs.push(cur);
    return segs;
  });

  const line = (s: { x: number; y: number }[]) => s.map((p, i) => `${i ? "L" : "M"}${p.x.toFixed(1)},${p.y.toFixed(1)}`).join("");
  const area = (s: { x: number; y: number }[]) =>
    `${line(s)}L${s[s.length - 1].x.toFixed(1)},${PAD.top + plotH}L${s[0].x.toFixed(1)},${PAD.top + plotH}Z`;

  const ticks = $derived([min, (min + yMax) / 2, yMax]);
  const windowSec = $derived(Math.round((HISTORY_LENGTH * intervalMs) / 1000));

  function onMove(e: PointerEvent) {
    const rect = (e.currentTarget as SVGElement).getBoundingClientRect();
    const x = e.clientX - rect.left;
    const fromRight = (PAD.left + plotW - x) / plotW;
    const i = Math.round(data.length - 1 - fromRight * (HISTORY_LENGTH - 1));
    hover = i >= 0 && i < data.length ? i : null;
  }

  const gradId = `g${Math.random().toString(36).slice(2)}`;
</script>

<div class="chart">
  <div class="head">
    <span class="title">{title}</span>
    <span class="value num">{format(latest)}</span>
  </div>
  <div class="plot" bind:clientWidth={width}>
    <svg
      {width}
      height={H}
      role="img"
      aria-label="{title}: {format(latest)}"
      onpointermove={onMove}
      onpointerleave={() => (hover = null)}
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color={color} stop-opacity="0.28" />
          <stop offset="1" stop-color={color} stop-opacity="0" />
        </linearGradient>
      </defs>
      {#each ticks as tick}
        <line class="grid" x1={PAD.left} x2={PAD.left + plotW} y1={yAt(tick)} y2={yAt(tick)} />
        <text class="axis" x={PAD.left - 8} y={yAt(tick) + 4} text-anchor="end">{format(tick)}</text>
      {/each}
      <text class="axis" x={PAD.left} y={H - 4}>-{windowSec}s</text>
      <text class="axis" x={PAD.left + plotW} y={H - 4} text-anchor="end">0s</text>
      {#each segments as s}
        <path d={area(s)} fill="url(#{gradId})" />
        <path d={line(s)} fill="none" stroke={color} stroke-width="2" stroke-linejoin="round" stroke-linecap="round" />
      {/each}
      {#if hover != null}
        {@const v = data[hover]}
        {@const x = xAt(hover)}
        <line class="crosshair" x1={x} x2={x} y1={PAD.top} y2={PAD.top + plotH} />
        {#if v != null}
          <circle cx={x} cy={yAt(Math.min(v, yMax))} r="4.5" fill={color} stroke="var(--panel)" stroke-width="2" />
        {/if}
      {/if}
    </svg>
    {#if hover != null}
      {@const x = xAt(hover)}
      {@const ago = ((data.length - 1 - hover) * intervalMs) / 1000}
      <div class="tooltip" style:left="{Math.min(x, width - 110)}px">
        <strong class="num">{format(data[hover])}</strong>
        <span><i style:background={color}></i>-{ago.toFixed(ago < 10 ? 1 : 0)}s</span>
      </div>
    {/if}
  </div>
</div>

<style>
  .chart {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
  }
  .title {
    color: var(--muted);
    font-size: 12.5px;
  }
  .value {
    font-size: 18px;
    font-weight: 600;
  }
  .plot {
    position: relative;
  }
  svg {
    display: block;
    overflow: visible;
  }
  .grid {
    stroke: var(--grid);
    stroke-width: 1;
  }
  .axis {
    fill: var(--faint);
    font-size: 10.5px;
    font-variant-numeric: tabular-nums;
  }
  .crosshair {
    stroke: var(--muted);
    stroke-width: 1;
    stroke-dasharray: 3 3;
  }
  .tooltip {
    position: absolute;
    top: 0;
    transform: translateX(8px);
    background: var(--panel-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 5px 9px;
    pointer-events: none;
    display: flex;
    flex-direction: column;
    font-size: 12px;
    white-space: nowrap;
  }
  .tooltip strong {
    font-size: 13px;
  }
  .tooltip span {
    color: var(--muted);
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .tooltip i {
    width: 10px;
    height: 2px;
    border-radius: 1px;
  }
</style>
