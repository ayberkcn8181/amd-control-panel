<script lang="ts">
  import Banner from "../components/Banner.svelte";
  import Cover from "../components/Cover.svelte";
  import GameEditor from "../components/GameEditor.svelte";
  import Segmented from "../components/Segmented.svelte";
  import Toggle from "../components/Toggle.svelte";
  import { api } from "../api";
  import { t, tDynamic } from "../i18n/index.svelte";
  import { app } from "../store.svelte";
  import type { GameEntry, GameModeInfo } from "../types";

  $effect(() => {
    if (app.games === null) app.scanGames();
  });

  const profiles = $derived(app.state?.config.games?.profiles ?? {});
  const gamesEnabled = $derived(app.state?.config.games?.enabled ?? true);
  const active = $derived(app.metrics?.active_game ?? null);

  /** Scanned games plus profiles whose game is not in the scan (custom or uninstalled). */
  const library = $derived.by<GameEntry[]>(() => {
    const scanned = app.games ?? [];
    const extra: GameEntry[] = Object.entries(profiles)
      .filter(([id]) => !scanned.some((g) => g.id === id))
      .map(([id, p]) => ({
        id,
        name: p.name,
        source: id.split(":")[0] ?? "custom",
        install_dir: p.match.install_dir ?? null,
        steam_app_id: p.match.steam_app_id ?? null,
        cover: null,
      }));
    return [...scanned, ...extra].sort((a, b) => a.name.localeCompare(b.name));
  });

  let query = $state("");
  let filter = $state("all");
  const sources = $derived([...new Set(library.map((g) => g.source))]);
  const filters = $derived([
    { value: "all", label: t("games.filter.all") },
    { value: "profiles", label: t("games.filter.profiles") },
    ...sources.map((s) => ({ value: s, label: tDynamic(`games.source.${s}`, s) })),
  ]);
  const shown = $derived(
    library.filter((g) => {
      if (query && !g.name.toLowerCase().includes(query.toLowerCase())) return false;
      if (filter === "profiles") return g.id in profiles;
      return filter === "all" || g.source === filter;
    }),
  );

  let editing = $state<GameEntry | null>(null);

  // Development aid: VITE_OPEN_GAME=steam:413150 opens that game's editor on start.
  const openOnStart = import.meta.env.VITE_OPEN_GAME as string | undefined;
  let opened = false;
  $effect(() => {
    if (openOnStart && !opened && app.games) {
      opened = true;
      editing = library.find((g) => g.id === openOnStart) ?? null;
    }
  });

  function addCustom() {
    const id = `custom:${Date.now().toString(36)}`;
    editing = { id, name: "", source: "custom", install_dir: null, steam_app_id: null, cover: null };
  }

  let gamemode = $state<GameModeInfo | null>(null);
  $effect(() => {
    // Polled so the chip follows games starting and stopping.
    const poll = () => api.gamemodeStatus().then((g) => (gamemode = g)).catch(() => {});
    poll();
    const timer = setInterval(poll, 5000);
    return () => clearInterval(timer);
  });
</script>

<div class="page">
  <div class="row head">
    <h1>{t("games.title")}</h1>
    <span class="muted">{t("games.count", { n: library.length })}</span>
    {#if gamemode?.active_clients}
      <span class="chip ok">● {t("games.gamemode_active", { n: gamemode.active_clients })}</span>
    {/if}
    <span class="spacer"></span>
    <label class="row hint">
      {t("games.enabled")}
      <Toggle
        checked={gamesEnabled}
        label={t("games.enabled")}
        disabled={!app.daemon.connected || app.busy}
        onchange={(v) => app.run(() => api.setGamesEnabled(v))}
      />
    </label>
  </div>

  {#if active}
    <Banner kind="info" title={t("games.running_banner", { name: active.name })}>
      {active.errors.length ? t("games.running_errors", { errors: active.errors.join("; ") }) : t("games.enabled_hint")}
    </Banner>
  {/if}

  <div class="row toolbar">
    <input class="search" type="search" placeholder={t("games.search")} bind:value={query} />
    <Segmented label={t("games.filter.all")} options={filters} value={filter} onselect={(v) => (filter = v)} />
    <span class="spacer"></span>
    <button class="btn" onclick={() => app.scanGames()} disabled={app.scanning}>
      {app.scanning ? t("games.scanning") : t("games.rescan")}
    </button>
    <button class="btn primary" onclick={addCustom} disabled={!app.daemon.connected}>{t("games.add_custom")}</button>
  </div>

  {#if app.games === null}
    <p class="muted">{t("games.scanning")}</p>
  {:else if shown.length === 0}
    <p class="muted">{t("games.empty")}</p>
  {:else}
    <div class="grid-games">
      {#each shown as g (g.id)}
        {@const p = profiles[g.id]}
        {@const running = active?.id === g.id}
        <button class="card" class:running onclick={() => (editing = g)}>
          <Cover path={g.cover} name={g.name} />
          <div class="badges">
            {#if running}<span class="badge run">▶ {t("games.badge.running")}</span>{/if}
            {#if p}
              <span class="badge" class:off={!p.enabled}>{p.enabled ? t("games.badge.profile") : t("games.badge.disabled")}</span>
            {/if}
          </div>
          <div class="meta">
            <span class="name" title={g.name}>{g.name}</span>
            <span class="src">{tDynamic(`games.source.${g.source}`, g.source)}</span>
          </div>
        </button>
      {/each}
    </div>
  {/if}
</div>

{#if editing}
  <GameEditor entry={editing} onclose={() => (editing = null)} />
{/if}

<style>
  .head h1 {
    font-size: 20px;
  }
  .toolbar {
    flex-wrap: wrap;
  }
  .search {
    font: inherit;
    color: var(--text);
    background: var(--panel-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 8px 12px;
    width: 240px;
  }
  .chip {
    font-size: 12.5px;
    padding: 2px 10px;
    border-radius: 10px;
    border: 1px solid currentColor;
  }
  .chip.ok {
    color: var(--ok);
  }
  .grid-games {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(168px, 1fr));
    gap: 16px;
  }
  .card {
    position: relative;
    display: flex;
    flex-direction: column;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--panel);
    overflow: hidden;
    text-align: left;
    transition: transform 0.15s, border-color 0.15s;
  }
  .card:hover {
    transform: translateY(-2px);
    border-color: var(--faint);
  }
  .card.running {
    border-color: var(--ok);
  }
  .badges {
    position: absolute;
    top: 8px;
    left: 8px;
    right: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .badge {
    font-size: 11.5px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 10px;
    background: var(--accent);
    color: #fff;
  }
  .badge.off {
    background: var(--panel-3);
    color: var(--muted);
  }
  .badge.run {
    background: var(--ok);
    color: #0b2a17;
  }
  .meta {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 12px 12px;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .src {
    font-size: 12px;
    color: var(--muted);
  }
</style>
