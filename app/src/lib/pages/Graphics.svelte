<script lang="ts">
  import ActionBar from "../components/ActionBar.svelte";
  import Banner from "../components/Banner.svelte";
  import Card from "../components/Card.svelte";
  import Slider from "../components/Slider.svelte";
  import Stat from "../components/Stat.svelte";
  import { api } from "../api";
  import { bytes, shallowEqual } from "../format";
  import { t, tDynamic } from "../i18n/index.svelte";
  import { app } from "../store.svelte";
  import { odRange, odValue, PERFORMANCE_LEVELS, type GpuConfig, type GpuState, type PerformanceLevel } from "../types";

  let selected = $state<string | null>(null);
  const gpus = $derived(app.system?.gpus ?? []);
  const sys = $derived(gpus.find((g) => g.info.id === selected) ?? gpus[0]);
  const gs = $derived(app.state?.gpus.find((g) => g.id === sys?.info.id));
  const caps = $derived(sys?.caps);

  const ranges = $derived({
    sclk: odRange(gs?.od ?? null, "SCLK"),
    mclk: odRange(gs?.od ?? null, "MCLK"),
    voltage: odRange(gs?.od ?? null, "VDDGFX_OFFSET"),
  });

  interface Form {
    level: PerformanceLevel;
    profile: number;
    sclkMin: number;
    sclkMax: number;
    mclkMax: number;
    voltage: number;
    powerCap: number;
  }

  function baselineOf(g: GpuState | undefined): Form {
    const od = g?.od ?? null;
    return {
      level: g?.performance_level ?? "auto",
      profile: g?.power_profiles.find((p) => p.active)?.index ?? 0,
      sclkMin: odValue(od, "SCLK", 0) ?? odRange(od, "SCLK")?.min ?? 0,
      sclkMax: odValue(od, "SCLK", 1) ?? odRange(od, "SCLK")?.max ?? 0,
      mclkMax: odValue(od, "MCLK", 1) ?? odRange(od, "MCLK")?.max ?? 0,
      voltage: odValue(od, "VDDGFX_OFFSET", null) ?? 0,
      powerCap: Math.round(g?.power_cap?.current_watts ?? 0),
    };
  }

  const baseline = $derived(baselineOf(gs));
  let form = $state<Form>(baselineOf(undefined));
  $effect(() => {
    form = { ...baseline };
  });

  const dirty = $derived(!shallowEqual(form, baseline));
  const manual = $derived(form.level === "manual");
  const levels = $derived(PERFORMANCE_LEVELS);
  const tuneable = $derived(caps?.overdrive || caps?.power_profiles);

  function toConfig(): GpuConfig {
    const cfg: GpuConfig = { performance_level: form.level };
    if (manual) {
      if (caps?.power_profiles && gs?.power_profiles.length) cfg.power_profile = form.profile;
      if (ranges.sclk) {
        cfg.sclk_min_mhz = form.sclkMin;
        cfg.sclk_max_mhz = form.sclkMax;
      }
      if (ranges.mclk) cfg.mclk_max_mhz = form.mclkMax;
      if (ranges.voltage) cfg.voltage_offset_mv = form.voltage;
    }
    if (caps?.power_cap) cfg.power_cap_watts = form.powerCap;
    return cfg;
  }

  const valid = $derived(!ranges.sclk || form.sclkMin <= form.sclkMax);

  function apply() {
    if (!sys) return;
    app.run(() => api.applyGpu(sys.info.pci_slot, toConfig()));
  }
  function reset() {
    if (!sys) return;
    app.run(() => api.resetGpu(sys.info.pci_slot), t("toast.reset"));
  }
</script>

<div class="page">
  {#if !sys}
    <p class="muted">{t("home.no_gpu")}</p>
  {:else}
    {#if gpus.length > 1}
      <div class="row">
        <span class="muted">{t("gpu.device")}</span>
        <select bind:value={selected}>
          {#each gpus as g (g.info.id)}<option value={g.info.id}>{g.info.name}</option>{/each}
        </select>
      </div>
    {/if}

    {#if app.system?.gpu_backend === "lact"}
      <Banner kind="info">{t("gpu.via_lact")}</Banner>
    {/if}

    <div class="grid two">
      <Card title={t("gpu.perf_level")} subtitle={sys.info.name}>
        {#if caps?.performance_level}
          <div class="setting">
            <div class="label"><span>{t("gpu.perf_level")}</span><span class="hint">{t("gpu.perf_level_hint")}</span></div>
            <select bind:value={form.level} disabled={app.busy}>
              {#each levels as l}<option value={l}>{tDynamic(`gpu.level.${l}`, l)}</option>{/each}
            </select>
          </div>
        {:else}
          <p class="muted">{t("common.not_supported")}</p>
        {/if}
        {#if caps?.power_profiles && gs?.power_profiles.length}
          <div class="setting">
            <div class="label"><span>{t("gpu.power_profile")}</span>{#if !manual}<span class="hint">{t("gpu.manual_required")}</span>{/if}</div>
            <select bind:value={form.profile} disabled={!manual || app.busy}>
              {#each gs.power_profiles.filter((p) => p.name !== "CUSTOM") as p (p.index)}
                <option value={p.index}>{p.name.replaceAll("_", " ").toLowerCase()}</option>
              {/each}
            </select>
          </div>
        {/if}
      </Card>

      <Card title={t("gpu.info")}>
        <div class="info">
          <Stat label={t("gpu.device_id")} value="{sys.info.vendor_id}:{sys.info.device_id}" />
          <Stat label={t("gpu.pci")} value={sys.info.pci_slot} />
          <Stat label={t("gpu.vbios")} value={sys.info.vbios ?? "—"} />
          <Stat label={t("home.vram")} value={bytes(sys.info.vram_total_bytes)} />
        </div>
        {#if gs?.sclk_levels.length}
          <h3>{t("gpu.dpm_states")}</h3>
          <div class="dpm">
            {#each gs.sclk_levels as l (l.index)}
              <span class="chip num" class:active={l.active}>{l.mhz} MHz</span>
            {/each}
          </div>
        {/if}
      </Card>
    </div>

    <Card title={t("gpu.tuning")}>
      {#if !caps?.overdrive}
        <Banner kind="info">{t("gpu.no_overdrive")}</Banner>
      {:else}
        {#if !manual}<p class="hint">{t("gpu.manual_required")}</p>{/if}
        <div>
          {#if ranges.sclk}
            <Slider label={t("gpu.sclk_min")} bind:value={form.sclkMin} min={ranges.sclk.min} max={ranges.sclk.max} step={10} unit="MHz" disabled={!manual} />
            <Slider label={t("gpu.sclk_max")} bind:value={form.sclkMax} min={ranges.sclk.min} max={ranges.sclk.max} step={10} unit="MHz" disabled={!manual} />
          {/if}
          {#if ranges.mclk}
            <Slider label={t("gpu.mclk_max")} bind:value={form.mclkMax} min={ranges.mclk.min} max={ranges.mclk.max} step={5} unit="MHz" disabled={!manual} />
          {/if}
          {#if ranges.voltage}
            <Slider label={t("gpu.voltage_offset")} bind:value={form.voltage} min={ranges.voltage.min} max={ranges.voltage.max} step={5} unit="mV" disabled={!manual} reference={0} />
          {/if}
        </div>
      {/if}
    </Card>

    <Card title={t("gpu.power_cap")}>
      {#if caps?.power_cap && gs?.power_cap}
        <Slider
          label={t("gpu.power_cap")}
          bind:value={form.powerCap}
          min={Math.ceil(gs.power_cap.min_watts ?? 0)}
          max={Math.floor(gs.power_cap.max_watts ?? gs.power_cap.current_watts)}
          unit="W"
          reference={gs.power_cap.default_watts}
        />
      {:else}
        <p class="muted">{t("gpu.no_power_cap")}</p>
      {/if}
    </Card>
  {/if}
</div>

{#if sys && (caps?.performance_level || tuneable || caps?.power_cap)}
  <ActionBar {dirty} canApply={valid} onapply={apply} ondiscard={() => (form = { ...baseline })} onreset={reset} />
{/if}

<style>
  .info {
    display: grid;
    grid-template-columns: repeat(2, minmax(140px, 1fr));
    gap: 14px;
  }
  .dpm {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .chip {
    padding: 4px 10px;
    border-radius: 12px;
    background: var(--panel-2);
    border: 1px solid var(--border);
    color: var(--muted);
    font-size: 12.5px;
  }
  .chip.active {
    border-color: var(--series-gpu);
    color: var(--text);
  }
</style>
