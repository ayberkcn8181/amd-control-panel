<script lang="ts">
  // Side panel that edits one game's profile. Every control has a "don't
  // change" state, so a profile only touches what the user picked.
  import Banner from "./Banner.svelte";
  import Cover from "./Cover.svelte";
  import Slider from "./Slider.svelte";
  import Toggle from "./Toggle.svelte";
  import { api } from "../api";
  import { t, tDynamic } from "../i18n/index.svelte";
  import { app } from "../store.svelte";
  import {
    odRange,
    odValue,
    PERFORMANCE_LEVELS,
    type FalcondInfo,
    type GameEntry,
    type GameModeInfo,
    type GameProfile,
    type GpuConfig,
    type PerformanceLevel,
  } from "../types";

  let { entry, onclose }: { entry: GameEntry; onclose: () => void } = $props();

  const existing = $derived(app.state?.config.games?.profiles[entry.id]);
  const isCustom = $derived(entry.source === "custom");

  // The GPU game profiles apply to: discrete if present, else integrated (matches the daemon).
  const gpuSys = $derived(app.system?.gpus.find((g) => !g.info.integrated) ?? app.system?.gpus[0]);
  const gpuState = $derived(app.state?.gpus.find((g) => g.id === gpuSys?.info.id));
  const sclk = $derived(odRange(gpuState?.od ?? null, "SCLK"));
  const cap = $derived(gpuState?.power_cap ?? null);
  const cpuInfo = $derived(app.system?.cpu);
  const ppd = $derived(app.state?.ppd ?? app.system?.ppd ?? null);
  const radj = $derived(app.system?.ryzenadj);
  const STANDARD_EPP = ["performance", "balance_performance", "default", "balance_power", "power"];

  interface Form {
    name: string;
    enabled: boolean;
    installDir: string;
    processNames: string;
    power: string;
    boost: "" | "on" | "off";
    epp: string;
    maxOn: boolean;
    maxMhz: number;
    gpuLevel: "" | PerformanceLevel;
    gpuProfile: string;
    sclkOn: boolean;
    sclkMax: number;
    capOn: boolean;
    capW: number;
    apuOn: boolean;
    stapm: number;
    fast: number;
    slow: number;
    tctl: number;
  }

  function initial(p: GameProfile | undefined): Form {
    const saved = app.state?.config.ryzenadj;
    const r = p?.ryzenadj;
    const gpu = p?.gpu;
    return {
      name: p?.name ?? entry.name,
      enabled: p?.enabled ?? true,
      installDir: p?.match.install_dir ?? entry.install_dir ?? "",
      processNames: (p?.match.process_names ?? []).join(", "),
      power: p?.power_profile ?? "",
      boost: p?.cpu.boost == null ? "" : p.cpu.boost ? "on" : "off",
      epp: p?.cpu.epp ?? "",
      maxOn: p?.cpu.max_mhz != null,
      maxMhz: p?.cpu.max_mhz ?? cpuInfo?.hw_max_mhz ?? 0,
      gpuLevel: gpu?.performance_level ?? "",
      gpuProfile: gpu?.power_profile != null ? String(gpu.power_profile) : "",
      sclkOn: gpu?.sclk_max_mhz != null,
      sclkMax: gpu?.sclk_max_mhz ?? odValue(gpuState?.od ?? null, "SCLK", 1) ?? sclk?.max ?? 0,
      capOn: gpu?.power_cap_watts != null,
      capW: Math.round(gpu?.power_cap_watts ?? cap?.current_watts ?? 0),
      apuOn: r != null,
      stapm: r?.stapm_watts ?? saved?.stapm_watts ?? 25,
      fast: r?.fast_watts ?? saved?.fast_watts ?? 35,
      slow: r?.slow_watts ?? saved?.slow_watts ?? 30,
      tctl: r?.tctl_celsius ?? saved?.tctl_celsius ?? 95,
    };
  }

  let form = $state<Form>(initial(undefined));
  $effect(() => {
    form = initial(existing);
  });

  const manual = $derived(form.gpuLevel === "manual");
  const names = $derived(form.processNames.split(",").map((s) => s.trim()).filter(Boolean));
  const hasMatch = $derived(entry.steam_app_id != null || form.installDir.trim() !== "" || names.length > 0);

  // Other tools that act during games.
  let falcond = $state<FalcondInfo | null>(null);
  let gamemode = $state<GameModeInfo | null>(null);
  $effect(() => {
    const dir = form.installDir.trim() || null;
    // Debounced: the lookup walks the game folder.
    const timer = setTimeout(() => {
      api.falcondInfo(dir).then((f) => (falcond = f)).catch(() => (falcond = null));
    }, 400);
    return () => clearTimeout(timer);
  });
  $effect(() => {
    api.gamemodeStatus().then((g) => (gamemode = g)).catch(() => (gamemode = null));
  });

  function toProfile(): GameProfile {
    let gpu: GpuConfig | null = null;
    if (form.gpuLevel || form.capOn) {
      gpu = {};
      if (form.gpuLevel) gpu.performance_level = form.gpuLevel;
      if (manual && form.gpuProfile !== "") gpu.power_profile = Number(form.gpuProfile);
      if (manual && form.sclkOn && sclk) gpu.sclk_max_mhz = form.sclkMax;
      if (form.capOn && cap) gpu.power_cap_watts = form.capW;
    }
    return {
      name: form.name.trim() || entry.name,
      enabled: form.enabled,
      match: {
        steam_app_id: entry.steam_app_id ?? null,
        install_dir: form.installDir.trim() || null,
        process_names: names,
      },
      power_profile: form.power || null,
      cpu: {
        boost: form.boost === "" ? null : form.boost === "on",
        epp: form.epp || null,
        max_mhz: form.maxOn ? form.maxMhz : null,
      },
      gpu,
      ryzenadj: form.apuOn
        ? { stapm_watts: form.stapm, fast_watts: form.fast, slow_watts: form.slow, tctl_celsius: form.tctl }
        : null,
    };
  }

  async function save() {
    if (await app.run(() => api.setGameProfile(entry.id, toProfile()), t("game.saved"))) onclose();
  }
  async function remove() {
    if (await app.run(() => api.deleteGameProfile(entry.id), t("game.deleted"))) onclose();
  }

  const falcondWarn = $derived(
    !!form.power && !!falcond?.running && (falcond.proton_performance || falcond.matched.some((m) => m.performance_mode)),
  );
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && onclose()} />

<div class="backdrop" role="presentation" onclick={onclose}></div>
<div class="panel" role="dialog" aria-modal="true" aria-label={t("game.edit")}>
  <header>
    <div class="thumb"><Cover path={entry.cover} name={entry.name} /></div>
    <div class="titles">
      <h3>{t("game.edit")}</h3>
      <h2>{form.name || entry.name}</h2>
      <span class="muted">{tDynamic(`games.source.${entry.source}`, entry.source)}</span>
    </div>
    <button class="close" onclick={onclose} aria-label={t("game.close")}>✕</button>
  </header>

  <div class="body">
    <div class="setting">
      <span>{t("game.profile_enabled")}</span>
      <Toggle bind:checked={form.enabled} label={t("game.profile_enabled")} />
    </div>

    <section>
      <h3>{t("game.detect")}</h3>
      {#if isCustom}
        <label class="field">
          <span>{t("game.name")}</span>
          <input type="text" bind:value={form.name} />
        </label>
      {/if}
      {#if entry.steam_app_id != null}
        <p class="hint">{t("game.detect_steam", { id: entry.steam_app_id })}</p>
      {/if}
      <label class="field">
        <span>{t("game.install_dir")}</span>
        <input type="text" bind:value={form.installDir} placeholder="/games/…" />
        <span class="hint">{t("game.install_dir_hint")}</span>
      </label>
      <label class="field">
        <span>{t("game.process_names")}</span>
        <input type="text" bind:value={form.processNames} placeholder="game.exe" />
        <span class="hint">{t("game.process_names_hint")}</span>
      </label>
      {#if !hasMatch}<p class="warn">{t("game.need_match")}</p>{/if}
      {#each falcond?.matched ?? [] as m (m.file)}
        <Banner kind="info">{t("game.warn_falcond_match", { name: m.name })}</Banner>
      {/each}
    </section>

    {#if ppd}
      <section>
        <h3>{t("game.section_power")}</h3>
        <select bind:value={form.power}>
          <option value="">{t("game.no_change")}</option>
          {#each ppd.profiles as p}<option value={p}>{tDynamic(`power.ppd.${p}`, p)}</option>{/each}
        </select>
        {#if falcondWarn}<Banner kind="warn">{t("game.warn_falcond_proton")}</Banner>{/if}
      </section>
    {/if}

    <section>
      <h3>{t("game.section_cpu")}</h3>
      {#if app.system?.cpu_caps.boost}
        <div class="setting">
          <span>{t("cpu.boost")}</span>
          <select bind:value={form.boost}>
            <option value="">{t("game.no_change")}</option>
            <option value="on">{t("common.on")}</option>
            <option value="off">{t("common.off")}</option>
          </select>
        </div>
      {/if}
      {#if app.system?.cpu_caps.epp}
        <div class="setting">
          <span>{t("cpu.epp")}</span>
          <select bind:value={form.epp}>
            <option value="">{t("game.no_change")}</option>
            {#each (cpuInfo?.available_epp ?? []).filter((e) => STANDARD_EPP.includes(e)) as e}<option value={e}>{e}</option>{/each}
          </select>
        </div>
        {#if form.epp && gamemode?.desiredgov === "performance"}
          <Banner kind="warn">{t("game.warn_gamemode_gov", { gov: gamemode.desiredgov })}</Banner>
        {/if}
      {/if}
      {#if app.system?.cpu_caps.freq_limits && cpuInfo?.hw_min_mhz != null && cpuInfo.hw_max_mhz != null}
        <div class="setting">
          <span>{t("cpu.max_freq")}</span>
          <Toggle bind:checked={form.maxOn} label={t("game.override")} />
        </div>
        {#if form.maxOn}
          <Slider label={t("cpu.max_freq")} bind:value={form.maxMhz} min={cpuInfo.hw_min_mhz} max={cpuInfo.hw_max_mhz} step={50} unit="MHz" />
        {/if}
      {/if}
    </section>

    {#if gpuSys && gpuSys.caps.performance_level}
      <section>
        <h3>{t("game.section_gpu")}</h3>
        <p class="hint">{t("game.gpu_target", { name: gpuSys.info.name })}</p>
        <div class="setting">
          <span>{t("gpu.perf_level")}</span>
          <select bind:value={form.gpuLevel}>
            <option value="">{t("game.no_change")}</option>
            {#each PERFORMANCE_LEVELS as l}<option value={l}>{tDynamic(`gpu.level.${l}`, l)}</option>{/each}
          </select>
        </div>
        {#if gamemode?.gpu_level}
          <Banner kind="warn">{t("game.warn_gamemode_gpu", { level: gamemode.gpu_level })}</Banner>
        {/if}
        {#if manual && gpuState?.power_profiles.length}
          <div class="setting">
            <span>{t("gpu.power_profile")}</span>
            <select bind:value={form.gpuProfile}>
              <option value="">{t("game.no_change")}</option>
              {#each gpuState.power_profiles.filter((p) => p.name !== "CUSTOM") as p (p.index)}
                <option value={String(p.index)}>{p.name.replaceAll("_", " ").toLowerCase()}</option>
              {/each}
            </select>
          </div>
        {/if}
        {#if manual && sclk}
          <div class="setting">
            <span>{t("gpu.sclk_max")}</span>
            <Toggle bind:checked={form.sclkOn} label={t("game.override")} />
          </div>
          {#if form.sclkOn}
            <Slider label={t("gpu.sclk_max")} bind:value={form.sclkMax} min={sclk.min} max={sclk.max} step={10} unit="MHz" />
          {/if}
        {/if}
        {#if gpuSys.caps.power_cap && cap}
          <div class="setting">
            <span>{t("gpu.power_cap")}</span>
            <Toggle bind:checked={form.capOn} label={t("game.override")} />
          </div>
          {#if form.capOn}
            <Slider label={t("gpu.power_cap")} bind:value={form.capW} min={Math.ceil(cap.min_watts ?? 0)} max={Math.floor(cap.max_watts ?? cap.current_watts)} unit="W" />
          {/if}
        {/if}
      </section>
    {/if}

    {#if radj?.working}
      <section>
        <h3>{t("game.section_apu")}</h3>
        <div class="setting">
          <span>{t("game.override")}</span>
          <Toggle bind:checked={form.apuOn} label={t("game.override")} />
        </div>
        {#if form.apuOn}
          <div>
            <Slider label={t("power.stapm")} bind:value={form.stapm} min={5} max={120} unit="W" />
            <Slider label={t("power.fast")} bind:value={form.fast} min={5} max={120} unit="W" />
            <Slider label={t("power.slow")} bind:value={form.slow} min={5} max={120} unit="W" />
            <Slider label={t("power.tctl")} bind:value={form.tctl} min={50} max={105} unit="°C" />
          </div>
          {#if radj.readback === false}<p class="hint">{t("game.apu_restore_note")}</p>{/if}
        {/if}
      </section>
    {/if}

    <p class="hint">{t("game.restore_note")}</p>
  </div>

  <footer>
    {#if existing}
      <button class="btn danger" disabled={app.busy || !app.daemon.connected} onclick={remove}>{t("game.delete")}</button>
    {/if}
    <span class="spacer"></span>
    <button class="btn" onclick={onclose}>{t("game.close")}</button>
    <button class="btn primary" disabled={app.busy || !app.daemon.connected || !hasMatch} onclick={save}>{t("game.save")}</button>
  </footer>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    z-index: 30;
  }
  .panel {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 0;
    width: min(580px, 100vw);
    background: var(--panel);
    border-left: 1px solid var(--border);
    z-index: 31;
    display: flex;
    flex-direction: column;
    box-shadow: -16px 0 40px rgba(0, 0, 0, 0.45);
  }
  header {
    display: flex;
    gap: 16px;
    align-items: center;
    padding: 18px 20px;
    border-bottom: 1px solid var(--border);
  }
  .thumb {
    width: 64px;
    flex: none;
    border-radius: var(--radius-sm);
    overflow: hidden;
  }
  .titles {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .titles h2 {
    font-size: 18px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .close {
    border: none;
    background: none;
    font-size: 18px;
    color: var(--muted);
    padding: 6px;
  }
  .body {
    flex: 1;
    overflow-y: auto;
    padding: 8px 20px 20px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px 0;
    border-top: 1px solid var(--border);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  input[type="text"] {
    font: inherit;
    color: var(--text);
    background: var(--panel-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 7px 10px;
  }
  .warn {
    color: var(--warn);
    font-size: 12.5px;
  }
  footer {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 14px 20px;
    border-top: 1px solid var(--border);
  }
  .btn.danger {
    color: var(--err);
  }
</style>
