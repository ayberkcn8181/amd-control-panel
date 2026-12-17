<script lang="ts">
  import Card from "../components/Card.svelte";
  import LineChart from "../components/LineChart.svelte";
  import Toggle from "../components/Toggle.svelte";
  import { celsius, mhz, pct, watts } from "../format";
  import { t } from "../i18n/index.svelte";
  import { app, HISTORY_LENGTH } from "../store.svelte";

  const h = $derived(app.history);
  const series = (key: string) => h[key] ?? [];
  const cores = $derived(app.metrics?.cpu.cores ?? []);
  const coreMax = $derived(app.system?.cpu.hw_max_mhz ?? Math.max(1, ...cores.map((c) => c.mhz ?? 0)));
  const vramMiB = (v: number | null) => (v == null ? "—" : v >= 1024 ? `${(v / 1024).toFixed(1)} GB` : `${Math.round(v)} MB`);

  let asTable = $state(false);
  let hoverCore = $state<number | null>(null);
</script>

<div class="page">
  <div class="row">
    <h1>{t("perf.title")}</h1>
    <span class="muted">{t("perf.window", { n: Math.round((HISTORY_LENGTH * app.refreshMs) / 1000) })}</span>
  </div>

  <Card title={t("home.cpu")} subtitle={app.system?.cpu.model}>
    <div class="charts">
      <LineChart title={t("perf.cpu_usage")} data={series("cpu.usage")} color="var(--series-cpu)" format={pct} max={100} intervalMs={app.refreshMs} />
      <LineChart title={t("perf.cpu_temp")} data={series("cpu.temp")} color="var(--series-cpu)" format={celsius} max={100} intervalMs={app.refreshMs} />
      <LineChart title={t("perf.cpu_clock")} data={series("cpu.clock")} color="var(--series-cpu)" format={mhz} max={app.system?.cpu.hw_max_mhz ?? undefined} intervalMs={app.refreshMs} />
      {#if app.system?.cpu_caps.package_power || series("cpu.power").some((v) => v != null)}
        <LineChart title={t("perf.cpu_power")} data={series("cpu.power")} color="var(--series-cpu)" format={(v) => watts(v)} intervalMs={app.refreshMs} />
      {/if}
    </div>
  </Card>

  <Card title={t("perf.cores")}>
    {#snippet actions()}
      <label class="row hint">{t("perf.table")} <Toggle bind:checked={asTable} label={t("perf.table")} /></label>
    {/snippet}
    {#if asTable}
      <table>
        <thead><tr><th>CPU</th><th>{t("home.clock")}</th><th>{t("perf.usage")}</th></tr></thead>
        <tbody>
          {#each cores as c (c.cpu)}
            <tr><td>{c.cpu}</td><td class="num">{c.online ? mhz(c.mhz) : t("perf.offline")}</td><td class="num">{c.online ? pct(c.usage_percent) : "—"}</td></tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <div class="bars" role="list">
        {#each cores as c (c.cpu)}
          {@const frac = c.online && c.mhz ? Math.min(1, c.mhz / coreMax) : 0}
          <div
            class="bar"
            role="listitem"
            aria-label="{t('perf.core', { n: c.cpu })}: {c.online ? mhz(c.mhz) : t('perf.offline')}"
            onpointerenter={() => (hoverCore = c.cpu)}
            onpointerleave={() => (hoverCore = null)}
          >
            <div class="col" class:offline={!c.online}>
              <div class="fill" class:hover={hoverCore === c.cpu} style:height="{frac * 100}%"></div>
            </div>
            <span class="lbl num">{c.cpu}</span>
            {#if hoverCore === c.cpu}
              <div class="tip">
                <strong class="num">{c.online ? mhz(c.mhz) : t("perf.offline")}</strong>
                <span>{t("perf.core", { n: c.cpu })}{c.online ? ` · ${pct(c.usage_percent)}` : ""}</span>
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </Card>

  {#each app.system?.gpus ?? [] as g (g.info.id)}
    {@const id = g.info.id}
    <Card title={t("home.gpu")} subtitle={g.info.name}>
      <div class="charts">
        <LineChart title={t("perf.gpu_usage")} data={series(`gpu.${id}.usage`)} color="var(--series-gpu)" format={pct} max={100} intervalMs={app.refreshMs} />
        <LineChart title={t("perf.gpu_temp")} data={series(`gpu.${id}.temp`)} color="var(--series-gpu)" format={celsius} max={100} intervalMs={app.refreshMs} />
        <LineChart title={t("perf.gpu_clock")} data={series(`gpu.${id}.clock`)} color="var(--series-gpu)" format={mhz} intervalMs={app.refreshMs} />
        <LineChart title={t("perf.gpu_power")} data={series(`gpu.${id}.power`)} color="var(--series-gpu)" format={(v) => watts(v)} intervalMs={app.refreshMs} />
        <LineChart
          title={t("perf.vram")}
          data={series(`gpu.${id}.vram`)}
          color="var(--series-gpu)"
          format={vramMiB}
          max={g.info.vram_total_bytes ? g.info.vram_total_bytes / 2 ** 20 : undefined}
          intervalMs={app.refreshMs}
        />
      </div>
    </Card>
  {/each}
</div>

<style>
  .charts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(380px, 1fr));
    gap: 22px 28px;
  }
  .bars {
    display: flex;
    gap: 2px;
    height: 150px;
    align-items: stretch;
  }
  .bar {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 6px;
    position: relative;
    min-width: 14px;
    outline-offset: 0;
    padding: 0 2px;
  }
  .col {
    flex: 1;
    display: flex;
    align-items: flex-end;
    border-bottom: 1px solid var(--grid);
  }
  .col.offline {
    background: repeating-linear-gradient(45deg, transparent 0 5px, var(--panel-3) 5px 6px);
  }
  .fill {
    width: 100%;
    background: var(--series-cpu);
    border-radius: 4px 4px 0 0;
    transition: height 0.3s ease;
  }
  .fill.hover {
    filter: brightness(1.2);
  }
  .lbl {
    text-align: center;
    font-size: 11px;
    color: var(--faint);
  }
  .tip {
    position: absolute;
    bottom: 100%;
    left: 50%;
    transform: translate(-50%, -4px);
    background: var(--panel-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 5px 9px;
    font-size: 12px;
    white-space: nowrap;
    display: flex;
    flex-direction: column;
    z-index: 2;
    pointer-events: none;
  }
  .tip span {
    color: var(--muted);
  }
  table {
    border-collapse: collapse;
    width: 100%;
    max-width: 520px;
  }
  th,
  td {
    text-align: left;
    padding: 6px 12px;
    border-bottom: 1px solid var(--border);
  }
  th {
    color: var(--muted);
    font-weight: 500;
    font-size: 12.5px;
  }
</style>
