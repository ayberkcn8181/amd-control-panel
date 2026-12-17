<script lang="ts">
  // Settings card: which other tools manage the same hardware, and who applies GPU settings.
  import Card from "./Card.svelte";
  import Segmented from "./Segmented.svelte";
  import { api } from "../api";
  import { t, tDynamic } from "../i18n/index.svelte";
  import { app } from "../store.svelte";
  import type { GpuBackend, IntegrationStatus } from "../types";

  const integrations = $derived(app.system?.integrations ?? []);
  const requested = $derived<GpuBackend>(app.state?.config.integrations?.gpu_backend ?? "auto");
  const inUse = $derived(app.system?.gpu_backend ?? "native");
  const hasLact = $derived(integrations.some((i) => i.id === "lact"));

  const ICON: Record<IntegrationStatus, string> = { delegated: "✓", coexisting: "○", conflict: "!" };
  const BACKENDS: GpuBackend[] = ["auto", "native", "lact"];
</script>

<Card title={t("settings.integrations")} subtitle={t("settings.integrations_hint")}>
  {#if hasLact || requested !== "auto"}
    <div class="setting">
      <div class="label">
        <span>{t("settings.gpu_backend")}</span>
        <span class="hint">{t("settings.gpu_backend_hint")}</span>
        {#if requested === "auto"}
          <span class="hint">{t("settings.in_use", { name: t(`backend.${inUse}`) })}</span>
        {/if}
      </div>
      <Segmented
        label={t("settings.gpu_backend")}
        options={BACKENDS.filter((b) => b !== "lact" || hasLact || requested === "lact").map((b) => ({ value: b, label: t(`backend.${b}`) }))}
        value={requested}
        onselect={(b) => app.run(() => api.setGpuBackend(b))}
        disabled={!app.daemon.connected || app.busy}
      />
    </div>
  {/if}

  {#if integrations.length}
    <ul>
      {#each integrations as i (i.id)}
        <li>
          <div class="head">
            <strong>{i.name}</strong>
            {#if i.version}<span class="muted num">{i.version}</span>{/if}
            <span class="areas">{i.areas.map((a) => tDynamic(`area.${a}`, a)).join(" · ")}</span>
            <span class="spacer"></span>
            <span class="status {i.status}"><span aria-hidden="true">{ICON[i.status]}</span> {t(`integration.status.${i.status}`)}</span>
          </div>
          {#if i.reason}<p class="hint">{tDynamic(`integration.reason.${i.reason}`, i.reason)}</p>{/if}
        </li>
      {/each}
    </ul>
  {:else}
    <p class="muted">{t("integration.none")}</p>
  {/if}
</Card>

<style>
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  li {
    padding: 12px 0;
    border-top: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  .areas {
    color: var(--muted);
    font-size: 12.5px;
  }
  .status {
    font-size: 12.5px;
    font-weight: 600;
    padding: 2px 10px;
    border-radius: 10px;
    border: 1px solid currentColor;
    white-space: nowrap;
  }
  .status.delegated {
    color: var(--ok);
  }
  .status.coexisting {
    color: var(--muted);
  }
  .status.conflict {
    color: var(--warn);
  }
</style>
