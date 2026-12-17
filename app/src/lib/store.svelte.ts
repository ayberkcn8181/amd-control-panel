import { api, DAEMON_UNAVAILABLE } from "./api";
import { t } from "./i18n/index.svelte";
import type { DaemonStatus, GameEntry, MetricsSnapshot, StateSnapshot, SystemInfo } from "./types";

export type Page = "home" | "games" | "performance" | "graphics" | "processor" | "power" | "settings";

export const HISTORY_LENGTH = 120;

/** One time series per key, newest last; `null` marks a missing sample. */
export type History = Record<string, (number | null)[]>;

export interface Toast {
  id: number;
  kind: "ok" | "error";
  text: string;
}

function savedRefresh(): number {
  const v = Number(localStorage.getItem("amdcp.refresh"));
  return [500, 1000, 2000, 5000].includes(v) ? v : 1000;
}

class AppStore {
  // VITE_START_PAGE lets development builds open on a given tab.
  page = $state<Page>((import.meta.env.VITE_START_PAGE as Page | undefined) ?? "home");
  system = $state<SystemInfo | null>(null);
  state = $state<StateSnapshot | null>(null);
  metrics = $state.raw<MetricsSnapshot | null>(null);
  history = $state.raw<History>({});
  daemon = $state<DaemonStatus>({ connected: false, version: null });
  busy = $state(false);
  toasts = $state<Toast[]>([]);
  refreshMs = $state(savedRefresh());
  loadError = $state<string | null>(null);
  /** Scanned game library; `null` until the first scan. */
  games = $state.raw<GameEntry[] | null>(null);
  scanning = $state(false);

  #timer: ReturnType<typeof setTimeout> | undefined;
  #lastDaemonCheck = 0;
  #toastId = 0;

  async start() {
    await this.checkDaemon(true);
    this.#tick();
  }

  setRefresh(ms: number) {
    this.refreshMs = ms;
    localStorage.setItem("amdcp.refresh", String(ms));
  }

  async reload() {
    try {
      const [system, state] = await Promise.all([api.system(), api.state()]);
      this.system = system;
      this.state = state;
      this.loadError = null;
    } catch (e) {
      this.loadError = String(e);
    }
  }

  async reloadState() {
    try {
      this.state = await api.state();
    } catch (e) {
      this.loadError = String(e);
    }
  }

  async checkDaemon(force = false) {
    const status = await api.daemonStatus().catch(() => ({ connected: false, version: null }));
    const changed = status.connected !== this.daemon.connected;
    this.daemon = status;
    this.#lastDaemonCheck = Date.now();
    // The data source switches between daemon and local reads, so refetch everything.
    if (changed || force) {
      this.history = {};
      await this.reload();
    }
  }

  #tick = async () => {
    try {
      if (Date.now() - this.#lastDaemonCheck > 5000) await this.checkDaemon();
      const m = await api.metrics();
      this.metrics = m;
      this.#record(m);
    } catch {
      // A failed sample leaves a gap; the next tick retries.
    }
    this.#timer = setTimeout(this.#tick, this.refreshMs);
  };

  async scanGames() {
    if (this.scanning) return;
    this.scanning = true;
    try {
      this.games = await api.scanGames();
    } catch (e) {
      this.toast("error", String(e));
      this.games ??= [];
    } finally {
      this.scanning = false;
    }
  }

  stop() {
    clearTimeout(this.#timer);
  }

  #record(m: MetricsSnapshot) {
    const next: History = {};
    const push = (key: string, v: number | null | undefined) => {
      const prev = this.history[key] ?? [];
      const arr = prev.length >= HISTORY_LENGTH ? prev.slice(prev.length - HISTORY_LENGTH + 1) : prev.slice();
      arr.push(v ?? null);
      next[key] = arr;
    };
    push("cpu.usage", m.cpu.usage_percent);
    push("cpu.temp", m.cpu.tctl_celsius);
    push("cpu.clock", m.cpu.avg_mhz);
    push("cpu.power", m.cpu.package_watts);
    for (const g of m.gpus) {
      push(`gpu.${g.id}.usage`, g.metrics.busy_percent);
      push(`gpu.${g.id}.temp`, g.metrics.temperatures[0]?.celsius);
      push(`gpu.${g.id}.clock`, g.metrics.sclk_mhz);
      push(`gpu.${g.id}.power`, g.metrics.power_watts);
      const vram = g.metrics.vram_used_bytes;
      push(`gpu.${g.id}.vram`, vram == null ? null : vram / 2 ** 20);
    }
    this.history = next;
  }

  toast(kind: Toast["kind"], text: string) {
    const id = ++this.#toastId;
    this.toasts.push({ id, kind, text });
    setTimeout(() => (this.toasts = this.toasts.filter((x) => x.id !== id)), kind === "error" ? 9000 : 3500);
  }

  /** Runs a mutation with a busy flag, a result toast and a state refresh. */
  async run(action: () => Promise<void>, okText = t("toast.applied")): Promise<boolean> {
    this.busy = true;
    try {
      await action();
      this.toast("ok", okText);
      return true;
    } catch (e) {
      const msg = String(e);
      this.toast("error", msg === DAEMON_UNAVAILABLE ? t("err.daemon_unavailable") : msg);
      return false;
    } finally {
      this.busy = false;
      await this.reload();
    }
  }
}

export const app = new AppStore();
