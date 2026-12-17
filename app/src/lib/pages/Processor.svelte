<script lang="ts">
  import ActionBar from "../components/ActionBar.svelte";
  import Banner from "../components/Banner.svelte";
  import Card from "../components/Card.svelte";
  import Segmented from "../components/Segmented.svelte";
  import Slider from "../components/Slider.svelte";
  import Stat from "../components/Stat.svelte";
  import Toggle from "../components/Toggle.svelte";
  import { api } from "../api";
  import { shallowEqual } from "../format";
  import { t } from "../i18n/index.svelte";
  import { app } from "../store.svelte";
  import type { CpuConfig } from "../types";

  const info = $derived(app.system?.cpu);
  const caps = $derived(app.system?.cpu_caps);
  const settings = $derived(app.state?.cpu);
  const ppdActive = $derived(!!(app.state?.ppd ?? app.system?.ppd));
  const threads = $derived(Array.from({ length: info?.threads ?? 0 }, (_, i) => i));

  interface Form {
    pstateMode: string;
    governor: string;
    epp: string;
    boost: boolean;
    minMhz: number;
    maxMhz: number;
    offline: number[];
  }

  const baseline = $derived<Form>({
    pstateMode: info?.pstate_mode ?? "",
    governor: settings?.governor ?? "",
    epp: settings?.epp ?? "",
    boost: settings?.boost ?? true,
    minMhz: settings?.min_mhz ?? info?.hw_min_mhz ?? 0,
    maxMhz: settings?.max_mhz ?? info?.hw_max_mhz ?? 0,
    offline: threads.filter((c) => settings && !settings.online.includes(c)),
  });

  let form = $state<Form>({ pstateMode: "", governor: "", epp: "", boost: true, minMhz: 0, maxMhz: 0, offline: [] });
  $effect(() => {
    form = { ...baseline, offline: [...baseline.offline] };
  });

  // Governor/EPP belong to power-profiles-daemon when it runs, so they are opt-in then.
  let advanced = $state(false);
  $effect(() => {
    advanced = !ppdActive || app.state?.config.cpu.epp != null;
  });

  const dirty = $derived(!shallowEqual(form, baseline));
  const pstateChanged = $derived(form.pstateMode !== baseline.pstateMode);

  function toggleCore(cpu: number) {
    form.offline = form.offline.includes(cpu) ? form.offline.filter((c) => c !== cpu) : [...form.offline, cpu].sort((a, b) => a - b);
  }

  function toConfig(): CpuConfig {
    // A mode switch re-initialises the driver and changes the available
    // governors/EPP values, so it is applied on its own.
    if (pstateChanged) return { ...app.state?.config.cpu, pstate_mode: form.pstateMode };
    const cfg: CpuConfig = {};
    if (app.state?.config.cpu.pstate_mode) cfg.pstate_mode = form.pstateMode;
    if (advanced && caps?.governor) cfg.governor = form.governor;
    if (advanced && caps?.epp && form.epp) cfg.epp = form.epp;
    if (caps?.boost) cfg.boost = form.boost;
    if (caps?.freq_limits) {
      cfg.min_mhz = form.minMhz;
      cfg.max_mhz = form.maxMhz;
    }
    if (caps?.core_hotplug) cfg.offline_cpus = form.offline;
    return cfg;
  }

  const valid = $derived(form.minMhz <= form.maxMhz && form.offline.length < threads.length);

  // Values documented for amd-pstate; patched kernels may list extra ones.
  const STANDARD_EPP = ["performance", "balance_performance", "default", "balance_power", "power"];
</script>

<div class="page">
  <div class="grid two">
    <Card title={t("cpu.info")} subtitle={info?.model}>
      <div class="info">
        <Stat label={t("cpu.driver")} value={info?.driver ?? "—"} />
        <Stat label={t("cpu.cores_threads")} value="{info?.physical_cores ?? '—'} / {info?.threads ?? '—'}" />
        <Stat label={t("cpu.min_freq")} value="{info?.hw_min_mhz ?? '—'} MHz" />
        <Stat label={t("cpu.max_freq")} value="{info?.hw_max_mhz ?? '—'} MHz" />
      </div>
      {#if caps?.pstate_mode}
        <div class="setting">
          <div class="label"><span>{t("cpu.pstate_mode")}</span><span class="hint">{t("cpu.pstate_hint")}</span></div>
          <Segmented
            label={t("cpu.pstate_mode")}
            options={["active", "passive", "guided"].map((m) => ({ value: m, label: m }))}
            value={form.pstateMode}
            onselect={(m) => (form.pstateMode = m)}
            disabled={app.busy}
          />
        </div>
      {/if}
    </Card>

    <Card title={t("cpu.power_mgmt")}>
      {#if caps?.boost}
        <div class="setting">
          <div class="label"><span>{t("cpu.boost")}</span><span class="hint">{t("cpu.boost_hint")}</span></div>
          <Toggle bind:checked={form.boost} label={t("cpu.boost")} disabled={pstateChanged} />
        </div>
      {:else}
        <p class="muted">{t("common.not_supported")}</p>
      {/if}
      <div class="setting">
        <div class="label"><span>{t("cpu.advanced")}</span></div>
        <Toggle bind:checked={advanced} label={t("cpu.advanced")} disabled={pstateChanged} />
      </div>
      {#if advanced}
        {#if ppdActive}<Banner kind="warn">{t("cpu.advanced_ppd")}</Banner>{/if}
        {#if caps?.governor}
          <div class="setting">
            <span>{t("cpu.governor")}</span>
            <select bind:value={form.governor} disabled={pstateChanged}>
              {#each info?.available_governors ?? [] as g}<option value={g}>{g}</option>{/each}
            </select>
          </div>
        {/if}
        {#if caps?.epp}
          <div class="setting">
            <span>{t("cpu.epp")}</span>
            <select bind:value={form.epp} disabled={pstateChanged}>
              {#each (info?.available_epp ?? []).filter((e) => STANDARD_EPP.includes(e)) as e}<option value={e}>{e}</option>{/each}
            </select>
          </div>
        {/if}
      {/if}
    </Card>
  </div>

  {#if caps?.freq_limits && info?.hw_min_mhz != null && info.hw_max_mhz != null}
    <Card title={t("cpu.freq_limits")}>
      <div>
        <Slider label={t("cpu.min_freq")} bind:value={form.minMhz} min={info.hw_min_mhz} max={info.hw_max_mhz} step={50} unit="MHz" disabled={pstateChanged} />
        <Slider label={t("cpu.max_freq")} bind:value={form.maxMhz} min={info.hw_min_mhz} max={info.hw_max_mhz} step={50} unit="MHz" disabled={pstateChanged} reference={info.hw_max_mhz} />
      </div>
    </Card>
  {/if}

  {#if caps?.core_hotplug}
    <Card title={t("cpu.cores")} subtitle={t("cpu.cores_hint")}>
      <div class="cores">
        {#each threads as c (c)}
          {@const on = !form.offline.includes(c)}
          <button
            class="core"
            class:on
            disabled={c === 0 || pstateChanged}
            aria-pressed={on}
            onclick={() => toggleCore(c)}
          >
            <span class="num">CPU {c}</span>
            <span class="state">{on ? t("common.on") : t("common.off")}</span>
          </button>
        {/each}
      </div>
    </Card>
  {/if}
</div>

<ActionBar {dirty} canApply={valid} onapply={() => app.run(() => api.applyCpu(toConfig()))} ondiscard={() => (form = { ...baseline, offline: [...baseline.offline] })} onreset={() => app.run(() => api.resetCpu(), t("toast.reset"))} />

<style>
  .info {
    display: grid;
    grid-template-columns: repeat(2, minmax(140px, 1fr));
    gap: 14px;
    margin-bottom: 6px;
  }
  .cores {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(96px, 1fr));
    gap: 8px;
  }
  .core {
    display: flex;
    flex-direction: column;
    gap: 2px;
    align-items: flex-start;
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--panel-2);
    text-align: left;
  }
  .core.on {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .core:disabled {
    cursor: default;
    opacity: 0.7;
  }
  .state {
    font-size: 11.5px;
    color: var(--muted);
  }
</style>
