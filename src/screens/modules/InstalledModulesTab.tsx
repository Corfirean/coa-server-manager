import { Fragment } from "react";
import {
  CheckCircle2,
  Download,
  Layers,
  Loader2,
  RefreshCw,
  Settings2,
  ShieldAlert,
  Square,
  Trash2,
  X,
} from "lucide-react";
import {
  api,
  type CustomRaceCharacters,
  type CustomRacesClientStatus,
  type CustomRacesProgress,
  type InstalledPreviewPlugin,
  type ModuleView,
  type PluginUpdateStatus,
} from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";
import { useI18n } from "@/i18n";
import type { UnsavedChangesGuard } from "@/lib/unsavedGuard";
import { RaceAvailabilitySettings } from "@/screens/RaceAvailabilitySettings";
import { PbcConnectionSettings } from "@/screens/PbcConnectionSettings";
import { DynamicModuleSettings } from "./DynamicModuleSettings";
import {
  GithubMark,
  OFFICIAL_IDS,
  SettingsPanel,
  StatusBadge,
  Tile,
  cleanModuleName,
  formatDate,
  stageLabel,
  type OperationProgressState,
} from "./types";

export function InstalledModulesTab({
  serverId,
  clang,
  modules,
  installedModules,
  parts,
  dungeonClear,
  installedPlugins,
  pluginUpdates,
  checkingUpdates,
  changed,
  openSettings,
  setOpenSettings,
  toggling,
  updatingModule,
  activeInstall,
  activeUpdateProgress,
  onCancelUpdate,
  racesInstalling,
  racesPatchStatus,
  racesProgress,
  raceChars,
  purging,
  purged,
  actionInProgress,
  errorPresent,
  onToggleModule,
  onUpdateModule,
  onCheckPluginUpdates,
  onAcknowledgeAndEnable,
  onRequestRemove,
  onInstallClientPatch,
  onUninstallClientPatch,
  onLinkClient,
  onPurgeBots,
  onOpenCatalog,
  onSaved,
  setGuard,
  setPbcGuard,
  setRacesGuard,
}: {
  serverId: string;
  clang: boolean;
  modules: ModuleView[] | null;
  installedModules: ModuleView[];
  parts: ModuleView[];
  dungeonClear: ModuleView | null;
  installedPlugins: InstalledPreviewPlugin[];
  pluginUpdates: PluginUpdateStatus[];
  checkingUpdates: boolean;
  changed: boolean;
  openSettings: string | null;
  setOpenSettings: (id: string | null) => void;
  toggling: string | null;
  updatingModule: string | null;
  activeInstall: OperationProgressState | null;
  activeUpdateProgress: OperationProgressState | null;
  onCancelUpdate: () => void;
  racesInstalling: boolean;
  racesPatchStatus: CustomRacesClientStatus | null;
  racesProgress: CustomRacesProgress | null;
  raceChars: CustomRaceCharacters | null;
  purging: boolean;
  purged: number | null;
  actionInProgress: string | null;
  errorPresent: boolean;
  onToggleModule: (m: ModuleView) => void;
  onUpdateModule: (id: string) => void;
  onCheckPluginUpdates: () => void;
  onAcknowledgeAndEnable: (id: string, commitSha?: string | null) => void;
  onRequestRemove: (id: string, displayName: string) => void;
  onInstallClientPatch: () => void;
  onUninstallClientPatch: () => void;
  onLinkClient: () => void;
  onPurgeBots: () => void;
  onOpenCatalog: () => void;
  onSaved: () => void;
  setGuard: (g: UnsavedChangesGuard | null) => void;
  setPbcGuard: (g: UnsavedChangesGuard | null) => void;
  setRacesGuard: (g: UnsavedChangesGuard | null) => void;
}) {
  const { t, locale } = useI18n();
  const selectedModule = modules?.find((m) => m.id === openSettings) ?? null;
  const selectedModuleIndex = installedModules.findIndex(
    (m) => m.id === (openSettings === "dungeon-clear" ? "playerbots" : openSettings)
  );

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-muted">{t("mod.installedSubtitle")}</p>
        <div className="flex items-center gap-2">
          {installedPlugins.length > 0 && (
            <Button
              size="sm"
              variant="ghost"
              disabled={checkingUpdates}
              onClick={onCheckPluginUpdates}
              className="h-7 border border-line px-2.5 text-xs"
            >
              <RefreshCw className={cn("mr-1.5 h-3.5 w-3.5", checkingUpdates && "animate-spin text-gold")} aria-hidden />
              {checkingUpdates ? t("mod.checkingUpdates") : t("mod.checkUpdates")}
            </Button>
          )}
          {changed && (
            <span className="rounded border border-gold/30 bg-gold/10 px-2.5 py-1 text-xs text-gold">
              {t("mod.restart")}
            </span>
          )}
        </div>
      </div>

      <div className="grid gap-4 sm:grid-cols-2">
        {activeInstall && (
          <Card className="space-y-3 border-gold/40 bg-gold/5 p-5 sm:col-span-2" role="status">
            <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
              <div className="flex min-w-0 items-center gap-2">
                <Loader2 className="h-4 w-4 shrink-0 animate-spin text-gold" aria-hidden />
                <span className="text-sm font-semibold text-ink">
                  {t("mod.install.inProgressTitle", { name: activeInstall.displayName })}
                </span>
                <span className="text-gold">— {stageLabel(activeInstall.progress.stage, t)}</span>
                {activeInstall.progress.current_step != null && activeInstall.progress.total_steps != null && (
                  <span className="font-mono text-zinc-300">
                    ({t("mod.install.stepOf", { cur: activeInstall.progress.current_step, total: activeInstall.progress.total_steps })})
                  </span>
                )}
              </div>
              <div className="flex items-center gap-2 font-mono">
                <span className="font-bold text-gold">{activeInstall.progress.progress_pct}%</span>
                <span className="text-zinc-400">({activeInstall.elapsedSeconds.toFixed(1)}s)</span>
              </div>
            </div>
            {activeInstall.progress.detail && (
              <p className="truncate font-mono text-[11px] text-zinc-300">{activeInstall.progress.detail}</p>
            )}
            <div className="h-2 w-full overflow-hidden rounded-full border border-line/40 bg-black/50">
              <div
                className="h-full bg-gradient-to-r from-amber-500 via-yellow-400 to-amber-300 transition-all duration-300"
                style={{ width: `${Math.max(5, Math.min(100, activeInstall.progress.progress_pct))}%` }}
              />
            </div>
            <p className="text-[11px] text-muted">{t("mod.install.willAppearHint")}</p>
          </Card>
        )}

        {modules === null && !errorPresent && (
          <div className="flex items-center gap-2 text-sm text-muted sm:col-span-2">
            <Loader2 className="h-4 w-4 animate-spin" aria-hidden />
            {t("overview.checking")}
          </div>
        )}

        {modules !== null && installedModules.length === 0 && (
          <Card className="space-y-2 p-8 text-center text-muted sm:col-span-2">
            <p className="text-sm font-medium text-ink">{t("mod.emptyTitle")}</p>
            <p className="text-xs text-muted">{t("mod.emptyText")}</p>
            <Button size="sm" variant="primary" onClick={onOpenCatalog} className="mt-2 text-xs">
              <Layers className="mr-1.5 h-3.5 w-3.5" aria-hidden />
              {t("mod.openCatalog")}
            </Button>
          </Card>
        )}

        {installedModules.map((m, i) => {
          const pluginMeta = installedPlugins.find((p) => p.id === m.id);
          const isDynamic =
            m.component_type === "DYNAMIC_DLL" ||
            (!OFFICIAL_IDS.has(m.id) && (Boolean(pluginMeta) || m.id.length === 40));
          const canRemove = m.can_remove ?? isDynamic;
          const displayName = cleanModuleName(m.name, m.id);
          const updateInfo = pluginUpdates.find((u) => u.module_id === m.id && u.update_available);
          const disabledReason = m.disabled_reason ?? pluginMeta?.disabled_reason;

          return (
            <Fragment key={m.id}>
              <Card
                className={cn(
                  "flex flex-col gap-4 p-5 transition-colors",
                  (!m.installed || m.status === "soon") && "opacity-60",
                  openSettings === m.id && "border-gold/50"
                )}
              >
                <div className="flex items-start gap-4">
                  <Tile icon={m.icon} off={!m.enabled || !m.installed || m.status === "soon"} />
                  <div className="min-w-0 flex-1 pr-2">
                    <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                      <h3 className="max-w-[220px] truncate font-semibold leading-tight text-ink sm:max-w-[280px]" title={displayName}>
                        {displayName}
                      </h3>
                      {m.version && <span className="font-mono text-xs font-normal text-muted">{m.version}</span>}
                      <StatusBadge status={m.status} />
                      {pluginMeta?.sql_only && (
                        <span className="rounded border border-emerald-500/30 bg-emerald-500/10 px-1.5 py-0.2 font-mono text-[10px] uppercase text-emerald-400">
                          {t("mod.sqlOnlyBadge")}
                        </span>
                      )}
                      {m.component_type === "DYNAMIC_DLL" && !pluginMeta?.sql_only && (
                        <span className="rounded border border-sky-500/30 bg-sky-500/10 px-1.5 py-0.2 font-mono text-[10px] uppercase text-sky-400">
                          {clang ? ".so" : "DLL"}
                        </span>
                      )}
                      {m.component_type === "CORE_EMBEDDED" && (
                        <span className="rounded border border-amber-500/30 bg-amber-500/10 px-1.5 py-0.2 font-mono text-[10px] uppercase text-amber-400">
                          EMBEDDED
                        </span>
                      )}
                      {m.component_type === "CONTENT_PACK" && (
                        <span className="rounded border border-purple-500/30 bg-purple-500/10 px-1.5 py-0.2 font-mono text-[10px] uppercase text-purple-400">
                          CONTENT
                        </span>
                      )}
                      {m.component_type === "CLIENT_PATCH" && (
                        <span className="rounded border border-emerald-500/30 bg-emerald-500/10 px-1.5 py-0.2 font-mono text-[10px] uppercase text-emerald-400">
                          CLIENT PATCH
                        </span>
                      )}
                    </div>
                    <p className="mt-1.5 line-clamp-2 text-xs text-muted">{m.description[locale] ?? m.description.en}</p>
                    {m.id === "companions" && <p className="mt-1 text-[11px] text-zinc-400">{t("mod.squidExclusion")}</p>}
                    {(m.id === "playerbots" || m.id === "squid") && (
                      <p className="mt-1 text-[11px] text-zinc-400">{t("mod.companionsExclusion")}</p>
                    )}
                    {m.id === "playerbots" && dungeonClear && (
                      <p className="mt-1 text-[11px] text-zinc-400">{t("mod.dungeonClearHint")}</p>
                    )}
                  </div>

                  {m.installed && m.switchable && (
                    <button
                      role="switch"
                      aria-checked={m.enabled}
                      aria-label={t("mod.switch", { name: displayName })}
                      aria-busy={toggling === m.id}
                      disabled={toggling !== null || (m.id === "custom-races" && racesInstalling)}
                      onClick={() => onToggleModule(m)}
                      className={cn(
                        "relative mt-1 h-6 w-11 shrink-0 cursor-pointer rounded-full transition-colors",
                        m.enabled ? "bg-gold" : "bg-white/15",
                        m.id === "custom-races" && racesInstalling && "cursor-not-allowed opacity-50"
                      )}
                    >
                      <span
                        className={cn(
                          "absolute top-0.5 h-5 w-5 rounded-full bg-white transition-all",
                          m.enabled ? "left-[22px]" : "left-0.5"
                        )}
                      />
                    </button>
                  )}
                  {m.installed && !m.switchable && m.status !== "soon" && (
                    // A module that cannot be switched is either built in for good or blocked on this realm.
                    <span className="mt-1.5 shrink-0 text-xs text-muted">
                      {m.compatibility === "unsupported"
                        ? t("mod.unavailableHere")
                        : m.compatibility === "requires-squid"
                          ? t("mod.requiresSquid")
                          : t("mod.alwaysOn")}
                    </span>
                  )}
                </div>

                {toggling === m.id && (
                  <p role="status" className="flex items-center gap-2 text-xs text-gold">
                    <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden />
                    {t("mod.switching")}
                  </p>
                )}

                {disabledReason && (
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-warn/40 bg-warn/10 px-3 py-2 text-xs text-warn" role="alert">
                    <span className="flex items-start gap-2">
                      <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
                      <span>{t("mod.disabledReason", { reason: disabledReason })}</span>
                    </span>
                    {!m.enabled && (
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={actionInProgress !== null}
                        onClick={() => onAcknowledgeAndEnable(m.id, m.source_commit)}
                        className="h-7 border border-warn/40 text-xs text-ink hover:bg-warn/20"
                      >
                        {t("mod.acknowledgeEnable")}
                      </Button>
                    )}
                  </div>
                )}

                {m.boot_status && (
                  <div className="text-[11px] text-muted">{t("mod.bootStatus", { status: m.boot_status })}</div>
                )}

                {updateInfo?.upstream_pushed_at && (
                  <div className="flex items-center gap-2 rounded-md border border-sky-400/30 bg-sky-400/10 px-3 py-1.5 text-xs text-sky-300">
                    <CheckCircle2 className="h-3.5 w-3.5 shrink-0" aria-hidden />
                    <span>{t("mod.upstreamUpdate", { date: formatDate(updateInfo.upstream_pushed_at) })}</span>
                  </div>
                )}

                {m.installed && m.available_commit && (
                  <div className="space-y-2 rounded-md border border-gold/30 bg-gold/5 px-3 py-2 text-xs">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span>
                        {t("mod.update.available", {
                          from: (m.source_commit ?? "?").slice(0, 8),
                          to: m.available_commit.slice(0, 8),
                        })}
                        <span className="ml-1 text-muted">{t("mod.update.hint")}</span>
                      </span>
                      <div className="flex items-center gap-2">
                        {updatingModule === m.id &&
                          activeUpdateProgress?.moduleId === m.id &&
                          ["PREPARING", "STAGING", "CONFIGURING", "COMPILING", "LINKING"].includes(
                            activeUpdateProgress.progress.stage
                          ) && (
                            <Button
                              size="sm"
                              variant="ghost"
                              onClick={onCancelUpdate}
                              className="h-7 border border-bad/40 px-2 text-xs text-bad hover:bg-bad/10"
                            >
                              <Square className="mr-1 h-3 w-3 fill-bad" aria-hidden />
                              {t("mod.update.cancelBtn")}
                            </Button>
                          )}
                        <Button
                          size="sm"
                          variant="secondary"
                          disabled={updatingModule !== null || toggling !== null}
                          onClick={() => onUpdateModule(m.id)}
                        >
                          {updatingModule === m.id && <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />}
                          {updatingModule === m.id ? t("mod.update.working") : t("mod.update.do")}
                        </Button>
                      </div>
                    </div>
                    {updatingModule === m.id && activeUpdateProgress?.moduleId === m.id && (
                      <div className="space-y-1.5 border-t border-gold/20 pt-2">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <span className="flex items-center gap-1.5 font-medium text-gold">
                            {stageLabel(activeUpdateProgress.progress.stage, t)}
                            {activeUpdateProgress.progress.current_step != null &&
                              activeUpdateProgress.progress.total_steps != null && (
                                <span className="font-mono text-[11px] text-zinc-300">
                                  (
                                  {t("mod.build.filesProgress", {
                                    done: activeUpdateProgress.progress.current_step,
                                    total: activeUpdateProgress.progress.total_steps,
                                  })}
                                  )
                                </span>
                              )}
                          </span>
                          <span className="font-mono text-[11px] text-zinc-300">
                            {activeUpdateProgress.progress.progress_pct}% · {activeUpdateProgress.elapsedSeconds.toFixed(1)}s
                          </span>
                        </div>
                        {activeUpdateProgress.progress.detail && (
                          <p className="truncate font-mono text-[11px] text-muted">{activeUpdateProgress.progress.detail}</p>
                        )}
                        <div className="h-1.5 w-full overflow-hidden rounded-full bg-black/50">
                          <div
                            className="h-full bg-gradient-to-r from-amber-500 via-yellow-400 to-amber-300 transition-all duration-300"
                            style={{ width: `${Math.max(5, Math.min(100, activeUpdateProgress.progress.progress_pct))}%` }}
                          />
                        </div>
                      </div>
                    )}
                  </div>
                )}

                {m.id === "custom-races" && (
                  <div className="flex items-center gap-1.5 text-[11px] text-muted">
                    <span
                      className={cn(
                        "h-2 w-2 rounded-full",
                        racesPatchStatus?.state === "enabled"
                          ? "bg-ok"
                          : racesPatchStatus?.state === "disabled"
                          ? "bg-muted"
                          : "bg-warn"
                      )}
                    />
                    <span>
                      {t("mod.clientPatch")}
                      <strong>
                        {racesPatchStatus?.state === "enabled"
                          ? t("mod.patchActive")
                          : racesPatchStatus?.state === "disabled"
                          ? t("mod.patchDisabled")
                          : t("mod.patchNotInstalled")}
                      </strong>
                    </span>
                  </div>
                )}

                <div className="mt-auto flex items-center justify-between gap-2 border-t border-line/40 pt-3">
                  <div className="flex items-center gap-2">
                    <button
                      onClick={() => void api.openLink(m.repo)}
                      title={t("mod.github")}
                      aria-label={`${t("mod.github")}: ${displayName}`}
                      className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-line text-muted transition-colors hover:border-gold/50 hover:text-ink"
                    >
                      <GithubMark className="h-3.5 w-3.5" />
                    </button>
                    {!m.page && m.installed && (m.has_settings || m.id === "custom-races") && m.status !== "soon" && (
                      <Button
                        size="sm"
                        variant="ghost"
                        aria-expanded={openSettings === m.id}
                        onClick={() => setOpenSettings(openSettings === m.id ? null : m.id)}
                        className={cn("h-7 px-2.5 text-xs", openSettings === m.id && "border border-gold/40 bg-gold/15 text-gold")}
                      >
                        <Settings2 className="mr-1 h-3.5 w-3.5" aria-hidden /> {t("mod.settings")}
                      </Button>
                    )}
                    {m.id === "playerbots" && m.installed && dungeonClear && (
                      <Button
                        size="sm"
                        variant="ghost"
                        aria-expanded={openSettings === "dungeon-clear"}
                        onClick={() => setOpenSettings(openSettings === "dungeon-clear" ? null : "dungeon-clear")}
                        className={cn(
                          "h-7 px-2.5 text-xs",
                          openSettings === "dungeon-clear" && "border border-gold/40 bg-gold/15 text-gold"
                        )}
                      >
                        <Settings2 className="mr-1 h-3.5 w-3.5" aria-hidden /> Dungeon Clear
                      </Button>
                    )}
                  </div>

                  <div className="flex items-center gap-2">
                    {m.id === "custom-races" &&
                      (!racesPatchStatus ||
                        racesPatchStatus.state === "not-installed" ||
                        racesPatchStatus.state === "partially-installed") && (
                        <Button
                          size="sm"
                          variant="primary"
                          disabled={toggling !== null || racesInstalling}
                          onClick={onInstallClientPatch}
                          className="h-7 px-3 text-xs"
                        >
                          {racesInstalling ? (
                            <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />
                          ) : (
                            <Download className="mr-1.5 h-3.5 w-3.5" aria-hidden />
                          )}
                          {t("mod.cat.installPatch")}
                        </Button>
                      )}

                    {canRemove && (
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={() => onRequestRemove(m.id, displayName)}
                        disabled={actionInProgress === `remove-${m.id}`}
                        className="h-7 px-2 text-xs text-bad hover:bg-bad/10 hover:text-bad"
                      >
                        <Trash2 className="mr-1 h-3.5 w-3.5" aria-hidden />
                        {t("mod.remove")}
                      </Button>
                    )}
                  </div>
                </div>
              </Card>

              {selectedModule?.has_settings &&
                !selectedModule.page &&
                selectedModuleIndex >= 0 &&
                Math.floor(selectedModuleIndex / 2) === Math.floor(i / 2) &&
                (i % 2 === 1 || i === installedModules.length - 1) && (
                  <SettingsPanel key={selectedModule.id} className="sm:col-span-2">
                    <div className="mb-3 flex items-center justify-between border-b border-line pb-3">
                      <h3 className="flex items-center gap-2 text-sm font-semibold text-ink">
                        <Settings2 className="h-4 w-4 text-gold" aria-hidden />
                        {t("mod.settingsOf", { name: cleanModuleName(selectedModule.name, selectedModule.id) })}
                      </h3>
                      <button onClick={() => setOpenSettings(null)} className="flex items-center gap-1 text-xs text-muted hover:text-ink">
                        <X className="h-4 w-4" aria-hidden />
                      </button>
                    </div>

                    {selectedModule.id === "mod-pbc" && (
                      <PbcConnectionSettings serverId={serverId} onSaved={onSaved} onRegisterGuard={setPbcGuard} />
                    )}

                    <DynamicModuleSettings
                      serverId={serverId}
                      module={selectedModule}
                      confFiles={installedPlugins.find((p) => p.id === selectedModule.id)?.conf_files}
                      onSaved={onSaved}
                      onRegisterGuard={setGuard}
                    />

                    {selectedModule.id === "custom-races" && (
                      <div className="mt-4 space-y-4 border-t border-line/40 pt-4">
                        <div className="flex items-center justify-between">
                          <h4 className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-ink">
                            <Download className="h-4 w-4 text-gold" aria-hidden />
                            {t("mod.mpqTitle")}
                          </h4>
                          <span className="text-xs text-muted">
                            {t("mod.mpqVersion", { v: racesPatchStatus?.version ?? t("mod.mpqNotRecorded") })}
                          </span>
                        </div>

                        {modules?.find((x) => x.id === "custom-races")?.enabled === false &&
                          raceChars &&
                          raceChars.players + raceChars.companionBots + raceChars.squidBots > 0 && (
                            <div className="mb-2 rounded-md border border-warn/40 bg-warn/5 p-2 text-xs" role="status">
                              <p>
                                {t("races.offCharacters", {
                                  players: raceChars.players,
                                  bots: raceChars.companionBots + raceChars.squidBots,
                                })}
                              </p>
                              {raceChars.companionBots > 0 && (
                                <Button
                                  size="sm"
                                  variant="ghost"
                                  className="mt-1 h-auto whitespace-normal py-1 text-left"
                                  disabled={purging}
                                  onClick={onPurgeBots}
                                >
                                  {purging && <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden />}
                                  {t("races.purgeBots", { n: raceChars.companionBots })}
                                </Button>
                              )}
                            </div>
                          )}

                        {purged !== null && (
                          <p className="mb-2 text-xs text-ok" role="status">
                            {t("races.purged", { n: purged })}
                          </p>
                        )}

                        {racesInstalling && racesProgress ? (
                          <div className="rounded-lg border border-gold/30 bg-gold/5 p-3">
                            <div className="flex items-center justify-between gap-3 text-xs">
                              <span className="flex min-w-0 items-center gap-2 font-medium text-ink">
                                <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-gold" aria-hidden />
                                <span className="truncate">{racesProgress.step}</span>
                              </span>
                              <span className="shrink-0 font-mono text-xs font-semibold text-gold">
                                {Math.round(racesProgress.percent * 100)}%
                              </span>
                            </div>
                            <div
                              className="mt-2.5 h-2 w-full overflow-hidden rounded-full bg-white/10"
                              role="progressbar"
                              aria-valuenow={Math.round(racesProgress.percent * 100)}
                              aria-valuemin={0}
                              aria-valuemax={100}
                            >
                              <div
                                className="h-full rounded-full bg-gold transition-all duration-300"
                                style={{ width: `${Math.round(racesProgress.percent * 100)}%` }}
                              />
                            </div>
                          </div>
                        ) : !racesPatchStatus?.clientPath ? (
                          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-warn/40 bg-warn/10 p-3 text-xs">
                            <span className="text-warn">{t("mod.races.linkClientFirst")}</span>
                            <Button
                              size="sm"
                              variant="primary"
                              className="h-7 shrink-0 px-3 text-xs"
                              onClick={onLinkClient}
                            >
                              {t("btn.setupClient")}
                            </Button>
                          </div>
                        ) : (
                          <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line/40 bg-black/20 p-3 text-xs">
                            <div className="flex items-center gap-2">
                              {racesPatchStatus?.state === "enabled" && (
                                <span className="inline-flex items-center gap-1.5 rounded-full border border-ok/30 bg-ok/10 px-2.5 py-1 text-xs text-ok">
                                  <span className="h-1.5 w-1.5 rounded-full bg-ok" />
                                  {t("races.patch.active")}
                                </span>
                              )}
                              {racesPatchStatus?.state === "disabled" && (
                                <span className="inline-flex items-center gap-1.5 rounded-full border border-white/15 bg-white/5 px-2.5 py-1 text-xs text-muted">
                                  <span className="h-1.5 w-1.5 rounded-full bg-muted" />
                                  {t("races.patch.disabled")}
                                </span>
                              )}
                              {racesPatchStatus?.state === "not-installed" && (
                                <span className="inline-flex items-center gap-1.5 rounded-full border border-warn/30 bg-warn/10 px-2.5 py-1 text-xs text-warn">
                                  <span className="h-1.5 w-1.5 rounded-full bg-warn" />
                                  {t("races.patch.notInstalled")}
                                </span>
                              )}
                              {racesPatchStatus?.state === "partially-installed" && (() => {
                                const outdated = !!racesPatchStatus.version && racesPatchStatus.version !== racesPatchStatus.latestVersion;
                                return (
                                  <span className="inline-flex items-center gap-1.5 rounded-full border border-warn/30 bg-warn/10 px-2.5 py-1 text-xs text-warn">
                                    <span className="h-1.5 w-1.5 rounded-full bg-warn" />
                                    {outdated
                                      ? (locale === "ru" ? `Устарел (${racesPatchStatus.version})` : `Outdated (${racesPatchStatus.version})`)
                                      : t("races.patch.partial", {
                                          a: racesPatchStatus.installedMpqs,
                                          b: racesPatchStatus.totalMpqs,
                                        })}
                                  </span>
                                );
                              })()}
                            </div>
                            <div className="flex items-center gap-2">
                              <Button
                                size="sm"
                                variant="secondary"
                                className="h-7 border border-gold/40 px-3 text-xs hover:border-gold"
                                disabled={toggling !== null || racesInstalling || !racesPatchStatus?.clientPath}
                                onClick={onInstallClientPatch}
                              >
                                {racesInstalling && <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />}
                                {racesPatchStatus?.state === "not-installed" ? t("races.patch.install") : t("races.patch.repair")}
                              </Button>
                              {racesPatchStatus && racesPatchStatus.state !== "not-installed" && (
                                <Button
                                  size="sm"
                                  variant="ghost"
                                  disabled={toggling !== null || racesInstalling}
                                  onClick={onUninstallClientPatch}
                                  className="text-xs"
                                >
                                  {t("races.patch.uninstall")}
                                </Button>
                              )}
                            </div>
                          </div>
                        )}

                        <RaceAvailabilitySettings
                          serverId={serverId}
                          blocked={racesInstalling || toggling !== null}
                          onSaved={onSaved}
                          onRegisterGuard={setRacesGuard}
                        />

                        {parts
                          .filter((p) => p.part_of === "custom-races" && p.installed)
                          .map((p) => (
                            <section key={p.id} className="mt-6 border-t border-line pt-5" aria-label={p.name}>
                              <div className="flex items-start justify-between gap-4">
                                <div>
                                  <h3 className="font-semibold">{p.name}</h3>
                                  <p className="mt-1 text-sm text-muted">{p.description[locale] ?? p.description.en}</p>
                                </div>
                                {p.switchable && (
                                  <button
                                    role="switch"
                                    aria-checked={p.enabled}
                                    aria-label={t("mod.switch", { name: p.name })}
                                    aria-busy={toggling === p.id}
                                    disabled={toggling !== null || racesInstalling}
                                    onClick={() => onToggleModule(p)}
                                    className={cn(
                                      "relative mt-1 h-6 w-11 shrink-0 cursor-pointer rounded-full transition-colors",
                                      p.enabled ? "bg-gold" : "bg-white/15"
                                    )}
                                  >
                                    <span
                                      className={cn(
                                        "absolute top-0.5 h-5 w-5 rounded-full bg-white transition-all",
                                        p.enabled ? "left-[22px]" : "left-0.5"
                                      )}
                                    />
                                  </button>
                                )}
                              </div>
                              {p.enabled && p.has_settings && <DynamicModuleSettings serverId={serverId} module={p} onSaved={onSaved} />}
                            </section>
                          ))}
                      </div>
                    )}
                  </SettingsPanel>
                )}
            </Fragment>
          );
        })}
      </div>
    </div>
  );
}
