export type StudioRole = "owner" | "operator" | "moderator" | "developer" | "viewer";
export interface Principal {
  token_id: string;
  label: string;
  role: StudioRole;
  allowed_instances: string[];
  is_root: boolean;
  permissions: string[];
}
export interface TokenSummary {
  id: string;
  label: string;
  role: StudioRole;
  token_prefix: string;
  allowed_instances: string[];
  created_at_ms: number;
  created_by: string;
  expires_at_ms?: number | null;
  revoked: boolean;
  revoked_at_ms?: number | null;
  last_used_at_ms?: number | null;
  last_used_ip?: string | null;
  use_count: number;
  status: "active" | "revoked" | "expired";
}
export interface AuditEntry {
  seq: number;
  ts_ms: number;
  actor_id: string;
  actor_label: string;
  role: string;
  ip: string;
  method: string;
  path: string;
  instance_id?: string;
  action: string;
  status: number;
  detail?: string;
}
export interface ConfigBackup {
  name: string;
  target_path?: string | null;
  size_bytes: number;
  modified_ms: number;
}
export interface OnlinePlayer {
  ckey?: string;
  key?: string;
  mob_id?: number;
  mob_name?: string;
  mob_type?: string;
  x?: number;
  y?: number;
  z?: number;
  [k: string]: unknown;
}
export interface ReplayConfig {
  enabled: boolean;
  dir?: string;
  mode?: string;
  record_hz: number;
  keyframe_secs: number;
  max_disk_mib: number;
  max_rounds: number;
  publish_after_round_end: boolean;
  include_admin_track?: boolean;
  include_chat: boolean;
  include_statpanel: boolean;
}
export interface ReplayStorage {
  dir?: string;
  archive_count: number;
  archive_bytes: number;
  deterministic_count: number;
  deterministic_bytes: number;
  pending_count: number;
  pending_bytes: number;
  recovered_count: number;
  recovered_bytes: number;
  total_bytes: number;
  max_disk_mib: number;
  max_rounds: number;
  disk_total_bytes?: number | null;
  disk_available_bytes?: number | null;
}
export interface ReplayArchive {
  id?: string;
  path?: string;
  header?: { map_name?: string; world_name?: string; round_id?: string | number };
  byte_len?: number;
  round_id?: string | number;
  filename?: string;
  map_name?: string;
  world_name?: string;
  total_ticks?: number;
  duration_ms?: number;
  markers_count?: number;
  mobs_count?: number;
  size_bytes?: number;
  download_url?: string;
  watch_url?: string;
  admin_track?: boolean;
  recovered?: boolean;
  published?: boolean;
}
export interface LocalReplay extends ReplayArchive {
  path: string;
  status: "final" | "partial" | "recovered";
  started_unix_ms?: number;
  ended_unix_ms?: number;
  kind: "visual" | "deterministic";
  format: "DMRREC1" | "DMRPLAY1";
  version?: number;
  flags?: number;
  error?: string;
}
export interface Incident {
  id: string;
  captured_unix_ms: number;
  tick: number;
  spike_ms: number;
  budget_ms: number;
  trigger_reason: string;
  client_count: number;
}
export interface IncidentDetail {
  manifest: Incident;
  ticks: { tick: number; vm_ms: number; gc_ms: number; view_ms: number; input_ms: number }[];
  stacks_folded?: string;
  heap_summary?: {
    total_objs: number;
    live_lists: number;
    gc_pending: number;
    gc_collecting: number;
    top_types: [string, number][];
  };
}
export interface Verification {
  passed: boolean;
  exit_code: number;
  timed_out: boolean;
  elapsed_ms: number;
  stdout: string;
  stderr: string;
}
export interface RecoveryReport {
  recovered: { name: string; discarded_tail_bytes: number; incomplete: boolean }[];
  skipped: number;
  errors: { name: string; error: string }[];
}
export interface Recording {
  recording: boolean;
  recovered?: (ReplayArchive & { name: string })[];
  dropped?: number;
  ticks?: number;
  total_ticks?: number;
  bytes?: number;
  size_bytes?: number;
  bytes_written?: number;
  duration_ms?: number;
  chat_count?: number;
  stat_snapshots?: number;
  config?: ReplayConfig;
  storage?: ReplayStorage;
}
export type Standby = boolean | string | {
  mode?: string;
  state?: string;
  state_code?: number;
  status?: string;
  ready?: boolean;
  map_name?: string | null;
  reason?: string | null;
  build_ms?: number;
  bytes?: number;
  last_error?: string | null;
  swaps_total?: number;
};
export type ByondHubVisibility = "auto" | "visible" | "hidden";
export type Ss14AuthMode = "optional" | "required" | "disabled";
export interface ByondHubStatus {
  enabled: boolean;
  hub: string;
  visibility: "visible" | "hidden" | string;
  address: string;
  registered: boolean;
  password_configured: boolean;
  last_heartbeat_age_secs?: number | null;
  last_error?: string | null;
  status_text: string;
  players: number;
}
export interface RoundStatus {
  warm_standby_state?: number | string;
  warm_standby_bytes?: number;
  warmStandby?: Standby;
  prewarm_next_round?: Standby;
  next_round?: Standby;
  warm_standby?: Standby;
  next_round_standby?: Standby;
  byond_hub?: ByondHubStatus;
}
export interface RoundWindow {
  ticks: number;
  overruns: number;
  max_ms: number;
  input_wait_ms: number;
}
export interface Deployment {
  phase: string;
  plan?: number;
  candidate_commit?: string;
  candidate_sha256?: string;
  active_sha256?: string;
  previous_sha256?: string;
  last_success_ms?: number;
  last_change_ms?: number;
  blocked?: string;
  last_failure?: string;
  rollback_count: number;
}
export interface Telemetry {
  raw_status?: RoundStatus;
  byond_hub?: ByondHubStatus;
  admission_idle?: boolean;
  save_warnings?: number;
  runtime_errors?: number;
  round?: Record<"fast_init" | "first" | "second" | "steady", RoundWindow> & { first_view_ms: number };
  online: boolean;
  ready: boolean;
  phase: string;
  players: number;
  tick: number;
  tick_lag_ms: number;
  uptime_secs: number;
  boot: number;
  world_name?: string;
  sampled_at_ms: number;
}
export interface Runtime {
  state: string;
  pid?: number;
  started_at_ms?: number;
  git_commit?: string;
  previous_commit?: string;
  git_branch?: string;
  git_dirty: boolean;
  last_pull_at_ms?: number;
  pending_deploy: boolean;
  next_pull_at_ms?: number;
  pull_failures?: number;
  deployment?: Deployment;
  crash_count: number;
  telemetry?: Telemetry;
  build_stamp?: string | null;
  build_commit?: string | null;
}
export interface Merge {
  pr_number: number;
  title: string;
  enabled: boolean;
  commit_sha?: string;
  last_status: string;
  last_message: string;
}
export interface Instance {
  id: string;
  name: string;
  repo_url: string;
  branch: string;
  dme_path: string;
  worktree_dir?: string | null;
  auto_pull_interval_mins: number;
  auto_deploy_mode: "hot_reload" | "manual" | "round_end" | "immediate";
  webhook_secret: string;
  http_port: number;
  bind_addr: string;
  byond_native_port?: number | null;
  byond_topic_port?: number | null;
  byond_hub?: string | null;
  byond_hub_visibility?: ByondHubVisibility | null;
  byond_hub_password_configured?: boolean;
  byond_hub_address?: string | null;
  ss14_port?: number | null;
  ss14_client_pack?: string | null;
  ss14_auth?: Ss14AuthMode | null;
  ss14_public_address?: string | null;
  ss14_hub_urls?: string[];
  ss14_tags?: string[];
  ss14_desc?: string | null;
  lenient: boolean;
  fast_init: boolean;
  no_cache: boolean;
  hot_reload: boolean;
  hot_reload_watch: boolean;
  hot_reload_interval_ms?: number;
  replay_enabled?: boolean;
  replay_publish?: boolean;
  replay_include_chat?: boolean;
  replay_include_statpanel?: boolean;
  replay_record_hz?: number;
  replay_keyframe_secs?: number;
  replay_max_disk_mib?: number;
  replay_max_rounds?: number;
  defines: string[];
  auth_mode: "legacy" | "pubkey" | "email" | "email-verify" | "sso";
  server_name: string;
  server_desc: string;
  server_codebase: string;
  server_region: string;
  server_tags: string[];
  external_storage?: Record<string, string>;
  public_url: string;
  hub_url: string;
  hub_public_key: string;
  admin_token: string;
  auto_start?: boolean;
  auto_restart: boolean;
  external_managed?: boolean;
  systemd_unit?: string | null;
  extra_args: string[];
  extra_env: Record<string, string>;
  build_command?: string[];
  build_triggers?: string[];
  test_merges: Merge[];
  runtime: Runtime;
  resolved_worktree_dir: string;
  webhook_path: string;
}
export interface BrandingSyncStatus {
  attempted: boolean;
  applied: boolean;
  error?: string | null;
}
export interface SaveInstanceResult {
  ok?: boolean;
  instance?: Instance;
  branding_sync?: BrandingSyncStatus;
  restart_required?: boolean;
}
export interface PlatformArtifactSummary {
  id: string;
  commit?: string;
  version?: string;
  sha256: string;
  size_bytes?: number;
  installed_at_ms?: number;
  release_dir?: string | null;
  includes_studio_web?: boolean;
}
export interface PlatformUpdateEvent {
  ts_ms: number;
  kind: string;
  target: string;
  ok: boolean;
  message: string;
  id?: string | null;
  commit?: string | null;
}
export interface PlatformUpdateInfo {
  configured: boolean;
  enabled: boolean;
  platform: string;
  channel: "off" | "main" | "stable" | string;
  manifest_urls: string[];
  poll_interval_secs: number;
  webhook_enabled?: boolean;
  webhook_path?: string;
  webhook_secret?: string | null;
  webhook_secret_configured?: boolean;
  webhook_secret_managed_by_env?: boolean;
  auto_apply_web_client: boolean;
  auto_apply_engine: boolean;
  busy: boolean;
  phase: string;
  detail?: string | null;
  started_at_ms?: number | null;
  last_check_ms?: number | null;
  last_error?: string | null;
  update_available: boolean;
  targets: {
    web_client: {
      configured: boolean;
      client_dir?: string | null;
      verify_url?: string | null;
      installed?: PlatformArtifactSummary | null;
      available?: PlatformArtifactSummary | null;
      update_available: boolean;
      can_rollback: boolean;
      failed_sha256?: string | null;
    };
    engine: {
      configured: boolean;
      releases_dir?: string | null;
      game_active_link?: string | null;
      game_active_target?: string | null;
      studio_active_link?: string | null;
      studio_active_target?: string | null;
      installed?: PlatformArtifactSummary | null;
      available?: PlatformArtifactSummary | null;
      update_available: boolean;
      can_rollback: boolean;
      can_rollback_game?: boolean;
      can_rollback_studio?: boolean;
      failed_sha256?: string | null;
    };
  };
  history: PlatformUpdateEvent[];
}
export interface Info {
  version?: string;
  auth_required?: boolean;
  workspace_root?: string;
  workspace_readonly?: boolean;
  dmrun_bin?: string;
  instances_count?: number;
  running_count?: number;
  mode?: string;
  principal?: Principal;
  self_update?: {
    staged_binary_pending?: boolean;
    auto_restart_idle_secs?: number;
    auto_restart_on_round_swap?: boolean;
    idle_secs?: number;
    busy_reasons?: string[];
    restart_requested?: boolean;
    restart_reason?: string | null;
    mode?: string;
    preserve_children_enabled?: boolean;
    preserve_children_ready?: boolean;
  };
  platform_update?: PlatformUpdateInfo;
}
export interface FileEntry {
  path: string;
  name: string;
  size: number;
}
export interface ConfigEntry {
  line: number;
  key: string;
  value: string;
  comment: string;
  kind: string;
}
export interface ConfigFile {
  path: string;
  format: string;
  raw: string;
  entries: ConfigEntry[];
  size_bytes: number;
  modified_ms: number;
}
export interface Sync {
  ok?: boolean;
  error?: string;
  commit: string;
  previous_commit?: string;
  branch: string;
  changed_files: string[];
  has_conflicts: boolean;
  message: string;
}
export interface State {
  name: string;
  dirs: number;
  frames: number;
  delays: number[];
  rewind: boolean;
  loop_count: number;
  movement: boolean;
  hotspot: [number, number] | null;
  first_slot: number;
}
export interface Sheet {
  path: string;
  width: number;
  height: number;
  sheet_width: number;
  sheet_height: number;
  cols: number;
  rows: number;
  states: State[];
}
export interface Gags {
  path: string;
  name: string;
  states: string[];
  color_slots: number;
  color_ids: number[];
  inferred_icon_path?: string;
  raw_config: unknown;
}
export interface Render {
  width: number;
  height: number;
  png_base64: string;
  missing_icon?: string;
  layers: {
    layer_type: string;
    icon_state?: string;
    blend_mode: string;
    applied_color?: string;
    found: boolean;
  }[];
}
export interface MapSummary {
  width: number;
  height: number;
  z_level: number;
  z_levels: number[];
  total_keys: number;
  areas: number;
  unique_areas: number;
  turfs: number;
  objs: number;
  mobs: number;
  minimap_width: number;
  minimap_height: number;
  scale: number;
  minimap_png_base64: string;
  suggested_center?: [number, number];
  legend: { id: string; label: string; color: string; count: number }[];
}
export interface Tile {
  x: number;
  y: number;
  z: number;
  key: string;
  prefabs: { path: string; kind: string; vars: { key: string; value: string }[] }[];
}
export interface Hit {
  x: number;
  y: number;
  z: number;
  path: string;
  kind: string;
  key: string;
}
export interface Hot {
  enabled: boolean;
  watch: boolean;
  watch_client?: boolean;
  interval_ms?: number | null;
  configured_interval_ms?: number;
  watched_files: number | string[];
  reload_count: number;
  failed_reload_count: number;
  last_reload_ms: number | null;
  last_changed_files: string[];
  recompiled_procs: string[];
  total_procs_reloaded: number;
  total_assets_reloaded: number;
  rsc_rev: number;
  skin_rev: number;
  client_rev: number;
  errors: unknown[];
}
export interface ProfileRow {
  name: string;
  calls: number;
  self_ms?: number;
  total_ms: number;
  share_pct: number;
}
export interface Profile {
  active?: boolean;
  ticks?: { count: number; mean_ms: number } | number;
  phases_ms?: Record<string, { total_ms: number; pct: number } | number>;
  top_procs?: ProfileRow[];
  top_natives?: ProfileRow[];
}
export interface Repro {
  ok: boolean;
  matched: boolean;
  dmrun_stdout: string;
  byond_stdout: string;
  dmrun_ms: number;
  byond_ms: number;
  byond_available?: boolean;
  error?: string;
  diff?: string;
}
