<script lang="ts">
  import Card from "../components/Card.svelte";
  import Gauge from "../components/Gauge.svelte";
  import Segmented from "../components/Segmented.svelte";
  import Stat from "../components/Stat.svelte";
  import { bytes, celsius, mhz, pct, watts } from "../format";
  import { t, tDynamic } from "../i18n/index.svelte";
  import { api } from "../api";
  import { app } from "../store.svelte";

  const cpu = $derived(app.metrics?.cpu);
  const ppd = $derived(app.state?.ppd ?? app.system?.ppd ?? null);
  const radj = $derived(app.metrics?.ryzenadj ?? app.state?.ryzenadj ?? null);

  function gpuMetrics(id: string) {
    return app.metrics?.gpus.find((g) => g.id === id)?.metrics;
  }

  function setProfile(p: string) {
    app.run(() => api.setPowerProfile(p));
  }

  const tempMax = 100;
</script>

<div class="page">
  <div class="grid two">
    <Card title={t("home.cpu")} subtitle={app.system?.cpu.model}>
      <div class="body">
        <Gauge value={cpu?.usage_percent ?? null} label={t("home.usage")} display={pct(cpu?.usage_percent)} color="var(--series-cpu)" />
        <Gauge value={cpu?.tctl_celsius ?? null} max={tempMax} label={t("home.temperature")} display={celsius(cpu?.tctl_celsius)} color="var(--series-cpu)" />
        <div class="stats">
          <Stat label={t("home.clock")} value={mhz(cpu?.avg_mhz)} />
          <Stat label={t("home.power")} value={watts(cpu?.package_watts)} />
          {#if app.system}
            <Stat label={app.system.cpu.driver ?? ""} value={t("home.cores_threads", { cores: app.system.cpu.physical_cores, threads: app.system.cpu.threads })} />
          {/if}
        </div>
      </div>
    </Card>

    {#each app.system?.gpus ?? [] as g (g.info.id)}
      {@const m = gpuMetrics(g.info.id)}
      <Card title={t("home.gpu")} subtitle="{g.info.name} · {g.info.integrated ? t('home.integrated') : t('home.discrete')}">
        <div class="body">
          <Gauge value={m?.busy_percent ?? null} label={t("home.usage")} display={pct(m?.busy_percent)} color="var(--series-gpu)" />
          <Gauge value={m?.temperatures[0]?.celsius ?? null} max={tempMax} label={t("home.temperature")} display={celsius(m?.temperatures[0]?.celsius)} color="var(--series-gpu)" />
          <div class="stats">
            <Stat label={t("home.clock")} value={mhz(m?.sclk_mhz)} />
            <Stat label={t("home.power")} value={watts(m?.power_watts)} />
            <Stat label={t("home.vram")} value="{bytes(m?.vram_used_bytes)} / {bytes(m?.vram_total_bytes)}" />
            {#if g.info.integrated}
              <Stat label={t("home.shared_memory")} value="{bytes(m?.gtt_used_bytes)} / {bytes(m?.gtt_total_bytes)}" />
            {:else}
              <Stat label={t("home.memory_clock")} value={mhz(m?.mclk_mhz)} />
            {/if}
          </div>
        </div>
      </Card>
    {:else}
      <Card title={t("home.gpu")}><p class="muted">{t("home.no_gpu")}</p></Card>
    {/each}
  </div>

  <div class="grid two">
    <Card title={t("home.power_profile")}>
      {#if ppd}
        <Segmented
          label={t("home.power_profile")}
          options={ppd.profiles.map((p) => ({ value: p, label: tDynamic(`power.ppd.${p}`, p) }))}
          value={ppd.active_profile}
          onselect={setProfile}
          disabled={app.busy || !app.daemon.connected}
        />
        {#if ppd.degraded}<p class="hint">{t("power.degraded", { reason: ppd.degraded })}</p>{/if}
      {:else}
        <p class="muted">{t("power.ppd_missing")}</p>
      {/if}
    </Card>

    {#if radj}
      <Card title={t("home.power_limits")} subtitle={radj.family ?? undefined}>
        <div class="limits">
          <Stat label="STAPM" value="{watts(radj.stapm.value)} / {watts(radj.stapm.limit, 0)}" />
          <Stat label="PPT fast" value="{watts(radj.fast.value)} / {watts(radj.fast.limit, 0)}" />
          <Stat label="PPT slow" value="{watts(radj.slow.value)} / {watts(radj.slow.limit, 0)}" />
          <Stat label="Tctl" value="{celsius(radj.tctl.value)} / {celsius(radj.tctl.limit)}" />
        </div>
      </Card>
    {/if}
  </div>
</div>

<style>
  .body {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .stats {
    flex: 1;
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 14px 18px;
    padding-left: 8px;
    min-width: 240px;
  }
  .limits {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(130px, 1fr));
    gap: 14px;
  }
</style>
