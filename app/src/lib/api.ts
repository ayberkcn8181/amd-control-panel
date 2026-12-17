import { invoke } from "@tauri-apps/api/core";
import type {
  CpuConfig,
  DaemonStatus,
  FalcondInfo,
  GameEntry,
  GameModeInfo,
  GameProfile,
  GpuBackend,
  GpuConfig,
  MetricsSnapshot,
  RyzenAdjConfig,
  StateSnapshot,
  SystemInfo,
} from "./types";

/** Error string the backend returns when the daemon is not reachable. */
export const DAEMON_UNAVAILABLE = "daemon_unavailable";

export const api = {
  daemonStatus: () => invoke<DaemonStatus>("daemon_status"),
  system: () => invoke<SystemInfo>("get_system"),
  metrics: () => invoke<MetricsSnapshot>("get_metrics"),
  state: () => invoke<StateSnapshot>("get_state"),
  applyCpu: (config: CpuConfig) => invoke<void>("apply_cpu", { config }),
  resetCpu: () => invoke<void>("reset_cpu"),
  applyGpu: (pciSlot: string, config: GpuConfig) => invoke<void>("apply_gpu", { pciSlot, config }),
  resetGpu: (pciSlot: string) => invoke<void>("reset_gpu", { pciSlot }),
  applyRyzenAdj: (config: RyzenAdjConfig) => invoke<void>("apply_ryzenadj", { config }),
  resetRyzenAdj: () => invoke<void>("reset_ryzenadj"),
  setPowerProfile: (profile: string) => invoke<void>("set_power_profile", { profile }),
  setApplyOnBoot: (enabled: boolean) => invoke<void>("set_apply_on_boot", { enabled }),
  setGpuBackend: (backend: GpuBackend) => invoke<void>("set_gpu_backend", { backend }),
  setGameProfile: (id: string, profile: GameProfile) => invoke<void>("set_game_profile", { id, profile }),
  deleteGameProfile: (id: string) => invoke<void>("delete_game_profile", { id }),
  setGamesEnabled: (enabled: boolean) => invoke<void>("set_games_enabled", { enabled }),
  scanGames: () => invoke<GameEntry[]>("scan_games"),
  gameCover: (path: string) => invoke<string>("game_cover", { path }),
  falcondInfo: (installDir: string | null) => invoke<FalcondInfo>("falcond_info", { installDir }),
  gamemodeStatus: () => invoke<GameModeInfo>("gamemode_status"),
};
