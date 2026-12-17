<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import Banner from "./lib/components/Banner.svelte";
  import Toasts from "./lib/components/Toasts.svelte";
  import { t, type MessageKey } from "./lib/i18n/index.svelte";
  import { app, type Page } from "./lib/store.svelte";
  import Games from "./lib/pages/Games.svelte";
  import Graphics from "./lib/pages/Graphics.svelte";
  import Home from "./lib/pages/Home.svelte";
  import Performance from "./lib/pages/Performance.svelte";
  import Power from "./lib/pages/Power.svelte";
  import Processor from "./lib/pages/Processor.svelte";
  import Settings from "./lib/pages/Settings.svelte";

  const NAV: { page: Page; label: MessageKey }[] = [
    { page: "home", label: "nav.home" },
    { page: "games", label: "nav.games" },
    { page: "performance", label: "nav.performance" },
    { page: "graphics", label: "nav.graphics" },
    { page: "processor", label: "nav.processor" },
    { page: "power", label: "nav.power" },
    { page: "settings", label: "nav.settings" },
  ];

  onMount(() => app.start());
  onDestroy(() => app.stop());

  const conflicts = $derived(app.system?.conflicts ?? []);
</script>

<div class="shell">
  <header class="topbar">
    <div class="brand">
      <svg viewBox="0 0 32 32" aria-hidden="true">
        <path d="M7 22 A10 10 0 1 1 25 22" fill="none" stroke="#3a3a42" stroke-width="3.2" stroke-linecap="round" />
        <path d="M7 22 A10 10 0 0 1 22.6 9.6" fill="none" stroke="var(--accent)" stroke-width="3.2" stroke-linecap="round" />
        <line x1="16" y1="18.5" x2="21" y2="12.5" stroke="#f4f4f6" stroke-width="2.2" stroke-linecap="round" />
      </svg>
      <span>{t("app.title")}</span>
    </div>
    <nav>
      {#each NAV as item (item.page)}
        <button class:active={app.page === item.page} aria-current={app.page === item.page ? "page" : undefined} onclick={() => (app.page = item.page)}>
          {t(item.label)}
        </button>
      {/each}
    </nav>
    {#if app.metrics?.active_game}
      <button class="playing" onclick={() => (app.page = "games")} title={app.metrics.active_game.name}>
        ▶ {app.metrics.active_game.name}
      </button>
    {/if}
    <div class="daemon" title={app.daemon.connected ? t("settings.daemon_connected", { v: app.daemon.version ?? "?" }) : t("settings.daemon_disconnected")}>
      <span class="dot" class:ok={app.daemon.connected}></span>
      <span>{app.daemon.connected ? "daemon" : t("banner.readonly.title")}</span>
    </div>
  </header>

  <main>
    {#if !app.daemon.connected || conflicts.length || app.loadError}
      <div class="banners">
        {#if !app.daemon.connected}
          <Banner kind="warn" title={t("banner.readonly.title")}>{t("banner.readonly.body")}</Banner>
        {/if}
        {#if conflicts.length}
          <Banner kind="info">{t("banner.conflicts", { list: conflicts.join(", ") })}</Banner>
        {/if}
        {#if app.loadError}
          <Banner kind="err">{app.loadError}</Banner>
        {/if}
      </div>
    {/if}

    {#if !app.system}
      <p class="loading muted">{t("common.loading")}</p>
    {:else if app.page === "home"}
      <Home />
    {:else if app.page === "games"}
      <Games />
    {:else if app.page === "performance"}
      <Performance />
    {:else if app.page === "graphics"}
      <Graphics />
    {:else if app.page === "processor"}
      <Processor />
    {:else if app.page === "power"}
      <Power />
    {:else}
      <Settings />
    {/if}
  </main>
  <Toasts />
</div>

<style>
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .topbar {
    flex: none;
    display: flex;
    align-items: center;
    gap: 28px;
    height: 56px;
    padding: 0 20px;
    background: #141417;
    border-bottom: 1px solid var(--border);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    font-weight: 600;
    font-size: 15px;
    white-space: nowrap;
  }
  .brand svg {
    width: 26px;
    height: 26px;
  }
  nav {
    display: flex;
    height: 100%;
    gap: 4px;
    overflow-x: auto;
  }
  nav button {
    border: none;
    background: none;
    color: var(--muted);
    padding: 0 16px;
    height: 100%;
    font-weight: 500;
    position: relative;
    white-space: nowrap;
  }
  nav button:hover {
    color: var(--text);
  }
  nav button.active {
    color: var(--text);
  }
  nav button.active::after {
    content: "";
    position: absolute;
    left: 12px;
    right: 12px;
    bottom: 0;
    height: 3px;
    border-radius: 3px 3px 0 0;
    background: var(--accent);
  }
  .playing {
    margin-left: auto;
    border: 1px solid var(--ok);
    color: var(--ok);
    background: none;
    border-radius: 12px;
    padding: 3px 12px;
    font-size: 12.5px;
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .playing + .daemon {
    margin-left: 12px;
  }
  .daemon {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
    color: var(--muted);
    white-space: nowrap;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--warn);
  }
  .dot.ok {
    background: var(--ok);
  }
  main {
    flex: 1;
    overflow-y: auto;
  }
  .banners {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 18px 28px 0;
    max-width: 1400px;
    margin: 0 auto;
  }
  .loading {
    padding: 40px;
    text-align: center;
  }
</style>
