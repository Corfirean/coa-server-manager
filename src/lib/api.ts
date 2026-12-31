import { invoke } from "@tauri-apps/api/core";
import { updateCheckQueue } from "./updateCheckQueue";

const queuedUpdateCheck = updateCheckQueue<UpdatePreview>();

export const REMOTE_CLIENT_ID = "@remote-client";
export interface SavedHost { name: string; host: string }
export interface RemoteConnection { host: string; client_path: string | null; saved_hosts?: SavedHost[] }
export interface DxvkStatus {
  vulkan_available: boolean;
  vulkan_api_version: string | null;
  dxvk_present: boolean;
  dxvk_disabled: boolean;
  enhancements_present: boolean;
  enhancements_disabled: boolean;
}

/** What an update did to an installed plugin on the new core (coa-core rebuild::ModuleRebuild). */
export type ModuleRebuild =
  | { result: "upToDate" | "reused"; id: string }
  | { result: "rebuilt" | "installed"; id: string; seconds: number }
  | { result: "disabled"; id: string; reason: string; also: string[] };

export type Classification = "healthy" | "partial" | "unknown-custom" | "incompatible";
export type ItemStatus = "found" | "missing" | "attention";

export interface ScanItem {
  key: string;
  label: string;
  status: ItemStatus;
  detail: string | null;
}

export interface ExeInfo {
  size: number;
  sha256: string;
  matches_release: boolean | null;
}

export interface ScanReport {
  path: string;
  classification: Classification;
  items: ScanItem[];
  worldserver: ExeInfo | null;
  authserver: ExeInfo | null;
  banner_revision: string | null;
  bot_config_keys: number;
  client: { path: string; executable: string } | null;
  notes: string[];
  /** the repack's main folder when the chosen folder is part of it */
  suggested_path?: string | null;
  hint?: "not-repack" | null;
  modifies_files: boolean;
}

export type ServiceState = "stopped" | "starting" | "running" | "stopping" | "crashed" | "updating" | "unknown";

export interface ServiceStatus {
  name: string;
  state: ServiceState;
  pid: number | null;
  port: number;
  port_ready: boolean;
  conflict: { port: number; pid: number; exe: string | null } | null;
  uptime_secs: number | null;
}

export interface StatusView {
  observed: { mysql: ServiceStatus; auth: ServiceStatus; world: ServiceStatus; secondary_world?: ServiceStatus | null; reborn_world?: ServiceStatus | null };
  busy: boolean;
  path_exists: boolean;
  scheduled_restart?: boolean;
}

export type RealmMode = "coa" | "wildcard" | "reborn";
export interface CustomRaceCharacters { players: number; companionBots: number; squidBots: number }
export interface AddonView { id: string; name: string; description: Record<string, string>; author: string; license: string; needs: string | null; repo: string; size: number; installed: boolean; updateAvailable: boolean; foreignFolders: string[]; bundled?: string | null }
export type Weekday = "monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday" | "sunday";
export interface RestartSchedule {
  enabled: boolean;
  time: string;
  warningMinutes: number;
  weeklyEnabled: boolean;
  weeklyDay: Weekday;
  weeklyTime: string;
  weeklyWarningMinutes: number;
}
export interface RestartScheduleView { schedule: RestartSchedule; supported: boolean }
export interface LogSettings { autoCleanup: boolean; maxSizeMb: number }
export interface CleanLogsReport { freedBytes: number; remainingBytes: number; deletedFiles: number; skippedFiles: number }
export interface ServerLoggingView { preset: "normal" | "errors" | "off" | null; logBytes: number; settings: LogSettings }
export interface CustomMysql { text: string; applied: string }
export interface RealmName { id: number; name: string; defaultName: string; custom: boolean }
export interface RealmProfiles { active: RealmMode; wildcard_created: boolean; reborn_created: boolean; reborn_supported: boolean; supported: boolean; recovery_pending: boolean; simultaneous: boolean; secondary_world_port: number | null; secondary_running: boolean; with_reborn: boolean; reborn_world_port: number | null; reborn_running: boolean }
export interface DatabaseCheck {
  realm: RealmMode;
  migrations: { id: string; db: string; status: "applied" | "pending" | "failed"; error: string | null }[];
  problems: { database: string; table: string; column: string; detail: string }[];
  full_schema: boolean;
}
export interface RepairReport { restored: string[]; applied: string[]; backup: string; database: DatabaseCheck[]; error: string | null }

export interface Human {
  code: string;
  title: string;
  message: string;
  actions: string[];
}

export type EventChoice = "calendar" | "off" | "always";
export type EventGroup = "holidays" | "darkmoon" | "battlegrounds" | "world" | "coa";
export interface GameEvent { id: number; name: string; group: EventGroup; choice: EventChoice; canForce: boolean; canRestore: boolean }
export interface EventsView { events: GameEvent[]; worldRunning: boolean; active: number[] }
/** `nextStart`: the world is stopped; `now`: the running world already follows; `restart`: it needs a restart. */
export type EventEffect = "nextstart" | "now" | "restart";

export interface DriverOutcome {
  ok: boolean;
  exit_code: number | null;
  code: string | null;
  human: Human | null;
  output: string;
}

/** A start or stop from the Manager's buttons, with the server's hooks around it. */
export interface HookedOutcome extends DriverOutcome {
  /** An "after" hook failed. The start or stop itself worked. */
  hook_warning: string | null;
}

/** One command per point; an empty string means no hook. Set only on this computer. */
export interface ServerHooks {
  beforeStart: string;
  afterStart: string;
  beforeStop: string;
  afterStop: string;
  timeoutSecs: number;
}

export interface DashboardStatus {
  installed: boolean;
  tag: string | null;
  squid_tag: string | null;
  matches: boolean;
  running: boolean;
  port: number;
  url: string;
}

export interface BackupLocation {
  path: string;
  default_path: string;
  is_default: boolean;
}

export interface ServerSummary {
  id: string;
  name: string;
  path: string;
}

export interface FieldError {
  key: string;
  message: string;
}

export interface UiError {
  human: Human;
  technical: string;
  fields?: FieldError[];
}

export type Scope = "bots" | "server";
export type Restart = "runtime" | "world" | "full";
export type JsonValue = string | number | boolean;

export interface Setting {
  key: string;
  type: "bool" | "int" | "float" | "string" | "enum";
  category: string;
  title: string;
  description: string;
  default: JsonValue;
  min?: number;
  max?: number;
  options: { value: JsonValue; label: string }[];
  unit?: string | null;
  advanced: boolean;
  restartRequired: Restart;
  dangerous: boolean;
}

export interface SettingView extends Setting {
  value: JsonValue;
  is_default: boolean;
  present: boolean;
  problem: string | null;
  drift: boolean;
}

export interface SettingsView {
  scope: Scope;
  categories: { id: string; title: string }[];
  settings: SettingView[];
  unknown_keys: number;
  drift_keys: string[];
  files: string[];
}

export interface PresetInfo {
  id: string;
  title: string;
  description: string;
}

export interface PresetChange {
  key: string;
  title: string;
  from: JsonValue;
  to: JsonValue;
  dangerous: boolean;
}

export interface PresetPreview {
  id: string;
  title: string;
  description: string;
  changes: PresetChange[];
}

export interface SaveReport {
  changed: { key: string; title: string; restart: Restart; dangerous: boolean }[];
  restart: Restart | null;
  snapshot: string | null;
}

export type BackupKind = "quick" | "full" | "config" | "database";

export interface RecoveryPoint {
    realm?: RealmMode;
  schema: number;
  id: string;
  kind: BackupKind;
  trigger: string;
  label: string | null;
  created_at: string;
  components: { name: string; path: string; bytes: number; tables: number | null; files: string[] | null }[];
  mysql_snapshot?: { bytes: number } | null;
}

export interface DbRestore {
  previous_schema: string;
  safety_backup: string;
  tables_restored: number;
}

export interface Preflight {
  ok: boolean;
  problems: { code: string; message: string }[];
  free_bytes: number;
}

export interface RealmProfile {
  id: string;
  name: string;
  data: string;
}

export type ComponentType = "DYNAMIC_DLL" | "CORE_EMBEDDED" | "CONTENT_PACK" | "CLIENT_PATCH" | "LOGICAL_FEATURE";
export type PbcApiType = "openai" | "ollama" | "anthropic";
export interface PbcConnection {
  apiType: PbcApiType;
  baseUrl: string;
  model: string;
}
export interface PbcConnectionSetup {
  active: boolean;
  connection: (PbcConnection & { hasKey: boolean }) | null;
}
export interface PbcConnectionUpdate extends PbcConnection {
  apiKey?: string;
  removeKey: boolean;
}

export interface PbcModel {
  id: string;
  name: string;
}

export interface ModuleView {
  id: string;
  name: string;
  version?: string | null;
  description: Record<string, string>;
  repo: string;
  /** the module is part of this server build (its configuration exists) */
  installed: boolean;
  has_settings: boolean;
  enabled: boolean;
  /** can be turned on and off (a part the game client needs is only configured) */
  switchable: boolean;
  /** soon (planned, not available yet), early (experimental), beta (still being tested) or release (stable) */
  status: "soon" | "early" | "beta" | "release";
  icon: string;
  /** a page of the Manager that is hidden while the module is off */
  page: string | null;
  /** not shown on the Modules page */
  hidden: boolean;
  compatibility?: "compatible" | "experimental" | "unsupported" | "requires-squid";
  component_type?: ComponentType;
  can_remove?: boolean;
  source_commit?: string | null;
  /** a newer build of the module is recommended by the server's core; the owner chooses when to update */
  available_commit?: string | null;
  part_of?: string | null;
  /** switched on in its settings, but its plugin was never installed */
  missing?: boolean;
  disabled_reason?: string | null;
  boot_status?: string | null;
  risk_acknowledged?: boolean;
}

export interface MultiDimensionalStatus {
  build_status: string;
  runtime_status: string;
  gameplay_status: string;
  db_status: string;
  security_status: string;
}

export interface CompatibilityFinding {
  rule_id: string;
  severity: "Critical" | "Warning" | "Info";
  confidence: "High" | "Medium" | "Low";
  file: string;
  line: number;
  explanation: string;
  recommended_action: string;
  evidence: string;
  is_auto_fixable: boolean;
}

export interface VerificationStatus {
  l0_static: string;
  l1_compile: string;
  l2_link: string;
  l3_contract: string;
  l4_engine_boot: string;
  l5_gameplay: string;
  l6_teardown: string;
}

export type CoaCompatibilityStatus =
  | 'Recommended'
  | 'Verified'
  | 'RequiresAdapter'
  | 'Unverified'
  | 'Incompatible'
  | 'Blocked';

export interface PublicCatalogueItem {
  id: number;
  name: string;
  full_name: string;
  owner: string;
  html_url: string;
  description: string;
  stars: number;
  forks: number;
  default_branch: string;
  pushed_at?: string | null;
  updated_at?: string | null;
  license?: string | null;
  topics: string[];
  coa_status: CoaCompatibilityStatus;
  coa_status_source: string;
  conflict_reason?: string | null;
  is_coa_recommended: boolean;
  /** Functional category code; "other" when nothing fits. */
  category?: string;
  /** Build compatibility classification from local sweep index (`buildable`, `needs_squid`, etc.). */
  build_compat?: string;
  /** Estimated build duration in seconds from sweep index. */
  est_build_seconds?: number | null;
}

export interface CatalogueCategory {
  code: string;
  ru: string;
  en: string;
}

export interface PublicCatalogueResponse {
  items: PublicCatalogueItem[];
  cached_at: string;
  is_offline: boolean;
  etag?: string | null;
  total_count: number;
  recommended_count: number;
  categories?: CatalogueCategory[];
}

export interface CompatibilityReport {
  repository_path: string;
  repository_name: string;
  commit: string;
  license_info: {
    primary_license: string;
    license_file?: string | null;
    vendored_licenses: string[];
    spdx_identifier?: string | null;
  };
  classification: string;
  verification_status: VerificationStatus;
  multi_dimensional_status?: MultiDimensionalStatus | null;
  tree_digest?: string | null;
  cache_hit?: boolean | null;
  sdk_fingerprint?: string | null;
  hooks: Array<{ class_name: string; script_type: string; file: string; line: number }>;
  script_loaders: {
    canonical_loader?: string | null;
    all_discovered_loaders: string[];
    has_duplicate_registration: boolean;
  };
  databases: Array<{ database_type: string; operation: string; file: string; line: number }>;
  /** As the backend sends it (analyzer::SqlFileAudit). */
  sql_files: Array<{
    file: string;
    target_schema: string;
    has_create_table: boolean;
    has_alter_table: boolean;
    has_insert_replace: boolean;
    has_delete_update: boolean;
    line_count: number;
  }>;
  core_patches: string[];
  has_cmakelists: boolean;
  has_entrypoint_adapter: boolean;
  findings: CompatibilityFinding[];
  reasons: string[];
  recommended_actions: string[];
}

export interface ToolchainStatus {
  msvc_available: boolean;
  vcvars64_path?: string | null;
  cmake_available: boolean;
  cmake_path?: string | null;
  ninja_available: boolean;
  ninja_path?: string | null;
  sdk_available: boolean;
  sdk_dir?: string | null;
  sdk_abi_fingerprint?: string | null;
  /** MSVC toolset picked for builds, its cl.exe version, and the version this core's SDK requires. */
  msvc_toolset?: string | null;
  msvc_cl_version?: string | null;
  required_cl_version?: string | null;
  ready: boolean;
  diagnostic_message: string;
  /** "msvc" on Windows, "docker-clang" on Linux (modules compiled in the pinned builder image). */
  backend?: string;
  builder_image?: string | null;
  builder_image_present?: boolean;
  docker_ok?: boolean;
  /** Compiler the SDK requires, e.g. "Clang-21.1.8" or a cl.exe version. */
  compiler?: string | null;
}

export interface BuildErrorDiagnostic {
  file: string;
  line: number;
  error_code: string;
  symbol?: string | null;
  message: string;
  actionable_resolution?: string | null;
}

export interface BuildResult {
  success: boolean;
  module_id: string;
  module_name: string;
  display_name?: string;
  source_commit?: string | null;
  version: string;
  package_path?: string | null;
  dll_path?: string | null;
  dll_sha256?: string | null;
  abi_fingerprint?: string | null;
  duration_seconds: number;
  errors: BuildErrorDiagnostic[];
  log_output: string[];
  verification_status?: VerificationStatus | null;
}

export interface InstalledPreviewPlugin {
  id: string;
  name: string;
  version: string;
  enabled: boolean;
  sha256: string;
  store_path: string;
  conf_files: string[];
  source_commit?: string;
  disabled_reason?: string | null;
  sql_only?: boolean;
}

export interface ModuleOperationProgress {
  module_id: string;
  operation: "install" | "update";
  stage: string;
  progress_pct: number;
  message: string;
  detail?: string | null;
  current_step?: number | null;
  total_steps?: number | null;
}

export interface PreviewInstallResult {
  success: boolean;
  module_id: string;
  display_name?: string;
  enabled: boolean;
  sql_applied: boolean;
  sql_files_applied?: number;
  sql_files_skipped?: number;
  backup_id?: string | null;
  message: string;
  sql_plan?: any;
}

export type BuildCpuProfile = "background" | "balanced" | "max";

export interface BuildProgressEvent {
  step: string;
  progress_pct: number;
  message: string;
  log_line?: string | null;
  compiled_files?: number | null;
  total_files?: number | null;
  current_file?: string | null;
}

export interface PluginSqlEntry {
  rel_path: string;
  target_schema: string;
  sha256: string;
  has_ddl: boolean;
  line_count: number;
}

export interface PluginSqlPlan {
  module_id: string;
  version: string;
  files: PluginSqlEntry[];
  target_schemas: string[];
  has_ddl: boolean;
  ambiguous_files: string[];
}

export interface PluginUpdateStatus {
  module_id: string;
  installed_version: string;
  source_commit?: string | null;
  source_repo?: string | null;
  upstream_pushed_at?: string | null;
  update_available: boolean;
  reason: string;
}

export interface ModuleSetting {
  key: string;
  value: string;
  default: string | null;
  doc: string;
  field?: { key: string; type: string; title: string; description: string; group: string; group_title?: string | null; min?: number | null; max?: number | null; choices?: { value: string | number | boolean; label: string }[] | null } | null;
}

export interface AllSetting {
  key: string;
  value: string;
  default: string;
  doc: string;
  /** the configuration sets it to something other than the documented default */
  changed: boolean;
}

export interface ReportContext {
  manager_version: string;
  windows: string;
  install_kind: "new" | "imported";
  server_version: string | null;
  /** where the form starts: the bot system that is switched on, else the Manager */
  suggested_target: ReportTargetId;
  /** the release of the bot system that is on */
  bots_version: string | null;
}

export type ReportTargetId = "manager" | "companions" | "squid" | "custom-races" | "content-scaling";

/** A place a problem report can go: its GitHub repository as `owner/name`. */
export interface ReportTarget {
  id: ReportTargetId;
  repo: string;
  ours: boolean;
}

/** The kind of server this computer installs: a repack (Windows) or Docker containers (Linux). */
export type Flavor = "repack" | "docker";

export interface InstallEnvironment {
  flavor: Flavor;
  default_dir: string;
  /** Why Docker cannot be used, in its own words; null when it works. */
  docker_problem: string | null;
}

export interface InstallRequirements {
  download_bytes: number;
  unpacked_bytes: number;
  version: string;
}

export interface AccountInfo {
  id: number;
  name: string;
  /** 0 player, 1 moderator, 2 game master, 3 administrator */
  access: number;
  online: boolean;
  last_login: string | null;
  characters: number;
}

export interface BuildCacheEntry {
  module: string;
  bytes: number;
  unpacked_bytes: number;
  last_used: number;
  current_core: boolean;
  packed: boolean;
}

export interface BuildCacheSummary {
  modules: BuildCacheEntry[];
  total_bytes: number;
  sources_bytes: number;
  limit_bytes: number;
}

export interface CopyReport {
  schemas: string[];
  accounts: number;
  characters: number;
  config_files: string[];
  read_from: string;
  world_settings: string[];
  world_settings_skipped: string[];
}

export interface InstallStep {
  step: string;
  percent: number;
  detail: string | null;
}

export interface UpdatePlanItem {
  path: string;
  action: "create" | "replace" | "merge-config" | "skip" | "conflict";
  reason: string | null;
  /** For a conflict: the choice to offer first. Absent means keep the owner's file. */
  suggested?: "keep" | "replace";
}

export interface UpdatePreview {
  from_version: string | null;
  to_version: string;
  latest_version?: string;
  items: UpdatePlanItem[];
  conflicts: string[];
  migrations: number;
  pending_migrations?: number;
  download_bytes: number;
  /** False when pending database changes were not counted (stopped server during a background check, or an error). */
  database_checked?: boolean;
  /** Set when the database could not be inspected; the file comparison is still valid. */
  database_check_error?: string;
  /** False for lightweight background checks that only compare manifest versions without scanning files. */
  files_checked?: boolean;
}

export interface UpdateTxn {
  id: string;
  state: "prepared" | "applying" | "applied" | "needs-decision" | "committed" | "rolled-back" | "failed";
  from_version: string | null;
  to_version: string;
  recovery_point: string | null;
  databases_started: boolean;
  message: string | null;
}

export interface Population {
  online_total: number;
  bots_online: number;
  players_online: number;
  bots_total: number;
}

export interface Performance {
  mean_ms: number;
  median_ms: number;
  p95_ms: number;
  p99_ms: number;
  max_ms: number;
  ticks_per_sec: number;
}

export interface CompanionSizes {
  hardware: { cores: number; ram_gb: number; free_ram_gb: number };
  sizes: { id: string; title: string; bots: number; warning: string | null }[];
}

export interface WildcardArchetypeDto {
  id: string;
  name: string;
  roles: number;
  primary_stat: number;
  author: string;
  difficulty: number;
  category: number;
}

export interface ClientInfo {
  path: string;
  executable: string;
  realmlists: { path: string; host: string | null }[];
  addon: { installed: boolean; version: string | null; up_to_date: boolean | null };
  other_addons: number;
  other_addon_names?: string[];
  disk_free_bytes?: number | null;
}

export interface ClientStatus {
  /** A usable client folder is linked. */
  linked: boolean;
}

export type ClientPatchState = "not-installed" | "enabled" | "disabled" | "partially-installed";

export interface RaceAvailability {
  realm: RealmMode;
  races: { id: number; name: string; faction: "alliance" | "horde" | null }[];
  disabledRaceIds: number[];
  catalogSha256: string;
  serverConfigSupported: boolean;
  catalogNeedsReview: boolean;
  unrecognizedRaceIds: number[];
}

export interface CustomRacesClientStatus {
  version: string | null;
  latestVersion: string;
  state: ClientPatchState;
  installedMpqs: number;
  totalMpqs: number;
  hasRootFiles: boolean;
  clientPath: string | null;
}

export interface CustomRacesProgress {
  id: string;
  step: string;
  percent: number;
}

export type FriendsMode = "local" | "lan" | "direct" | "private";

export interface LanAddress {
  interface: string;
  address: string;
  is_default: boolean;
}

export interface FriendsStatus {
  settings: { mode: FriendsMode; host: string | null; lan_address_override: string | null };
  lan_ip: string | null;
  lan_addresses: LanAddress[];
  exposure: { port: number; what: string; reachable_from_network: boolean; listening: boolean }[];
  servers_open: boolean;
  /** null where there is no Windows firewall to ask about (Linux). */
  firewall: { auth: boolean; world: boolean } | null;
  tailscale: { installed: boolean; ip: string | null; connected: boolean };
  server_running: boolean;
  auth_port: number;
  world_port: number;
  secondary_world_port?: number | null;
  reborn_world_port?: number | null;
}

export interface InternetCheck {
  public_ip: string | null;
  router_ip: string | null;
  reachability: "direct_possible" | "cgnat" | "unknown";
  router_found: boolean;
}

export interface DiagCheck {
  id: string;
  title: string;
  level: "ok" | "warn" | "fail";
  detail: string;
}

export type ConsoleSource = "world" | "auth" | "database" | "manager";
export interface ConsoleLine {
  text: string;
  level: "info" | "warn" | "error";
}

export interface CrashItem {
  id: string;
  timestamp_ms: number;
  date_str: string;
  title: string;
  explanation: string;
  category: "assertion" | "access_violation" | "stack_overflow" | "out_of_memory" | "database" | "network" | "exception" | "generic";
  exception_code?: string | null;
  location?: string | null;
  function?: string | null;
  condition?: string | null;
  preview: string;
  full_log: string;
}


/** What a modular copy of a server would take, read without changing anything (`modular_copy::preview`). */
export interface CopyPreview {
  path: string;
  classic: boolean;
  modular: boolean;
  version: string | null;
  database: "running" | "stopped" | "missing";
  accounts: number | null;
  characters: number | null;
  schemas: string[];
  database_bytes: number;
  config_files: string[];
  extra_worlds: string[];
}

export type SolverVerdict =
  | { status: "CompatibleAsIs" }
  | { status: "RequiresModuleRebuild"; details: { modules: string[] } }
  | { status: "RequiresModuleUpdate"; details: { updates: [string, string][] } }
  | { status: "RequiresAdditionalDependency"; details: { missing_dependencies: string[] } }
  | { status: "RequiresDisablingConflictingModule"; details: { conflicting_modules: string[] } }
  | { status: "Unsupported"; details: { reason: string } }
  | { status: "Unknown"; details: { reason: string } };

export const api = {
  remoteConnection: () => invoke<RemoteConnection>("remote_connection"),
  remoteConnect: (host: string) => invoke<RemoteConnection>("remote_connect", { host }),
    realmProfiles: (id: string) => invoke<RealmProfiles>("realm_profiles", { id }),
    realmSelect: (id: string, mode: RealmMode, restart: boolean) => invoke<RealmProfiles>("realm_select", { id, mode, restart }),
    realmSimultaneous: (id: string, enabled: boolean) => invoke<RealmProfiles>("realm_simultaneous", { id, enabled }),
    customRaceCharacters: (id: string) => invoke<CustomRaceCharacters | null>("custom_race_characters", { id }),
    purgeCustomRaceBots: (id: string) => invoke<number>("purge_custom_race_bots", { id }),
    addonsList: (id: string) => invoke<AddonView[]>("addons_list", { id }),
    addonsInstall: (id: string, addon: string) => invoke<AddonView[]>("addons_install", { id, addon }),
    addonsRemove: (id: string, addon: string) => invoke<AddonView[]>("addons_remove", { id, addon }),
    clearGameCacheOnPlay: () => invoke<boolean>("clear_game_cache_on_play"),
    setClearGameCacheOnPlay: (enabled: boolean) => invoke<void>("set_clear_game_cache_on_play", { enabled }),
    restartSchedule: (id: string) => invoke<RestartScheduleView>("restart_schedule", { id }),
    restartScheduleSave: (id: string, schedule: RestartSchedule) => invoke<RestartScheduleView>("restart_schedule_save", { id, schedule }),
    mysqlCustom: (id: string) => invoke<CustomMysql>("mysql_custom", { id }),
    mysqlCustomSave: (id: string, text: string) => invoke<CustomMysql>("mysql_custom_save", { id, text }),
    realmNames: (id: string) => invoke<RealmName[]>("realm_names", { id }),
    realmRename: (id: string, realmId: number, name: string | null) => invoke<RealmName[]>("realm_rename", { id, realmId, name }),
    realmWithReborn: (id: string, enabled: boolean) => invoke<RealmProfiles>("realm_with_reborn", { id, enabled }),
    checkDatabase: (id: string) => invoke<DatabaseCheck[]>("check_database", { id }),
    repairServer: (id: string) => invoke<RepairReport>("repair_server", { id }),
  defaultInstallDir: () => invoke<string>("default_install_dir"),
  scan: (path: string) => invoke<ScanReport>("scan_server", { path }),
  add: (path: string) => invoke<ServerSummary>("add_server", { path }),
  list: () => invoke<ServerSummary[]>("list_servers"),
  forget: (id: string) => invoke<void>("forget_server", { id }),
  status: (id: string) => invoke<StatusView>("server_status", { id }),
  start: (id: string) => invoke<HookedOutcome>("start_server", { id }),
  forceStop: (id: string) => invoke<DriverOutcome>("force_stop_server", { id }),
  stop: (id: string) => invoke<HookedOutcome>("stop_server", { id }),
  /** Stop the world servers and authserver; the database keeps running. */
  stopWorld: (id: string) => invoke<HookedOutcome>("stop_world_server", { id }),
  hooks: (id: string) => invoke<ServerHooks>("server_hooks", { id }),
  hooksSave: (id: string, hooks: ServerHooks) => invoke<ServerHooks>("server_hooks_save", { id, hooks }),
  settings: (id: string, scope: Scope) => invoke<SettingsView>("get_settings", { id, scope }),
  serverLoggingState: (id: string) => invoke<ServerLoggingView>("server_logging_state", { id }),
  serverLoggingPreset: (id: string, preset: "normal" | "errors" | "off") => invoke<void>("server_logging_preset", { id, preset }),
  serverLoggingSettingsSave: (id: string, settings: LogSettings) => invoke<ServerLoggingView>("server_logging_settings_save", { id, settings }),
  serverLogsClean: (id: string) => invoke<CleanLogsReport>("server_logs_clean", { id }),
  save: (id: string, scope: Scope, changes: Record<string, JsonValue>) => invoke<SaveReport>("save_settings", { id, scope, changes }),
  presets: (scope: Scope) => invoke<PresetInfo[]>("list_presets", { scope }),
  backups: (id: string) => invoke<RecoveryPoint[]>("list_backups", { id }),
  dashboardStatus: (id: string) => invoke<DashboardStatus>("dashboard_status", { id }),
  dashboardInstall: (id: string) => invoke<DashboardStatus>("dashboard_install", { id }),
  dashboardOpen: (id: string) => invoke<void>("dashboard_open", { id }),
  dashboardStart: (id: string) => invoke<DashboardStatus>("dashboard_start", { id }),
  dashboardStop: (id: string) => invoke<DashboardStatus>("dashboard_stop", { id }),
  backupLocation: (id: string) => invoke<BackupLocation>("backup_location", { id }),
  /** `null` goes back to the default folder next to the server. */
  setBackupLocation: (id: string, path: string | null) => invoke<BackupLocation>("set_backup_location", { id, path }),
  createBackup: (id: string, kind: BackupKind, label?: string) => invoke<RecoveryPoint>("create_backup", { id, kind, label: label ?? null }),
  verifyBackup: (id: string, backupId: string) => invoke<{ ok: boolean; problems: string[] }>("verify_backup", { id, backupId }),
  deleteBackup: (id: string, backupId: string) => invoke<void>("delete_backup", { id, backupId }),
  restoreConfigs: (id: string, backupId: string) => invoke<RecoveryPoint>("restore_backup_configs", { id, backupId }),
  restoreDatabase: (id: string, backupId: string, database: string) => invoke<DbRestore>("restore_backup_database", { id, backupId, database }),
  installEnvironment: () => invoke<InstallEnvironment>("install_environment"),
  /** The game data folder of a Docker server; null for a repack. */
  gameDataFolder: (id: string) => invoke<string | null>("game_data_folder", { id }),
  setGameDataFolder: (id: string, path: string) => invoke<string>("set_game_data_folder", { id, path }),
  installPreflight: (dest: string, needed?: number, gameData?: string) => invoke<Preflight>("install_preflight", { dest, needed: needed ?? null, gameData: gameData ?? null }),
  installRequirements: (pkg?: string) => invoke<InstallRequirements>("install_requirements", { package: pkg ?? null }),
  realmlistProfiles: (id: string) => invoke<{ profiles: RealmProfile[]; active: string | null }>("realmlist_profiles", { id }),
  realmlistSave: (id: string, profileId: string | null, name: string, data: string) => invoke<RealmProfile>("realmlist_save", { id, profileId, name, data }),
  realmlistDelete: (id: string, profileId: string) => invoke<void>("realmlist_delete", { id, profileId }),
  realmlistActivate: (id: string, profileId: string) => invoke<string[]>("realmlist_activate", { id, profileId }),
  modulesList: (id: string) => invoke<ModuleView[]>("modules_list", { id }),
  getPublicModuleCatalog: (forceRefresh = false) =>
    invoke<PublicCatalogueResponse>("get_public_module_catalog", { forceRefresh }),
  analyzeGithubModule: (url: string, realmId: string) =>
    invoke<CompatibilityReport>("analyze_github_module", { url, realmId }),
  pbcConnection: (id: string) => invoke<PbcConnectionSetup>("pbc_connection", { id }),
  pbcListModels: (id: string, request: Omit<PbcConnectionUpdate, "model">) => invoke<PbcModel[]>("pbc_list_models", { id, request }),
  pbcSaveConnection: (id: string, update: PbcConnectionUpdate) => invoke<PbcConnectionSetup>("pbc_save_connection", { id, update }),
  moduleSetEnabled: (id: string, module: string, enabled: boolean) => invoke<void>("module_set_enabled", { id, module, enabled }),
  moduleUpdate: (id: string, module: string) => invoke<string>("module_update", { id, module }),
  pluginsRepair: (id: string) => invoke<string[]>("plugins_repair", { id }),
  moduleSettings: (id: string, module: string) => invoke<ModuleSetting[]>("module_settings", { id, module }),
  moduleSaveSettings: (id: string, module: string, changes: Record<string, string>) => invoke<string[]>("module_save_settings", { id, module, changes }),
  allSettings: (id: string) => invoke<AllSetting[]>("all_settings", { id }),
  allSettingsSave: (id: string, changes: Record<string, string>) => invoke<string[]>("all_settings_save", { id, changes }),
  reportContext: (id: string) => invoke<ReportContext>("report_context", { id }),
  reportTargets: () => invoke<ReportTarget[]>("report_targets"),
  listAccounts: (id: string) => invoke<AccountInfo[]>("list_accounts", { id }),
  accountSetPassword: (id: string, name: string, password: string) => invoke<void>("account_set_password", { id, name, password }),
  accountSetAccess: (id: string, name: string, level: number) => invoke<void>("account_set_access", { id, name, level }),
  accountRename: (id: string, name: string, newName: string, password: string) => invoke<void>("account_rename", { id, name, newName, password }),
  accountDelete: (id: string, name: string) => invoke<void>("account_delete", { id, name }),
  installNew: (dest: string, pkg?: string, gameData?: string, copyFrom?: string, assignFreePorts?: boolean) =>
    invoke<ServerSummary & { preview_core_error: string | null; modules_off: string[]; copied: CopyReport | null }>("install_new", { dest, package: pkg ?? null, gameData: gameData ?? null, copyFrom: copyFrom ?? null, assignFreePorts: assignFreePorts ?? null }),
  isClassicServer: (path: string) => invoke<boolean>("is_classic_server", { path }),
  repoLastPush: (repos: string[]) => invoke<Record<string, string | null>>("repo_last_push", { repos }),
  buildCacheSummary: (id: string) => invoke<BuildCacheSummary>("build_cache_summary", { id }),
  buildCacheClear: (id: string, module: string | null, sources: boolean) =>
    invoke<number>("build_cache_clear", { id, module, sources }),
  cancelInstall: () => invoke<void>("cancel_install"),
  createAccount: (id: string, username: string, password: string, administrator: boolean) =>
    invoke<void>("create_account", { id, username, password, administrator }),
  /** `background`: the repeating check, which must not start the database of a stopped server. */
  checkUpdate: (id: string, source?: string, background?: boolean) => queuedUpdateCheck(
    id, JSON.stringify([source ?? null, background ?? false]),
    () => invoke<UpdatePreview>("check_update", { id, source: source ?? null, background: background ?? false }),
  ),
  pendingUpdate: (id: string) => invoke<UpdateTxn | null>("pending_update", { id }),
  applyUpdate: (id: string, resolutions: Record<string, "keep" | "replace">, source?: string) =>
    invoke<{ txn: UpdateTxn; preexisting_character_count?: number; modules?: ModuleRebuild[] }>("apply_update", { id, source: source ?? null, resolutions }),
  rollbackUpdate: (id: string, txn: string) => invoke<UpdateTxn>("rollback_update", { id, txn }),
  retryUpdateValidation: (id: string, txn: string) => invoke<UpdateTxn>("retry_update_validation", { id, txn }),
  /** Creates the companions the startup fleet is missing (the limit is a fleet size). Returns how many were queued. */
  topUpStartupFleet: (id: string, realm?: RealmMode) => invoke<number>("top_up_startup_fleet", { id, realm: realm ?? null }),
  population: (id: string, realm?: RealmMode) => invoke<Population | null>("get_population", { id, realm: realm ?? null }),
  stopSpawning: (id: string, realm?: RealmMode) => invoke<{ count: number }>("companions_stop_spawning", { id, realm: realm ?? null }),
  takeOffline: (id: string, realm?: RealmMode) => invoke<{ count: number }>("companions_take_offline", { id, realm: realm ?? null }),
  despawnSome: (id: string, count: number, realm?: RealmMode) => invoke<{ count: number }>("companions_despawn_some", { id, count, realm: realm ?? null }),
  deleteAllCompanions: (id: string, realm?: RealmMode) => invoke<{ count: number }>("companions_delete_all", { id, realm: realm ?? null }),
  loginAllCompanions: (id: string, realm?: RealmMode) => invoke<string>("companions_login_all", { id, realm: realm ?? null }),
  spawnBotFleet: (id: string, race: number, level: number, realm?: RealmMode) => invoke<string>("companions_spawn_fleet", { id, race, level, realm: realm ?? null }),
  events: (id: string, realm: RealmMode) => invoke<EventsView>("events_view", { id, realm }),
  eventChoice: (id: string, realm: RealmMode, event: number, choice: EventChoice) =>
    invoke<EventEffect>("event_choice", { id, realm, event, choice }),
  eventRun: (id: string, realm: RealmMode, event: number, start: boolean) => invoke<boolean>("event_run", { id, realm, event, start }),
  openLink: (url: string) => invoke<void>("open_link", { url }),
  performance: (id: string) => invoke<Performance | null>("get_performance", { id }),
  companionSizes: () => invoke<CompanionSizes>("companion_sizes"),
  addCompanions: (
    id: string,
    count: number,
    realm?: RealmMode,
    level?: number,
    classId?: number,
    specId?: number,
    archetype?: string
  ) =>
    invoke<{ spawned: string | null; created: number | null; baseline: number | null }>("add_companions", {
      id,
      count,
      realm: realm ?? null,
      level: level ?? null,
      class_id: classId ?? null,
      spec_id: specId ?? null,
      archetype: archetype ?? null,
    }),
  getWildcardArchetypes: (id: string) => invoke<WildcardArchetypeDto[]>("get_wildcard_archetypes", { id }),
  clientGraphics: (id: string) => invoke<{ dxvk_disabled: boolean; enhancements_disabled: boolean }>("client_graphics", { id }),
  clientSetGraphics: (id: string, name: string, disabled: boolean) => invoke<{ dxvk_disabled: boolean; enhancements_disabled: boolean }>("client_set_graphics", { id, name, disabled }),
  clientDxvkStatus: (id: string) => invoke<DxvkStatus>("client_dxvk_status", { id }),
  clientClearCache: (id: string) => invoke<number>("client_clear_cache", { id }),
  clientOpenFolder: (id: string) => invoke<void>("client_open_folder", { id }),
  clientOpenAddonsFolder: (id: string) => invoke<void>("client_open_addons_folder", { id }),
  remoteSaveHosts: (hosts: SavedHost[]) => invoke<RemoteConnection>("remote_save_hosts", { hosts }),
  clientInfo: (id: string) => invoke<ClientInfo | null>("client_info", { id }),
  setClient: (id: string, path: string) => invoke<ClientInfo>("set_client", { id, path }),
  setRealmlist: (id: string, host: string) => invoke<string[]>("client_realmlist", { id, host }),
  installAddon: (id: string) => invoke<void>("client_install_addon", { id }),
  clientStatus: (id: string) => invoke<ClientStatus>("client_status", { id }),
  customRacesStatus: (id: string) => invoke<CustomRacesClientStatus | null>("custom_races_status", { id }),
  raceAvailability: (id: string) => invoke<RaceAvailability>("race_availability", { id }),
  raceAvailabilitySave: (id: string, catalogSha256: string, realm: RealmMode, disabledRaceIds: number[]) =>
    invoke<RaceAvailability>("race_availability_save", { id, catalogSha256, realm, disabledRaceIds }),
  customRacesUninstall: (id: string) => invoke<void>("custom_races_uninstall", { id }),
  customRacesInstall: (id: string) => invoke<void>("custom_races_install", { id }),
  customRacesToggleClient: (id: string, enabled: boolean) => invoke<void>("custom_races_toggle_client", { id, enabled }),
  play: (id: string) => invoke<DriverOutcome>("play", { id }),
  friendsStatus: (id: string) => invoke<FriendsStatus>("friends_status", { id }),
  friendsCheckInternet: () => invoke<InternetCheck>("friends_check_internet"),
  friendsEnable: (id: string, mode: FriendsMode, host?: string, useUpnp = false, lanAddressOverride: string | null = null) =>
    invoke<{ host: string; restart_required: boolean; note: string | null }>("friends_enable", { id, mode, host: host ?? null, useUpnp, lanAddressOverride }),
  friendsPackage: (id: string) => invoke<string>("friends_package", { id }),
  runDiagnostics: (id: string) => invoke<{ checks: DiagCheck[]; problems: number }>("run_diagnostics", { id }),
  verifyFiles: (id: string) => invoke<{ path: string; kind: "missing" | "changed" }[]>("verify_files", { id }),
  exportDiagnostics: (id: string) => invoke<string>("export_diagnostics", { id }),
  listCrashes: (id: string, limit?: number) => invoke<CrashItem[]>("list_crashes", { id, limit: limit ?? null }),
  consoleTail: (id: string, source: ConsoleSource, filter?: string, lines = 300) =>
    invoke<ConsoleLine[]>("console_tail", { id, source, filter: filter ?? null, lines }),
  consoleRisk: (command: string) => invoke<"normal" | "dangerous">("console_risk", { command }),
  consoleCommand: (id: string, command: string, confirmed: boolean) => invoke<string>("console_command", { id, command, confirmed }),
  previewPreset: (id: string, scope: Scope, preset: string) => invoke<PresetPreview>("preview_preset", { id, scope, preset }),
  previewInstallMsvc: (realmId?: string) =>
    invoke<{ ready: boolean; restart_required: boolean; message: string; toolchain: ToolchainStatus }>("preview_install_msvc", { realmId: realmId ?? null }),
  previewPullBuilderImage: (realmId?: string) =>
    invoke<ToolchainStatus>("preview_pull_builder_image", { realmId: realmId ?? null }),
  previewToolchainStatus: (realmId?: string) =>
    invoke<ToolchainStatus>("preview_toolchain_status", { realmId: realmId ?? null }),
  previewBuildModule: (realmId: string, sourceUrlOrPath: string) =>
    invoke<BuildResult>("preview_build_module", { realmId, sourceUrlOrPath }),
  previewInstallModule: (
    realmId: string,
    moduleId: string,
    version: string,
    applySql: boolean,
    opts?: {
      createBackup?: boolean;
      acknowledgeRisk?: boolean;
      sourceRepo?: string | null;
      commitSha?: string | null;
    }
  ) =>
    invoke<PreviewInstallResult>("preview_install_module", {
      realmId,
      moduleId,
      version,
      applySql,
      createBackup: opts?.createBackup ?? null,
      acknowledgeRisk: opts?.acknowledgeRisk ?? null,
      sourceRepo: opts?.sourceRepo ?? null,
      commitSha: opts?.commitSha ?? null,
    }),
  previewToggleModule: (realmId: string, moduleId: string, enable: boolean) =>
    invoke<string>("preview_toggle_module", { realmId, moduleId, enable }),
  previewRemoveModule: (realmId: string, moduleId: string) =>
    invoke<string>("preview_remove_module", { realmId, moduleId }),
  previewListInstalledPlugins: (realmId: string) =>
    invoke<InstalledPreviewPlugin[]>("preview_list_installed_plugins", { realmId }),
  previewExportDiagnostics: (realmId?: string) =>
    invoke<string>("preview_export_diagnostics", { realmId: realmId ?? null }),
  modularCopyPreview: (path: string) => invoke<CopyPreview>("modular_copy_preview", { path }),
  previewCheckUpdates: (realmId: string) =>
    invoke<SolverVerdict>("preview_check_updates", { realmId }),
  previewCancelBuild: () => invoke<boolean>("preview_cancel_build"),
  previewGetBuildProfile: () => invoke<BuildCpuProfile>("preview_get_build_profile"),
  previewSetBuildProfile: (profile: BuildCpuProfile) =>
    invoke<void>("preview_set_build_profile", { profile }),
  previewPluginSqlPlan: (realmId: string, moduleId: string, version: string) =>
    invoke<PluginSqlPlan>("preview_plugin_sql_plan", { realmId, moduleId, version }),
  previewReadPluginSql: (realmId: string, moduleId: string, version: string, relPath: string) =>
    invoke<string>("preview_read_plugin_sql", { realmId, moduleId, version, relPath }),
  previewCheckPluginUpdates: (realmId: string) =>
    invoke<PluginUpdateStatus[]>("preview_check_plugin_updates", { realmId }),
  previewOpenPluginConf: (realmId: string, confFile: string) =>
    invoke<void>("preview_open_plugin_conf", { realmId, confFile }),
  previewAcknowledgeAndEnable: (realmId: string, moduleId: string, commitSha?: string | null) =>
    invoke<void>("preview_acknowledge_and_enable", { realmId, moduleId, commitSha: commitSha ?? null }),
};

export function asUiError(e: unknown): UiError {
  if (e && typeof e === "object" && "human" in e) return e as UiError;
  let text = "";
  if (typeof e === "string") {
    text = e;
  } else if (e instanceof Error) {
    text = e.message;
  } else if (e && typeof e === "object") {
    const o = e as Record<string, unknown>;
    text = (typeof o.technical === "string" && o.technical !== "[object Object]" && o.technical) ||
           (typeof o.message === "string" && o.message !== "[object Object]" && o.message) ||
           (typeof o.error === "string" && o.error !== "[object Object]" && o.error) ||
           (typeof o.reason === "string" && o.reason !== "[object Object]" && o.reason) ||
           "";
    if (!text) {
      try {
        const json = JSON.stringify(e);
        if (json && json !== "{}") text = json;
      } catch {}
    }
  }
  if (!text || text === "[object Object]") {
    text = String(e);
    if (text === "[object Object]") text = "Неизвестная системная ошибка (см. логи)";
  }
  return {
    human: { code: "unknown", title: "Что-то пошло не так", message: text, actions: ["show_details"] },
    technical: text,
  };
}
