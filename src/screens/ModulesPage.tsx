import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  Database,
  Download,
  Hammer,
  Loader2,
  MoreHorizontal,
  Search,
  Shield,
  Terminal,
  X,
} from "lucide-react";
import {
  api,
  asUiError,
  type BuildCpuProfile,
  type BuildProgressEvent,
  type BuildResult,
  type CompatibilityReport,
  type CustomRaceCharacters,
  type CustomRacesClientStatus,
  type CustomRacesProgress,
  type InstalledPreviewPlugin,
  type ModuleOperationProgress,
  type ModuleView,
  type PluginUpdateStatus,
  type PreviewInstallResult,
  type PublicCatalogueItem,
  type PublicCatalogueResponse,
  type ToolchainStatus,
  type UiError,
} from "@/lib/api";
import { cn, formatBytes } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useHuman, useI18n } from "@/i18n";
import { BuildCacheDialog } from "@/screens/BuildCacheDialog";
import { ClientDialog } from "@/screens/ClientDialog";
import type { UnsavedChangesGuard } from "@/lib/unsavedGuard";
import { BuildConsoleTab } from "./modules/BuildConsoleTab";
import { CatalogTab } from "./modules/CatalogTab";
import { InstalledModulesTab } from "./modules/InstalledModulesTab";
import { RemovePluginModal } from "./modules/RemovePluginModal";
import { SqlReviewModal } from "./modules/SqlReviewModal";
import { ToolchainTab } from "./modules/ToolchainTab";
import {
  OFFICIAL_IDS,
  VERIFIED_CATALOG,
  formatErrorMessage,
  normalizeUrlSlug,
  stageLabel,
  type BuildProgressState,
  type CatalogFilter,
  type OperationProgressState,
  type TabId,
  type VerifiedCatalogModule,
} from "./modules/types";

export function ModulesPage({
  serverId,
  onChanged,
  onRegisterGuard,
}: {
  serverId: string;
  onChanged?: () => void;
  onRegisterGuard?: (guard: UnsavedChangesGuard | null) => void;
}) {
  const { t } = useI18n();
  const human = useHuman();

  const [activeTab, setActiveTab] = useState<TabId>("installed");
  const [modules, setModules] = useState<ModuleView[] | null>(null);
  const [openSettings, setOpenSettings] = useState<string | null>(null);
  const [parts, setParts] = useState<ModuleView[]>([]);
  const toggleLock = useRef(false);
  const [toggling, setToggling] = useState<string | null>(null);
  const [updatingModule, setUpdatingModule] = useState<string | null>(null);
  const [updatedNote, setUpdatedNote] = useState<string | null>(null);
  const [changed, setChanged] = useState(false);

  const [racesPatchStatus, setRacesPatchStatus] = useState<CustomRacesClientStatus | null>(null);
  const [raceChars, setRaceChars] = useState<CustomRaceCharacters | null>(null);
  const [purging, setPurging] = useState(false);
  const [purged, setPurged] = useState<number | null>(null);
  const [racesInstalling, setRacesInstalling] = useState(false);
  const [racesProgress, setRacesProgress] = useState<CustomRacesProgress | null>(null);
  const [clientDialogOpen, setClientDialogOpen] = useState(false);
  const [clientDialogReason, setClientDialogReason] = useState<string | null>(null);

  const [guard, setGuard] = useState<UnsavedChangesGuard | null>(null);
  const [racesGuard, setRacesGuard] = useState<UnsavedChangesGuard | null>(null);
  const [pbcGuard, setPbcGuard] = useState<UnsavedChangesGuard | null>(null);
  const markChanged = useCallback(() => setChanged(true), []);

  const [installedPlugins, setInstalledPlugins] = useState<InstalledPreviewPlugin[]>([]);
  const [pluginUpdates, setPluginUpdates] = useState<PluginUpdateStatus[]>([]);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [error, setError] = useState<UiError | null>(null);
  const [notification, setNotification] = useState<string | null>(null);

  const [catalogQuery, setCatalogQuery] = useState("");
  const [catalogFilter, setCatalogFilter] = useState<CatalogFilter>("all");
  const [catalogCategory, setCatalogCategory] = useState<string>("all");
  const [allCategoryChips, setAllCategoryChips] = useState(false);
  const [selectedCatalogModule, setSelectedCatalogModule] = useState<VerifiedCatalogModule | null>(null);
  const [publicCatalog, setPublicCatalog] = useState<PublicCatalogueResponse | null>(null);
  const [publicLoading, setPublicLoading] = useState(false);
  const [publicError, setPublicError] = useState<string | null>(null);
  const [selectedPublicModule, setSelectedPublicModule] = useState<PublicCatalogueItem | null>(null);
  const [catalogSort, setCatalogSort] = useState<"stars" | "name" | "updated">("stars");
  const [communityDisplayLimit, setCommunityDisplayLimit] = useState<number>(24);

  const [githubUrl, setGithubUrl] = useState("");
  const [showUrlBar, setShowUrlBar] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const [cacheOpen, setCacheOpen] = useState(false);
  const [curatedPushed, setCuratedPushed] = useState<Record<string, string | null> | null>(null);
  const [cacheBytes, setCacheBytes] = useState<number | null>(null);

  const [analyzing, setAnalyzing] = useState(false);
  const [analysisError, setAnalysisError] = useState<string | null>(null);
  const [report, setReportState] = useState<CompatibilityReport | null>(null);
  const reportRef = useRef<CompatibilityReport | null>(null);
  const setReport = (r: CompatibilityReport | null) => {
    reportRef.current = r;
    setReportState(r);
  };

  const [toolchain, setToolchain] = useState<ToolchainStatus | null>(null);
  const [msvcInstalling, setMsvcInstalling] = useState(false);
  const [msvcResult, setMsvcResult] = useState<{ ready: boolean; restart_required: boolean; message: string } | null>(null);
  const [cpuProfile, setCpuProfile] = useState<BuildCpuProfile>("balanced");
  // Linux: modules are compiled with clang in the pinned builder image instead of MSVC.
  const clang = !!toolchain?.backend && toolchain.backend !== "msvc";
  const [imagePulling, setImagePulling] = useState(false);
  const [imageError, setImageError] = useState<string | null>(null);

  const [building, setBuilding] = useState(false);
  const [cancellingBuild, setCancellingBuild] = useState(false);
  const [buildingRepoUrl, setBuildingRepoUrl] = useState<string | null>(null);
  const [buildResult, setBuildResult] = useState<BuildResult | null>(null);
  const [buildLogs, setBuildLogs] = useState<string[]>([]);
  const [buildProgress, setBuildProgress] = useState<BuildProgressState | null>(null);

  const [installing, setInstalling] = useState(false);
  const [activeInstall, setActiveInstall] = useState<OperationProgressState | null>(null);
  const [activeUpdateProgress, setActiveUpdateProgress] = useState<OperationProgressState | null>(null);
  const [showSqlDialog, setShowSqlDialog] = useState(false);
  const [pendingRemove, setPendingRemove] = useState<{ id: string; name: string } | null>(null);
  const [actionInProgress, setActionInProgress] = useState<string | null>(null);

  useEffect(() => {
    const guards = [guard, racesGuard, pbcGuard].filter((item): item is UnsavedChangesGuard => item !== null);
    onRegisterGuard?.(
      guards.length
        ? {
            isDirty: () => guards.some((item) => item.isDirty()),
            save: async () => {
              for (const item of guards) if (item.isDirty() && !(await item.save())) return false;
              return true;
            },
            discard: () => guards.forEach((item) => item.discard()),
          }
        : null
    );
    return () => onRegisterGuard?.(null);
  }, [guard, racesGuard, pbcGuard, onRegisterGuard]);

  useEffect(() => {
    void api.previewGetBuildProfile().then(setCpuProfile).catch(() => {});
  }, []);

  useEffect(() => {
    if (activeTab !== "catalog" || curatedPushed !== null) return;
    const repos = [...new Set(VERIFIED_CATALOG.map((m) => normalizeUrlSlug(m.repo)))];
    void api.repoLastPush(repos).then(setCuratedPushed).catch(() => setCuratedPushed({}));
  }, [activeTab, curatedPushed]);

  useEffect(() => {
    if (menuOpen) {
      void api.buildCacheSummary(serverId).then((s) => setCacheBytes(s.total_bytes + s.sources_bytes)).catch(() => setCacheBytes(null));
    }
  }, [menuOpen, serverId]);

  const loadPublicCatalog = useCallback(async (forceRefresh = false) => {
    setPublicLoading(true);
    setPublicError(null);
    try {
      const res = await api.getPublicModuleCatalog(forceRefresh);
      setPublicCatalog(res);
    } catch (e) {
      setPublicError(e instanceof Error ? e.message : String(e));
    } finally {
      setPublicLoading(false);
    }
  }, []);

  useEffect(() => {
    if (activeTab === "catalog" && !publicCatalog && !publicLoading) {
      void loadPublicCatalog(false);
    }
  }, [activeTab, publicCatalog, publicLoading, loadPublicCatalog]);

  const loadToolchain = useCallback(async () => {
    try {
      setToolchain(await api.previewToolchainStatus(serverId));
    } catch {}
  }, [serverId]);

  const loadInstalledPlugins = useCallback(async () => {
    try {
      setInstalledPlugins(await api.previewListInstalledPlugins(serverId));
    } catch {}
  }, [serverId]);

  const loadRacesStatus = useCallback(async () => {
    try {
      setRacesPatchStatus(await api.customRacesStatus(serverId));
    } catch {}
    setRaceChars(await api.customRaceCharacters(serverId).catch(() => null));
  }, [serverId]);

  const load = useCallback(async () => {
    try {
      const mods = await api.modulesList(serverId);
      setModules(mods.filter((m) => !m.hidden));
      setParts(mods.filter((m) => m.part_of));
      await loadRacesStatus();
      await loadInstalledPlugins();
      await loadToolchain();
    } catch (e) {
      setError(asUiError(e));
    }
  }, [serverId, loadRacesStatus, loadInstalledPlugins, loadToolchain]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listen<CustomRacesProgress>("custom-races-progress", (e) => {
      setRacesProgress(e.payload);
    }).then((un) => {
      unlisten = un;
    });
    return () => {
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listen<ModuleOperationProgress>("module_operation_progress", (event) => {
      const p = event.payload;
      if (p.operation === "install") {
        setActiveInstall((prev) =>
          prev
            ? { ...prev, progress: p }
            : {
                moduleId: p.module_id,
                displayName: p.module_id,
                progress: p,
                startedAt: Date.now(),
                elapsedSeconds: 0,
              }
        );
      } else if (p.operation === "update") {
        setActiveUpdateProgress((prev) =>
          prev
            ? { ...prev, progress: p }
            : {
                moduleId: p.module_id,
                displayName: p.module_id,
                progress: p,
                startedAt: Date.now(),
                elapsedSeconds: 0,
              }
        );
      }
    }).then((un) => {
      unlisten = un;
    });
    return () => {
      unlisten?.();
    };
  }, []);

  const hasActiveInstall = Boolean(activeInstall);
  const hasActiveUpdate = Boolean(activeUpdateProgress);
  useEffect(() => {
    if (!hasActiveInstall && !hasActiveUpdate) return;
    const timer = setInterval(() => {
      const now = Date.now();
      if (hasActiveInstall) {
        setActiveInstall((prev) =>
          prev ? { ...prev, elapsedSeconds: Math.max(0, (now - prev.startedAt) / 1000) } : null
        );
      }
      if (hasActiveUpdate) {
        setActiveUpdateProgress((prev) =>
          prev ? { ...prev, elapsedSeconds: Math.max(0, (now - prev.startedAt) / 1000) } : null
        );
      }
    }, 200);
    return () => clearInterval(timer);
  }, [hasActiveInstall, hasActiveUpdate]);

  async function changeCpuProfile(profile: BuildCpuProfile) {
    setCpuProfile(profile);
    try {
      await api.previewSetBuildProfile(profile);
    } catch {}
  }

  async function checkPluginUpdates() {
    setCheckingUpdates(true);
    try {
      const res = await api.previewCheckPluginUpdates(serverId);
      setPluginUpdates(res);
      if (!res.some((u) => u.update_available)) {
        setNotification(t("mod.upToDate"));
      }
    } catch (e) {
      setError(asUiError(e));
    } finally {
      setCheckingUpdates(false);
    }
  }

  async function acknowledgeAndEnable(id: string, commitSha?: string | null) {
    setActionInProgress(`ack-${id}`);
    setError(null);
    try {
      await api.previewAcknowledgeAndEnable(serverId, id, commitSha);
      setChanged(true);
      await load();
      onChanged?.();
    } catch (e) {
      setError(asUiError(e));
    } finally {
      setActionInProgress(null);
    }
  }

  function installNotificationText(res: PreviewInstallResult) {
    const name = res.display_name || res.module_id;
    const applied = res.sql_files_applied ?? 0;
    const skipped = res.sql_files_skipped ?? 0;
    if (res.backup_id) {
      return t("mod.install.doneWithSqlBackup", { name, applied, skipped, backup: res.backup_id });
    }
    if (applied > 0 || skipped > 0) {
      return t("mod.install.doneWithSql", { name, applied, skipped });
    }
    return t("mod.install.doneSummary", { name });
  }

  async function updateModule(id: string) {
    setUpdatingModule(id);
    setUpdatedNote(null);
    setError(null);
    const modName = modules?.find((m) => m.id === id)?.name || id;
    setActiveUpdateProgress({
      moduleId: id,
      displayName: modName,
      progress: {
        module_id: id,
        operation: "update",
        stage: "FETCHING",
        progress_pct: 5,
        message: t("mod.update.working"),
      },
      startedAt: Date.now(),
      elapsedSeconds: 0,
    });
    try {
      const commit = await api.moduleUpdate(serverId, id);
      setUpdatedNote(t("mod.update.done", { id: modName, commit: commit.slice(0, 8) }));
      await load();
      onChanged?.();
    } catch (e) {
      setError(asUiError(e));
    } finally {
      setUpdatingModule(null);
      setActiveUpdateProgress(null);
    }
  }

  /** Adds one of the server's own modules (its plugin comes with the server) and switches it on. */
  async function installOfficialModule(id: string) {
    if (toggleLock.current || racesInstalling) return;
    toggleLock.current = true;
    setToggling(id);
    setError(null);
    try {
      await api.moduleSetEnabled(serverId, id, true);
      setChanged(true);
      await load();
      setOpenSettings(id);
      setActiveTab("installed");
      onChanged?.();
    } catch (e) {
      setError(asUiError(e));
      await load();
    } finally {
      toggleLock.current = false;
      setToggling(null);
    }
  }

  async function installCustomRacesPatch() {
    setError(null);
    const status = await api.customRacesStatus(serverId).catch(() => racesPatchStatus);
    setRacesPatchStatus(status ?? null);
    if (!status?.clientPath) {
      setNotification(null);
      setClientDialogReason(t("mod.races.linkClientFirst"));
      setClientDialogOpen(true);
      return;
    }

    if (modules?.some((m) => m.id === "custom-races" && m.installed)) {
      setOpenSettings("custom-races");
      setActiveTab("installed");
    }

    setRacesInstalling(true);
    try {
      await api.customRacesInstall(serverId);
      await loadRacesStatus();
      await load();
      setNotification(t("mod.races.patchInstalled"));
      onChanged?.();
    } catch (e) {
      setError(asUiError(e));
    } finally {
      setRacesInstalling(false);
      setRacesProgress(null);
    }
  }

  async function toggleOfficialModule(m: ModuleView) {
    if (toggleLock.current || racesInstalling) return;
    toggleLock.current = true;
    setToggling(m.id);
    setError(null);
    try {
      await api.moduleSetEnabled(serverId, m.id, !m.enabled);
      setChanged(true);
      await load();
      if (m.id === "custom-races") await loadRacesStatus();
      onChanged?.();
    } catch (e) {
      setError(asUiError(e));
      await load();
    } finally {
      toggleLock.current = false;
      setToggling(null);
    }
  }

  async function exportDiagnostics() {
    setActionInProgress("export-diag");
    try {
      const p = await api.previewExportDiagnostics(serverId);
      setNotification(t("mod.diagSaved", { path: p }));
    } catch (e) {
      setError(asUiError(e));
    } finally {
      setActionInProgress(null);
    }
  }

  async function runAnalysis(urlToAnalyze?: string) {
    const targetUrl = (urlToAnalyze || githubUrl).trim();
    if (!targetUrl) return;
    setGithubUrl(targetUrl);
    setAnalyzing(true);
    setAnalysisError(null);
    setReport(null);
    setBuildResult(null);
    try {
      setReport(await api.analyzeGithubModule(targetUrl, serverId));
    } catch (e) {
      setAnalysisError(formatErrorMessage(e, t));
    } finally {
      setAnalyzing(false);
    }
  }

  async function cancelActiveBuild() {
    setCancellingBuild(true);
    try {
      await api.previewCancelBuild();
    } catch {}
  }

  async function startControlledBuild(urlToBuildParam?: string) {
    const target = (urlToBuildParam || githubUrl || report?.repository_path || "").trim();
    if (!target) return;
    setBuilding(true);
    setCancellingBuild(false);
    setActiveTab("builds");
    setBuildLogs(["[CSM Controlled Build Engine] Initializing build environment..."]);
    setBuildProgress({
      step: "PREPARING",
      progress_pct: 10,
      message: t("mod.buildingBanner"),
      elapsedSeconds: 0,
    });

    const startTime = Date.now();
    const timer = setInterval(() => {
      const elapsed = (Date.now() - startTime) / 1000;
      setBuildProgress((prev) => (prev ? { ...prev, elapsedSeconds: elapsed } : null));
    }, 100);

    let unlisten: (() => void) | null = null;
    try {
      try {
        unlisten = await listen<BuildProgressEvent>("preview_build_progress", (event) => {
          const p = event.payload;
          setBuildProgress((prev) => ({
            step: p.step,
            progress_pct: p.progress_pct,
            message: p.message,
            elapsedSeconds: prev ? prev.elapsedSeconds : (Date.now() - startTime) / 1000,
            compiled_files: p.compiled_files ?? prev?.compiled_files,
            total_files: p.total_files ?? prev?.total_files,
            current_file: p.current_file ?? prev?.current_file,
          }));
          if (p.log_line) {
            setBuildLogs((logs) => [...logs, p.log_line!]);
          }
        });
      } catch {}

      const res = await api.previewBuildModule(serverId, target);
      setBuildResult(res);
      setBuildLogs(res.log_output);
      if (res.success) {
        const isOfficial = OFFICIAL_IDS.has(res.module_id);
        const sqlPlan = await api.previewPluginSqlPlan(serverId, res.module_id, res.version).catch(() => null);
        const hasSql = (sqlPlan?.files.length ?? 0) > 0 || (reportRef.current?.sql_files.length ?? 0) > 0;
        if (hasSql || !isOfficial) {
          setShowSqlDialog(true);
        } else {
          setInstalling(true);
          setActiveInstall({
            moduleId: res.module_id,
            displayName: res.display_name || res.module_id,
            progress: {
              module_id: res.module_id,
              operation: "install",
              stage: "INSTALLING",
              progress_pct: 20,
              message: t("mod.stage.INSTALLING"),
            },
            startedAt: Date.now(),
            elapsedSeconds: 0,
          });
          try {
            const installRes = await api.previewInstallModule(serverId, res.module_id, res.version, false, {
              acknowledgeRisk: true,
              sourceRepo: githubUrl.trim() || null,
              commitSha: res.source_commit ?? null,
            });
            if (!installRes.success) {
              setError(asUiError(installRes.message));
            } else {
              setNotification(installNotificationText(installRes));
              closeLinkPanel();
              await load();
              setActiveTab("installed");
              onChanged?.();
            }
          } finally {
            setInstalling(false);
            setActiveInstall(null);
          }
        }
      } else {
        setAnalysisError(t("mod.err.unknown"));
      }
    } catch (e) {
      const errText = formatErrorMessage(e, t);
      setAnalysisError(errText);
      setBuildLogs((prev) => [...prev, `[BUILD ERROR]: ${errText}`]);
    } finally {
      clearInterval(timer);
      unlisten?.();
      setBuilding(false);
      setCancellingBuild(false);
      setBuildingRepoUrl(null);
    }
  }

  async function handleBuildAndInstall(repoUrl: string) {
    const url = repoUrl.trim();
    if (!url) return;
    setGithubUrl(url);
    setBuildingRepoUrl(url);
    setActiveTab("builds");
    setBuilding(true);
    setAnalysisError(null);
    setBuildResult(null);
    setBuildLogs([`Target repository: ${url}`, "Inspecting repository..."]);
    setBuildProgress({
      step: "ANALYZING",
      progress_pct: 15,
      message: t("mod.analyze"),
      elapsedSeconds: 0,
    });
    try {
      const rep = await api.analyzeGithubModule(url, serverId);
      setReport(rep);
      await startControlledBuild(rep.repository_path);
    } catch (e) {
      const errText = formatErrorMessage(e, t);
      setAnalysisError(errText);
      setBuildLogs((prev) => [...prev, `[ANALYSIS ERROR]: ${errText}`]);
      setBuilding(false);
      setBuildingRepoUrl(null);
    }
  }

  function closeLinkPanel() {
    setReport(null);
    setBuildResult(null);
    setGithubUrl("");
    setAnalysisError(null);
    setShowUrlBar(false);
  }

  async function performInstall(opts: { applySql: boolean; createBackup: boolean; acknowledgeRisk: boolean }) {
    if (!buildResult) return;
    const modName = buildResult.display_name || buildResult.module_id;
    setShowSqlDialog(false);
    setInstalling(true);
    setError(null);
    setActiveTab("installed");
    setActiveInstall({
      moduleId: buildResult.module_id,
      displayName: modName,
      progress: {
        module_id: buildResult.module_id,
        operation: "install",
        stage: opts.applySql ? "BACKING_UP" : "INSTALLING",
        progress_pct: 5,
        message: opts.applySql ? t("mod.stage.BACKING_UP") : t("mod.stage.INSTALLING"),
      },
      startedAt: Date.now(),
      elapsedSeconds: 0,
    });
    try {
      const res = await api.previewInstallModule(serverId, buildResult.module_id, buildResult.version, opts.applySql, {
        createBackup: opts.createBackup,
        acknowledgeRisk: opts.acknowledgeRisk,
        sourceRepo: githubUrl.trim() || null,
        commitSha: buildResult.source_commit ?? null,
      });
      if (!res.success) {
        setError(asUiError(res.message));
        return;
      }
      setNotification(installNotificationText(res));
      closeLinkPanel();
      await load();
      setActiveTab("installed");
      onChanged?.();
    } catch (e) {
      setError(asUiError(e));
    } finally {
      setInstalling(false);
      setActiveInstall(null);
    }
  }

  async function confirmRemovePlugin() {
    if (!pendingRemove) return;
    const target = pendingRemove.id;
    setActionInProgress(`remove-${target}`);
    setError(null);
    try {
      const msg = await api.previewRemoveModule(serverId, target);
      setNotification(msg);
      setPendingRemove(null);
      await loadInstalledPlugins();
      await load();
      onChanged?.();
    } catch (e) {
      setError(asUiError(e));
    } finally {
      setActionInProgress(null);
    }
  }

  const isScalingInstalled = Boolean(
    modules?.some((m) => (m.id === "content-scaling" || m.id === "coa-content-scaling") && m.installed) ||
      installedPlugins.some((p) => p.id === "content-scaling" || p.id === "coa-content-scaling")
  );
  const installedModules = (modules?.filter((m) => m.installed) ?? []).filter((m) => {
    if (m.id === "tbc-content" || m.id === "wotlk-content") return isScalingInstalled;
    return m.id !== "dungeon-clear";
  });
  const missingModules = modules?.filter((m) => m.missing && m.compatibility !== "unsupported") ?? [];
  const dungeonClear = modules?.find((m) => m.id === "dungeon-clear" && m.installed && m.has_settings) ?? null;

  return (
    <div className="flex h-full max-w-6xl flex-col space-y-4 p-6">
      <div className="flex items-center justify-between gap-4">
        <h1 className="text-2xl font-semibold">{t("mod.pageTitle")}</h1>
        <div className="relative flex items-center gap-2">
          <Button size="sm" variant={showUrlBar ? "primary" : "ghost"} onClick={() => setShowUrlBar((v) => !v)} aria-expanded={showUrlBar} className="text-xs">
            {t("mod.addFromLink")}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            aria-label={t("mod.more")}
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onClick={() => setMenuOpen((v) => !v)}
            className="h-8 w-8 p-0"
          >
            <MoreHorizontal className="h-4 w-4" aria-hidden />
          </Button>
          {menuOpen && (
            <>
              <div className="fixed inset-0 z-10" onClick={() => setMenuOpen(false)} aria-hidden />
              <div role="menu" className="absolute right-0 top-9 z-20 w-56 rounded-md border border-line bg-card p-1 text-sm shadow-lg">
                {([
                  ["builds", Terminal, t("mod.tab.builds")],
                  ["toolchain", Shield, t("mod.tab.toolchain")],
                ] as const).map(([tab, Icon, label]) => (
                  <button
                    key={tab}
                    role="menuitem"
                    onClick={() => {
                      setActiveTab(tab);
                      setMenuOpen(false);
                    }}
                    className="flex w-full items-center gap-2 rounded px-2.5 py-1.5 text-left text-muted hover:bg-white/5 hover:text-ink"
                  >
                    <Icon className="h-4 w-4" aria-hidden /> {label}
                    {tab === "builds" && building && <Loader2 className="ml-auto h-3.5 w-3.5 animate-spin text-gold" aria-hidden />}
                  </button>
                ))}
                <button
                  role="menuitem"
                  onClick={() => {
                    setMenuOpen(false);
                    setCacheOpen(true);
                  }}
                  className="flex w-full items-center gap-2 rounded px-2.5 py-1.5 text-left text-muted hover:bg-white/5 hover:text-ink"
                >
                  <Database className="h-4 w-4" aria-hidden /> {t("mod.menu.cache")}
                  {cacheBytes !== null && <span className="ml-auto text-xs tabular-nums">{formatBytes(cacheBytes)}</span>}
                </button>
                <button
                  role="menuitem"
                  disabled={actionInProgress === "export-diag"}
                  onClick={() => {
                    setMenuOpen(false);
                    void exportDiagnostics();
                  }}
                  className="flex w-full items-center gap-2 rounded px-2.5 py-1.5 text-left text-muted hover:bg-white/5 hover:text-ink"
                >
                  <Download className="h-4 w-4" aria-hidden /> {t("mod.menu.exportDiag")}
                </button>
              </div>
            </>
          )}
        </div>
      </div>

      {notification && (
        <div className="flex items-center justify-between rounded border border-ok/30 bg-ok/10 p-3 text-xs text-ok">
          <span>✓ {notification}</span>
          <button onClick={() => setNotification(null)} className="text-muted hover:text-ink" aria-label={t("mod.close")}>
            <X className="h-4 w-4" aria-hidden />
          </button>
        </div>
      )}

      {error && (
        <div className="flex items-center justify-between rounded border border-bad/30 bg-bad/10 p-3 text-xs text-bad" role="alert">
          <span>⚠ {error.technical || (error.human ? human(error.human).message : t("mod.err.unknown"))}</span>
          <button onClick={() => setError(null)} className="text-muted hover:text-ink" aria-label={t("mod.close")}>
            <X className="h-4 w-4" aria-hidden />
          </button>
        </div>
      )}

      {updatedNote && <p role="status" className="rounded border border-ok/30 bg-ok/10 p-3 text-xs text-ok">{updatedNote}</p>}

      {cacheOpen && <BuildCacheDialog serverId={serverId} onClose={() => setCacheOpen(false)} />}

      {toolchain &&
        activeTab !== "toolchain" &&
        (() => {
          const missing = (clang
            ? [
                !toolchain.docker_ok && "Docker",
                !toolchain.sdk_available && "Plugin SDK",
              ]
            : [
                !toolchain.msvc_available && "MSVC",
                !toolchain.cmake_available && "CMake",
                !toolchain.ninja_available && "Ninja",
                !toolchain.sdk_available && "Plugin SDK",
              ]
          ).filter(Boolean) as string[];
          return missing.length > 0 ? (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-warn/30 bg-warn/5 px-3 py-2 text-xs" role="status">
              <span className="flex items-center gap-2 text-warn">
                <AlertTriangle className="h-4 w-4" aria-hidden />
                {t("mod.missingTools", { tools: missing.join(", ") })}
              </span>
              <Button size="sm" variant="ghost" className="h-7 text-xs" onClick={() => setActiveTab("toolchain")}>
                {t("mod.details")}
              </Button>
            </div>
          ) : null;
        })()}

      {(showUrlBar || report || analysisError || building) && (
        <Card className="border-line bg-card/60 p-3.5 shadow-sm">
          <div className="flex flex-col items-stretch gap-2 sm:flex-row sm:items-center">
            <input
              type="text"
              value={githubUrl}
              onChange={(e) => setGithubUrl(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && githubUrl.trim()) void runAnalysis();
              }}
              placeholder={t("mod.urlPlaceholder")}
              className="flex-1 rounded border border-line bg-bg px-3 py-1.5 text-xs text-ink placeholder:text-muted/60 focus:border-gold focus:outline-none"
            />
            <div className="flex items-center gap-2">
              <Button size="sm" variant="ghost" onClick={() => void runAnalysis()} disabled={analyzing || !githubUrl.trim()} className="h-8 px-3 text-xs">
                {analyzing ? <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden /> : <Search className="mr-1.5 h-3.5 w-3.5" aria-hidden />}
                {t("mod.analyze")}
              </Button>
              <Button
                size="sm"
                variant="primary"
                onClick={() => void handleBuildAndInstall(githubUrl)}
                disabled={building || analyzing || !githubUrl.trim()}
                className="h-8 px-3.5 text-xs font-medium"
              >
                {building ? <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden /> : <Hammer className="mr-1.5 h-3.5 w-3.5" aria-hidden />}
                {t("mod.buildAndInstall")}
              </Button>
            </div>
          </div>

          {report && (
            <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-line/60 pt-3 text-xs">
              <div className="flex items-center gap-2">
                <span className="font-semibold text-ink">{report.repository_name}</span>
                <span className="font-mono text-[11px] text-muted">@{report.commit.substring(0, 8)}</span>
                <span className="rounded border border-ok/30 bg-ok/10 px-2 py-0.5 font-mono text-[10px] uppercase text-ok">
                  {report.classification}
                </span>
                {report.sql_files.length > 0 && (
                  <span className="rounded bg-black/40 px-1.5 py-0.5 font-mono text-[10px] text-muted">{report.sql_files.length} SQL</span>
                )}
              </div>
              <div className="flex items-center gap-2">
                <Button size="sm" variant="primary" onClick={() => void startControlledBuild()} disabled={building} className="h-7 px-2.5 text-xs">
                  {t("mod.buildBtn")}
                </Button>
                {buildResult?.success && (
                  <Button size="sm" variant="primary" onClick={() => setShowSqlDialog(true)} disabled={installing} className="h-7 bg-ok px-2.5 text-xs hover:bg-ok/90">
                    {t("mod.installBtn")}
                  </Button>
                )}
                <button onClick={() => setReport(null)} className="ml-1 text-muted hover:text-ink" aria-label={t("mod.close")}>
                  <X className="h-4 w-4" aria-hidden />
                </button>
              </div>
            </div>
          )}

          {analysisError && (
            <div className="mt-2 flex items-center justify-between text-xs text-bad">
              <span>⚠ {analysisError}</span>
              <button onClick={() => setAnalysisError(null)} className="text-muted hover:text-ink" aria-label={t("mod.close")}>
                <X className="h-3.5 w-3.5" aria-hidden />
              </button>
            </div>
          )}
        </Card>
      )}

      <div className="flex flex-wrap items-end gap-1 border-b border-line" role="tablist">
        {([
          ["installed", t("mod.tab.installed"), installedModules.length],
          ["catalog", t("mod.tab.catalog"), publicCatalog ? (publicCatalog.items?.length ?? 0) + VERIFIED_CATALOG.length : null],
        ] as const).map(([tab, label, count]) => (
          <button
            key={tab}
            role="tab"
            aria-selected={activeTab === tab}
            onClick={() => setActiveTab(tab)}
            className={cn(
              "-mb-px cursor-pointer border-b-2 px-3 py-2 text-sm",
              activeTab === tab ? "border-gold text-ink" : "border-transparent text-muted hover:text-ink"
            )}
          >
            {label}
            {count !== null && count > 0 && <span className="ml-1.5 text-xs tabular-nums text-muted">{count}</span>}
          </button>
        ))}
        {(activeTab === "builds" || activeTab === "toolchain") && (
          <span className="-mb-px border-b-2 border-gold px-3 py-2 text-sm text-ink">
            {activeTab === "builds" ? t("mod.tab.builds") : t("mod.tab.toolchain")}
          </span>
        )}
      </div>

      {building && buildProgress && activeTab !== "builds" && (
        <div
          onClick={() => setActiveTab("builds")}
          className="flex cursor-pointer items-center justify-between rounded-lg border border-gold/40 bg-gold/10 p-3 shadow transition-colors hover:bg-gold/15"
        >
          <div className="flex min-w-0 items-center gap-3">
            <Loader2 className="h-4 w-4 shrink-0 animate-spin text-gold" aria-hidden />
            <div className="flex min-w-0 flex-wrap items-center gap-2 text-xs">
              <span className="font-semibold uppercase tracking-wider text-gold">{t("mod.buildingBanner")}</span>
              <span className="text-ink">{stageLabel(buildProgress.step, t)}</span>
              {buildProgress.compiled_files != null && buildProgress.total_files != null && (
                <span className="font-mono text-zinc-300">
                  ({t("mod.build.filesProgress", { done: buildProgress.compiled_files, total: buildProgress.total_files })})
                </span>
              )}
              <span className="truncate text-muted">— {buildProgress.current_file || buildProgress.message}</span>
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-3">
            <span className="font-mono text-xs font-bold text-gold">{buildProgress.progress_pct}%</span>
            <span className="font-mono text-[11px] text-zinc-400">({buildProgress.elapsedSeconds.toFixed(1)}s)</span>
          </div>
        </div>
      )}

      {activeInstall && activeTab !== "installed" && (
        <div
          onClick={() => setActiveTab("installed")}
          className="space-y-2 rounded-lg border border-gold/40 bg-gold/10 p-3 shadow cursor-pointer transition-colors hover:bg-gold/15"
        >
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
            <div className="flex min-w-0 items-center gap-2">
              <Loader2 className="h-4 w-4 shrink-0 animate-spin text-gold" aria-hidden />
              <span className="font-semibold text-gold">{t("mod.install.inProgressTitle", { name: activeInstall.displayName })}</span>
              <span className="text-ink">— {stageLabel(activeInstall.progress.stage, t)}</span>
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
          <div className="h-1.5 w-full overflow-hidden rounded-full bg-black/50">
            <div
              className="h-full bg-gradient-to-r from-amber-500 via-yellow-400 to-amber-300 transition-all duration-300"
              style={{ width: `${Math.max(5, Math.min(100, activeInstall.progress.progress_pct))}%` }}
            />
          </div>
          <p className="text-[11px] text-muted">{t("mod.install.willAppearHint")}</p>
        </div>
      )}

      {activeUpdateProgress && activeTab !== "installed" && (
        <div
          onClick={() => setActiveTab("installed")}
          className="flex cursor-pointer items-center justify-between rounded-lg border border-gold/40 bg-gold/10 p-3 shadow transition-colors hover:bg-gold/15"
        >
          <div className="flex min-w-0 items-center gap-2 text-xs">
            <Loader2 className="h-4 w-4 shrink-0 animate-spin text-gold" aria-hidden />
            <span className="font-semibold text-gold">
              {t("mod.update.inProgressBanner", { id: activeUpdateProgress.displayName })}
            </span>
            <span className="text-ink">— {stageLabel(activeUpdateProgress.progress.stage, t)}</span>
            {activeUpdateProgress.progress.detail && (
              <span className="truncate font-mono text-[11px] text-muted">{activeUpdateProgress.progress.detail}</span>
            )}
          </div>
          <div className="flex shrink-0 items-center gap-2 font-mono text-xs">
            <span className="font-bold text-gold">{activeUpdateProgress.progress.progress_pct}%</span>
            <span className="text-zinc-400">({activeUpdateProgress.elapsedSeconds.toFixed(1)}s)</span>
          </div>
        </div>
      )}

      {racesInstalling && (
        <div className="space-y-2 rounded-lg border border-gold/40 bg-gold/10 p-3 shadow">
          <div className="flex items-center justify-between gap-2 text-xs">
            <span className="flex min-w-0 items-center gap-2 font-medium text-ink">
              <Loader2 className="h-4 w-4 shrink-0 animate-spin text-gold" aria-hidden />
              <span className="font-semibold text-gold">{t("mod.races.installingBanner")}</span>
              {racesProgress?.step && <span className="truncate text-muted">— {racesProgress.step}</span>}
            </span>
            <span className="shrink-0 font-mono text-xs font-bold text-gold">
              {racesProgress ? `${Math.round(racesProgress.percent * 100)}%` : "…"}
            </span>
          </div>
          <div className="h-1.5 w-full overflow-hidden rounded-full bg-black/50">
            <div
              className="h-full bg-gradient-to-r from-amber-500 via-yellow-400 to-amber-300 transition-all duration-300"
              style={{ width: `${racesProgress ? Math.max(5, Math.round(racesProgress.percent * 100)) : 8}%` }}
            />
          </div>
        </div>
      )}

      {activeTab === "installed" && missingModules.map((m) => (
        <div key={m.id} role="alert" className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-warn/40 bg-warn/10 px-3 py-2 text-xs">
          <span>{t("mod.missing", { name: m.name })}</span>
          <Button size="sm" variant="primary" disabled={toggling !== null} onClick={() => void installOfficialModule(m.id)} className="h-7 px-3 text-xs">
            {toggling === m.id && <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />}
            {toggling === m.id ? t("mod.installing") : t("mod.install")}
          </Button>
        </div>
      ))}

      {activeTab === "installed" && (
        <InstalledModulesTab
          serverId={serverId}
          clang={clang}
          modules={modules}
          installedModules={installedModules}
          parts={parts}
          dungeonClear={dungeonClear}
          installedPlugins={installedPlugins}
          pluginUpdates={pluginUpdates}
          checkingUpdates={checkingUpdates}
          changed={changed}
          openSettings={openSettings}
          setOpenSettings={setOpenSettings}
          toggling={toggling}
          updatingModule={updatingModule}
          activeInstall={activeInstall}
          activeUpdateProgress={activeUpdateProgress}
          onCancelUpdate={() => void cancelActiveBuild()}
          racesInstalling={racesInstalling}
          racesPatchStatus={racesPatchStatus}
          racesProgress={racesProgress}
          raceChars={raceChars}
          purging={purging}
          purged={purged}
          actionInProgress={actionInProgress}
          errorPresent={Boolean(error)}
          onToggleModule={(m) => void toggleOfficialModule(m)}
          onUpdateModule={(id) => void updateModule(id)}
          onCheckPluginUpdates={() => void checkPluginUpdates()}
          onAcknowledgeAndEnable={(id, commit) => void acknowledgeAndEnable(id, commit)}
          onRequestRemove={(id, name) => setPendingRemove({ id, name })}
          onInstallClientPatch={() => void installCustomRacesPatch()}
          onUninstallClientPatch={() => void (async () => {
            setRacesInstalling(true); setError(null);
            try { await api.customRacesUninstall(serverId); await loadRacesStatus(); onChanged?.(); }
            catch (e) { setError(asUiError(e)); }
            finally { setRacesInstalling(false); }
          })()}
          onLinkClient={() => {
            setClientDialogReason(null);
            setClientDialogOpen(true);
          }}
          onPurgeBots={() => void (async () => {
            setPurging(true); setError(null);
            try { setPurged(await api.purgeCustomRaceBots(serverId)); await loadRacesStatus(); }
            catch (e) { setError(asUiError(e)); }
            finally { setPurging(false); }
          })()}
          onOpenCatalog={() => setActiveTab("catalog")}
          onSaved={markChanged}
          setGuard={setGuard}
          setPbcGuard={setPbcGuard}
          setRacesGuard={setRacesGuard}
        />
      )}

      {activeTab === "catalog" && (
        <CatalogTab
          modules={modules}
          installedPlugins={installedPlugins}
          isScalingInstalled={isScalingInstalled}
          publicCatalog={publicCatalog}
          publicLoading={publicLoading}
          publicError={publicError}
          curatedPushed={curatedPushed}
          building={building}
          installing={installing}
          racesPatchStatus={racesPatchStatus}
          racesInstalling={racesInstalling}
          buildingRepoUrl={buildingRepoUrl}
          catalogQuery={catalogQuery}
          setCatalogQuery={setCatalogQuery}
          catalogFilter={catalogFilter}
          setCatalogFilter={setCatalogFilter}
          catalogCategory={catalogCategory}
          setCatalogCategory={setCatalogCategory}
          allCategoryChips={allCategoryChips}
          setAllCategoryChips={setAllCategoryChips}
          catalogSort={catalogSort}
          setCatalogSort={setCatalogSort}
          communityDisplayLimit={communityDisplayLimit}
          setCommunityDisplayLimit={setCommunityDisplayLimit}
          selectedCatalogModule={selectedCatalogModule}
          setSelectedCatalogModule={setSelectedCatalogModule}
          selectedPublicModule={selectedPublicModule}
          setSelectedPublicModule={setSelectedPublicModule}
          onLoadCatalog={(f) => void loadPublicCatalog(f)}
          toggling={toggling}
          onEnableOfficial={(id) => void installOfficialModule(id)}
          onInstallCustomRacesPatch={() => void installCustomRacesPatch()}
          onBuildModule={(url) => void handleBuildAndInstall(url)}
          onOpenSettingsTab={(id) => {
            if (id) setOpenSettings(id);
            setActiveTab("installed");
          }}
        />
      )}

      {activeTab === "builds" && (
        <BuildConsoleTab
          clang={clang}
          building={building}
          cancelling={cancellingBuild}
          buildProgress={buildProgress}
          buildResult={buildResult}
          buildLogs={buildLogs}
          installing={installing}
          activeInstall={activeInstall}
          cpuProfile={cpuProfile}
          onChangeCpuProfile={(p) => void changeCpuProfile(p)}
          onCancelBuild={() => void cancelActiveBuild()}
          onInstallClick={() => setShowSqlDialog(true)}
        />
      )}

      {activeTab === "toolchain" && toolchain && (
        <ToolchainTab
          serverId={serverId}
          toolchain={toolchain}
          clang={clang}
          imagePulling={imagePulling}
          imageError={imageError}
          onPullImage={async () => {
            setImagePulling(true);
            setImageError(null);
            try {
              setToolchain(await api.previewPullBuilderImage(serverId));
            } catch (e) {
              setImageError(asUiError(e).technical);
            } finally {
              setImagePulling(false);
            }
          }}
          cpuProfile={cpuProfile}
          onChangeCpuProfile={(p) => void changeCpuProfile(p)}
          msvcInstalling={msvcInstalling}
          setMsvcInstalling={setMsvcInstalling}
          msvcResult={msvcResult}
          setMsvcResult={setMsvcResult}
          setToolchain={setToolchain}
        />
      )}

      {showSqlDialog && buildResult && (
        <SqlReviewModal
          serverId={serverId}
          moduleId={buildResult.module_id}
          version={buildResult.version}
          isOfficial={OFFICIAL_IDS.has(buildResult.module_id)}
          report={report}
          busy={installing}
          onCancel={() => setShowSqlDialog(false)}
          onConfirm={(opts) => void performInstall(opts)}
        />
      )}

      {pendingRemove && (
        <RemovePluginModal
          moduleName={pendingRemove.name}
          busy={actionInProgress === `remove-${pendingRemove.id}`}
          onCancel={() => setPendingRemove(null)}
          onConfirm={() => void confirmRemovePlugin()}
        />
      )}

      {clientDialogOpen && (
        <ClientDialog
          serverId={serverId}
          onClose={() => {
            setClientDialogOpen(false);
            void (async () => {
              const next = await api.customRacesStatus(serverId).catch(() => null);
              setRacesPatchStatus(next);
              if (!next?.clientPath && clientDialogReason) {
                setError(asUiError(clientDialogReason));
              }
              setClientDialogReason(null);
            })();
          }}
          onChanged={() => {
            void (async () => {
              const next = await api.customRacesStatus(serverId).catch(() => null);
              setRacesPatchStatus(next);
              await load();
              onChanged?.();
              if (next?.clientPath) {
                setClientDialogReason(null);
                setNotification(t("mod.races.clientLinkedReady"));
                setOpenSettings("custom-races");
                setActiveTab("installed");
              }
            })();
          }}
        />
      )}
    </div>
  );
}
