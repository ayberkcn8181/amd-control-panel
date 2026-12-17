<script lang="ts">
  import ActionBar from "../components/ActionBar.svelte";
  import Banner from "../components/Banner.svelte";
  import Card from "../components/Card.svelte";
  import Segmented from "../components/Segmented.svelte";
  import Slider from "../components/Slider.svelte";
  import { api } from "../api";
  import { celsius, shallowEqual, watts } from "../format";
  import { t, tDynamic, type MessageKey } from "../i18n/index.svelte";
  import { app } from "../store.svelte";
  import type { LimitReading, RyzenAdjConfig, RyzenAdjInfo } from "../types";

  const ppd = $derived(app.state?.ppd ?? app.system?.ppd ?? null);
  const status = $derived(app.system?.ryzenadj);
  const live = $derived<RyzenAdjInfo | null>(app.metrics?.ryzenadj ?? app.state?.ryzenadj ?? null);
  const defaults = $derived(app.state?.ryzenadj_defaults ?? null);
  const saved = $derived(app.state?.config.ryzenadj);

  type Key = "stapm" | "fast" | "slow" | "tctl" | "apu_skin";
  type ConfigKey = "stapm_watts" | "fast_watts" | "slow_watts" | "tctl_celsius" | "apu_skin_celsius";

  const LIMITS: { key: Key; cfg: ConfigKey; label: MessageKey; hint: MessageKey; unit: "W" | "°C"; min: number; max: number; step: number }[] = [
    { key: "stapm", cfg: "stapm_watts", label: "power.stapm", hint: "power.stapm_hint", unit: "W", min: 5, max: 120, step: 1 },
    { key: "fast", cfg: "fast_watts", label: "power.fast", hint: "power.fast_hint", unit: "W", min: 5, max: 120, step: 1 },
    { key: "slow", cfg: "slow_watts", label: "power.slow", hint: "power.slow_hint", unit: "W", min: 5, max: 120, step: 1 },
    { key: "tctl", cfg: "tctl_celsius", label: "power.tctl", hint: "power.tctl_hint", unit: "°C", min: 50, max: 105, step: 1 },
    { key: "apu_skin", cfg: "apu_skin_celsius", label: "power.skin", hint: "power.skin_hint", unit: "°C", min: 30, max: 80, step: 1 },
  ];

  /** Limits the hardware reports (or that were saved before), i.e. the ones we can offer. */
  // Without readback (SMU table unsupported) the current limits are unknown,
  // so the main limits are offered with typical starting values.
  const readback = $derived(status?.readback ?? true);
  const FALLBACK: Record<ConfigKey, number> = { stapm_watts: 25, fast_watts: 35, slow_watts: 30, tctl_celsius: 95, apu_skin_celsius: 45 };
  const available = $derived(
    LIMITS.filter(
      (l) =>
        saved?.[l.cfg] != null ||
        live?.[l.key].limit != null ||
        defaults?.[l.key].limit != null ||
        (!readback && l.key !== "apu_skin"),
    ),
  );

  type Form = Record<ConfigKey, number> & { reapply: number };

  // Baseline comes from the state snapshot (reloaded after each change), not
  // from the live metrics, so the form does not move under the user's hands.
  const snapshotLimits = $derived(app.state?.ryzenadj ?? null);
  const baseline = $derived.by<Form>(() => {
    const f = { reapply: saved?.reapply_secs ?? 10 } as Form;
    for (const l of LIMITS) {
      const v = saved?.[l.cfg] ?? snapshotLimits?.[l.key].limit ?? defaults?.[l.key].limit ?? FALLBACK[l.cfg];
      f[l.cfg] = Math.round(v);
    }
    return f;
  });

  let form = $state<Form>({ stapm_watts: 0, fast_watts: 0, slow_watts: 0, tctl_celsius: 0, apu_skin_celsius: 0, reapply: 10 });
  $effect(() => {
    form = { ...baseline };
  });

  const dirty = $derived(!shallowEqual(form, baseline));
  const orderWarning = $derived(
    available.some((l) => l.key === "fast") && available.some((l) => l.key === "slow") &&
      (form.fast_watts < form.slow_watts || form.slow_watts < form.stapm_watts),
  );

  function toConfig(): RyzenAdjConfig {
    const cfg: RyzenAdjConfig = { reapply_secs: form.reapply || null };
    for (const l of available) cfg[l.cfg] = form[l.cfg];
    return cfg;
  }

  function fmt(unit: string, v: number | null) {
    return unit === "W" ? watts(v) : celsius(v);
  }

  function frac(r: LimitReading) {
    return r.value != null && r.limit ? Math.min(1, r.value / r.limit) : 0;
  }

  const REAPPLY = [0, 5, 10, 30, 60];
</script>

<div class="page">
  <Card title={t("power.profile")} subtitle={t("power.profile_hint")}>
    {#if ppd}
      <Segmented
        label={t("power.profile")}
        options={ppd.profiles.map((p) => ({ value: p, label: tDynamic(`power.ppd.${p}`, p) }))}
        value={ppd.active_profile}
        onselect={(p) => app.run(() => api.setPowerProfile(p))}
        disabled={app.busy || !app.daemon.connected}
      />
      {#if ppd.degraded}<Banner kind="warn">{t("power.degraded", { reason: ppd.degraded })}</Banner>{/if}
    {:else}
      <p class="muted">{t("power.ppd_missing")}</p>
    {/if}
  </Card>

  <Card title={t("power.ryzenadj")} subtitle={t("power.ryzenadj_hint")}>
    {#if !status?.installed}
      <Banner kind="info">{t("power.ryzenadj_missing")}</Banner>
    {:else if !status.working}
      <Banner kind="err">{t("power.ryzenadj_broken", { error: status.error ?? t("common.unknown") })}</Banner>
    {:else}
      {#if !readback}<Banner kind="info">{t("power.no_readback")}</Banner>{/if}
      <div class="cols">
        <div>
          {#each available as l (l.key)}
            <Slider
              label={t(l.label)}
              hint={t(l.hint)}
              bind:value={form[l.cfg]}
              min={l.min}
              max={l.max}
              step={l.step}
              unit={l.unit}
              reference={defaults?.[l.key].limit ?? null}
            />
          {/each}
          {#if orderWarning}<p class="warn">⚠ {t("power.order_warning")}</p>{/if}
          <div class="setting">
            <div class="label"><span>{t("power.reapply")}</span><span class="hint">{t("power.reapply_hint")}</span></div>
            <select bind:value={form.reapply}>
              {#each REAPPLY as s}<option value={s}>{s === 0 ? t("power.reapply_off") : `${s} s`}</option>{/each}
            </select>
          </div>
        </div>

        {#if live}
          <div class="live">
            <h3>{t("power.live")}{live.family ? ` · ${live.family}` : ""}</h3>
            {#each available as l (l.key)}
              {@const r = live[l.key]}
              <div class="meter">
                <div class="meter-head">
                  <span>{t(l.label)}</span>
                  <span class="num"><strong>{fmt(l.unit, r.value)}</strong> <span class="muted">{t("power.limit", { v: fmt(l.unit, r.limit) })}</span></span>
                </div>
                <div class="track"><div class="fill" style:width="{frac(r) * 100}%"></div></div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  </Card>
</div>

{#if status?.working}
  <ActionBar
    {dirty}
    onapply={() => app.run(() => api.applyRyzenAdj(toConfig()))}
    ondiscard={() => (form = { ...baseline })}
    onreset={() => app.run(() => api.resetRyzenAdj(), t("toast.reset"))}
  />
{/if}

<style>
  .cols {
    display: grid;
    grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr);
    gap: 32px;
  }
  @media (max-width: 1000px) {
    .cols {
      grid-template-columns: 1fr;
    }
  }
  .live {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding-top: 12px;
  }
  .meter {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .meter-head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    font-size: 13px;
  }
  .track {
    height: 8px;
    border-radius: 4px;
    background: var(--panel-3);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    background: var(--series-cpu);
    border-radius: 4px;
    transition: width 0.4s ease;
  }
  .warn {
    color: var(--warn);
    font-size: 12.5px;
    padding: 6px 0;
  }
</style>
