<script lang="ts">
  // Sticky footer with Apply / Discard / Reset, shown on every tuning page.
  import { t } from "../i18n/index.svelte";
  import { app } from "../store.svelte";

  let { dirty, onapply, ondiscard, onreset, canApply = true }: {
    dirty: boolean;
    onapply: () => void;
    ondiscard: () => void;
    onreset?: () => void;
    canApply?: boolean;
  } = $props();

  const readonly = $derived(!app.daemon.connected);
</script>

<div class="bar">
  {#if dirty}<span class="dirty">● {t("common.unsaved")}</span>{/if}
  <span class="spacer"></span>
  {#if onreset}
    <button class="btn" disabled={app.busy || readonly} onclick={onreset}>{t("common.reset")}</button>
  {/if}
  <button class="btn" disabled={!dirty || app.busy} onclick={ondiscard}>{t("common.discard")}</button>
  <button class="btn primary" disabled={!dirty || app.busy || readonly || !canApply} onclick={onapply}>
    {app.busy ? t("common.applying") : t("common.apply")}
  </button>
</div>

<style>
  .bar {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 28px;
    background: rgba(15, 15, 17, 0.92);
    backdrop-filter: blur(8px);
    border-top: 1px solid var(--border);
    z-index: 5;
  }
  .dirty {
    color: var(--warn);
    font-size: 13px;
  }
</style>
