// Mirrors the serde models in crates/amdcp-core (model.rs, cpu.rs, gpu.rs, ryzenadj.rs).

export type Opt<T> = T | null;

export interface CpuInfo {
  model: string;
  vendor: string;
  physical_cores: number;
  threads: number;
  driver: Opt<string>;
  pstate_mode: Opt<string>;
  available_governors: string[];
  available_epp: string[];
  hw_min_mhz: Opt<number>;
  hw_max_mhz: Opt<number>;
}

export interface CpuCapabilities {
  governor: boolean;
  epp: boolean;
  boost: boolean;
  freq_limits: boolean;
  pstate_mode: boolean;
  core_hotplug: boolean;
  package_power: boolean;
}

export interface CpuSettings {
  governor: Opt<string>;
  epp: Opt<string>;
  boost: Opt<boolean>;
  min_mhz: Opt<number>;
  max_mhz: Opt<number>;
  online: number[];
}

export interface CoreMetrics {
  cpu: number;
  online: boolean;
  mhz: Opt<number>;
  usage_percent: Opt<number>;
}

export interface CpuMetrics {
  cores: CoreMetrics[];
  avg_mhz: Opt<number>;
  max_mhz: Opt<number>;
  usage_percent: Opt<number>;
  tctl_celsius: Opt<number>;
  ccd_celsius: number[];
  package_watts: Opt<number>;
}

export interface GpuInfo {
  id: string;
  name: string;
  pci_slot: string;
  vendor_id: string;
  device_id: string;
  revision: Opt<string>;
  vbios: Opt<string>;
  vram_total_bytes: Opt<number>;
  integrated: boolean;
}

export interface GpuCapabilities {
  performance_level: boolean;
  power_profiles: boolean;
  overdrive: boolean;
  power_cap: boolean;
  fan_control: boolean;
}

export interface Temperature {
  label: string;
  celsius: number;
  critical: Opt<number>;
}

export interface GpuMetrics {
  busy_percent: Opt<number>;
  mem_busy_percent: Opt<number>;
  sclk_mhz: Opt<number>;
  mclk_mhz: Opt<number>;
  temperatures: Temperature[];
  power_watts: Opt<number>;
  vddgfx_mv: Opt<number>;
  fan_rpm: Opt<number>;
  fan_percent: Opt<number>;
  vram_used_bytes: Opt<number>;
  vram_total_bytes: Opt<number>;
  gtt_used_bytes: Opt<number>;
  gtt_total_bytes: Opt<number>;
}

export type PerformanceLevel =
  | "auto"
  | "low"
  | "high"
  | "manual"
  | "profile_standard"
  | "profile_min_sclk"
  | "profile_min_mclk"
  | "profile_peak";

export const PERFORMANCE_LEVELS: PerformanceLevel[] = [
  "auto",
  "low",
  "high",
  "manual",
  "profile_standard",
  "profile_min_sclk",
  "profile_min_mclk",
  "profile_peak",
];

export interface PowerProfile {
  index: number;
  name: string;
  active: boolean;
}

export interface DpmLevel {
  index: number;
  mhz: number;
  active: boolean;
}

export interface PowerCap {
  current_watts: number;
  min_watts: Opt<number>;
  max_watts: Opt<number>;
  default_watts: Opt<number>;
}

export interface OdValue {
  value: number;
  unit: string;
}

export interface OdTable {
  sections: { name: string; entries: { index: Opt<number>; values: OdValue[] }[] }[];
  ranges: { name: string; min: OdValue; max: OdValue }[];
}

export interface LimitReading {
  limit: Opt<number>;
  value: Opt<number>;
}

export interface RyzenAdjInfo {
  family: Opt<string>;
  stapm: LimitReading;
  fast: LimitReading;
  slow: LimitReading;
  tctl: LimitReading;
  apu_skin: LimitReading;
}

export interface CpuConfig {
  pstate_mode?: Opt<string>;
  governor?: Opt<string>;
  epp?: Opt<string>;
  boost?: Opt<boolean>;
  min_mhz?: Opt<number>;
  max_mhz?: Opt<number>;
  offline_cpus?: Opt<number[]>;
}

export interface GpuConfig {
  performance_level?: Opt<PerformanceLevel>;
  power_profile?: Opt<number>;
  sclk_min_mhz?: Opt<number>;
  sclk_max_mhz?: Opt<number>;
  mclk_max_mhz?: Opt<number>;
  voltage_offset_mv?: Opt<number>;
  power_cap_watts?: Opt<number>;
}

export interface RyzenAdjConfig {
  stapm_watts?: Opt<number>;
  fast_watts?: Opt<number>;
  slow_watts?: Opt<number>;
  tctl_celsius?: Opt<number>;
  apu_skin_celsius?: Opt<number>;
  reapply_secs?: Opt<number>;
}

export type GpuBackend = "auto" | "native" | "lact";

export interface Config {
  apply_on_boot: boolean;
  cpu: CpuConfig;
  gpus: Record<string, GpuConfig>;
  ryzenadj: RyzenAdjConfig;
  integrations?: { gpu_backend: GpuBackend };
  games?: GamesConfig;
}

// ---- games ----

export interface GameMatch {
  steam_app_id?: Opt<number>;
  install_dir?: Opt<string>;
  process_names: string[];
}

export interface GameCpu {
  boost?: Opt<boolean>;
  epp?: Opt<string>;
  max_mhz?: Opt<number>;
}

export interface RyzenAdjLimits {
  stapm_watts?: Opt<number>;
  fast_watts?: Opt<number>;
  slow_watts?: Opt<number>;
  tctl_celsius?: Opt<number>;
  apu_skin_celsius?: Opt<number>;
}

export interface GameProfile {
  name: string;
  enabled: boolean;
  match: GameMatch;
  power_profile?: Opt<string>;
  cpu: GameCpu;
  gpu?: Opt<GpuConfig>;
  ryzenadj?: Opt<RyzenAdjLimits>;
}

export interface GamesConfig {
  enabled: boolean;
  profiles: Record<string, GameProfile>;
}

export interface ActiveGame {
  id: string;
  name: string;
  pid: number;
  since_ms: number;
  errors: string[];
}

export interface GameEntry {
  id: string;
  name: string;
  source: "steam" | "lutris" | "heroic" | "custom" | string;
  install_dir: Opt<string>;
  steam_app_id: Opt<number>;
  cover: Opt<string>;
}

export interface FalcondInfo {
  running: boolean;
  proton_performance: boolean;
  matched: { name: string; performance_mode: boolean; file: string }[];
}

export interface GameModeInfo {
  installed: boolean;
  active_clients: Opt<number>;
  desiredgov: Opt<string>;
  gpu_level: Opt<string>;
}

export type IntegrationStatus = "delegated" | "coexisting" | "conflict";

export interface IntegrationInfo {
  id: string;
  name: string;
  version: Opt<string>;
  areas: string[];
  status: IntegrationStatus;
  reason: Opt<string>;
}

export interface PpdStatus {
  active_profile: string;
  profiles: string[];
  degraded: Opt<string>;
}

export interface SystemInfo {
  daemon_version: Opt<string>;
  cpu: CpuInfo;
  cpu_caps: CpuCapabilities;
  gpus: { info: GpuInfo; caps: GpuCapabilities }[];
  ryzenadj: { installed: boolean; working: boolean; readback?: boolean; error: Opt<string> };
  ppd: Opt<PpdStatus>;
  conflicts: string[];
  /** Missing when talking to an older daemon or reading locally. */
  integrations?: IntegrationInfo[];
  gpu_backend?: GpuBackend;
}

export interface MetricsSnapshot {
  timestamp_ms: number;
  cpu: CpuMetrics;
  gpus: { id: string; metrics: GpuMetrics }[];
  ryzenadj: Opt<RyzenAdjInfo>;
  active_game?: Opt<ActiveGame>;
}

export interface GpuState {
  id: string;
  pci_slot: string;
  performance_level: Opt<PerformanceLevel>;
  power_profiles: PowerProfile[];
  od: Opt<OdTable>;
  power_cap: Opt<PowerCap>;
  sclk_levels: DpmLevel[];
  mclk_levels: DpmLevel[];
}

export interface StateSnapshot {
  cpu: CpuSettings;
  gpus: GpuState[];
  ryzenadj: Opt<RyzenAdjInfo>;
  ryzenadj_defaults: Opt<RyzenAdjInfo>;
  ppd: Opt<PpdStatus>;
  config: Config;
}

export interface DaemonStatus {
  connected: boolean;
  version: Opt<string>;
}

export function odRange(od: Opt<OdTable>, name: string): { min: number; max: number } | null {
  const r = od?.ranges.find((r) => r.name.toUpperCase() === name);
  return r ? { min: r.min.value, max: r.max.value } : null;
}

export function odValue(od: Opt<OdTable>, section: string, index: number | null): number | null {
  const s = od?.sections.find((s) => s.name.toUpperCase() === section);
  const e = s?.entries.find((e) => e.index === index) ?? (index === null ? s?.entries[0] : undefined);
  return e?.values[0]?.value ?? null;
}
