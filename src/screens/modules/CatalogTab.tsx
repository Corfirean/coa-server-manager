import {
  AlertTriangle,
  CheckCircle2,
  ExternalLink,
  GitFork,
  Hammer,
  Loader2,
  RefreshCw,
  Search,
  Star,
  X,
} from "lucide-react";
import { api, type CustomRacesClientStatus, type InstalledPreviewPlugin, type ModuleView, type PublicCatalogueItem, type PublicCatalogueResponse } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";
import { useI18n, type Key } from "@/i18n";
import {
  CoaStatusBadge,
  GithubMark,
  VERIFIED_CATALOG,
  curatedCategory,
  formatDate,
  isStale,
  normalizeUrlSlug,
  timeAgo,
  type CatalogFilter,
  type VerifiedCatalogModule,
} from "./types";

const EXCLUDED_COMMUNITY_SLUGS = new Set([
  "mod-playerbots/mod-playerbots",
  "azerothcore/mod-playerbots",
  "jrad7/mod-dungeon-clear",
  "nathanhandley/mod-ah-bot-plus",
  "azerothcore/mod-ahbot",
]);

const verifiedRepoSlugs = new Set(VERIFIED_CATALOG.map((m) => normalizeUrlSlug(m.repo)));

function sweepBadge(compat: string | undefined): { key: Key; tone: string } | null {
  switch (compat) {
    case "buildable":
      return { key: "mod.cat.sweep.buildable", tone: "border-ok/30 bg-ok/10 text-ok" };
    case "needs_squid":
      return { key: "mod.cat.sweep.needs_squid", tone: "border-sky-400/30 bg-sky-400/10 text-sky-300" };
    case "needs_openssl":
      return { key: "mod.cat.sweep.needs_openssl", tone: "border-sky-400/30 bg-sky-400/10 text-sky-300" };
    case "needs_json":
      return { key: "mod.cat.sweep.needs_json", tone: "border-sky-400/30 bg-sky-400/10 text-sky-300" };
    case "legacy_api":
      return { key: "mod.cat.sweep.legacy_api", tone: "border-warn/30 bg-warn/10 text-warn" };
    case "compile_error":
      return { key: "mod.cat.sweep.compile_error", tone: "border-warn/30 bg-warn/10 text-warn" };
    case "missing_exports":
      return { key: "mod.cat.sweep.missing_exports", tone: "border-warn/30 bg-warn/10 text-warn" };
    case "needs_data_export":
      return { key: "mod.cat.sweep.needs_data_export", tone: "border-warn/30 bg-warn/10 text-warn" };
    case "not_a_plugin":
      return { key: "mod.cat.sweep.not_a_plugin", tone: "border-white/10 bg-white/5 text-muted" };
    case "path_too_long":
      return { key: "mod.cat.sweep.path_too_long", tone: "border-warn/30 bg-warn/10 text-warn" };
    default:
      return null;
  }
}

export function CatalogTab({
  modules,
  installedPlugins,
  isScalingInstalled,
  publicCatalog,
  publicLoading,
  publicError,
  curatedPushed,
  building,
  installing,
  racesPatchStatus,
  racesInstalling,
  buildingRepoUrl,
  catalogQuery,
  setCatalogQuery,
  catalogFilter,
  setCatalogFilter,
  catalogCategory,
  setCatalogCategory,
  allCategoryChips,
  setAllCategoryChips,
  catalogSort,
  setCatalogSort,
  communityDisplayLimit,
  setCommunityDisplayLimit,
  selectedCatalogModule,
  setSelectedCatalogModule,
  selectedPublicModule,
  setSelectedPublicModule,
  onLoadCatalog,
  toggling,
  onEnableOfficial,
  onInstallCustomRacesPatch,
  onBuildModule,
  onOpenSettingsTab,
}: {
  modules: ModuleView[] | null;
  installedPlugins: InstalledPreviewPlugin[];
  isScalingInstalled: boolean;
  publicCatalog: PublicCatalogueResponse | null;
  publicLoading: boolean;
  publicError: string | null;
  curatedPushed: Record<string, string | null> | null;
  building: boolean;
  installing: boolean;
  racesPatchStatus: CustomRacesClientStatus | null;
  racesInstalling: boolean;
  buildingRepoUrl: string | null;
  catalogQuery: string;
  setCatalogQuery: (q: string) => void;
  catalogFilter: CatalogFilter;
  setCatalogFilter: (f: CatalogFilter) => void;
  catalogCategory: string;
  setCatalogCategory: (c: string) => void;
  allCategoryChips: boolean;
  setAllCategoryChips: (fn: (prev: boolean) => boolean) => void;
  catalogSort: "stars" | "name" | "updated";
  setCatalogSort: (s: "stars" | "name" | "updated") => void;
  communityDisplayLimit: number;
  setCommunityDisplayLimit: (fn: (prev: number) => number) => void;
  selectedCatalogModule: VerifiedCatalogModule | null;
  setSelectedCatalogModule: (m: VerifiedCatalogModule | null) => void;
  selectedPublicModule: PublicCatalogueItem | null;
  setSelectedPublicModule: (m: PublicCatalogueItem | null) => void;
  onLoadCatalog: (forceRefresh: boolean) => void;
  toggling: string | null;
  onEnableOfficial: (id: string) => void;
  onInstallCustomRacesPatch: () => void;
  onBuildModule: (repoUrl: string) => void;
  onOpenSettingsTab: (id?: string) => void;
}) {
  const { t, locale } = useI18n();
  const useRuCopy = locale === "ru";

  const searchedVerifiedCatalog = VERIFIED_CATALOG.filter((item) => {
    if (!catalogQuery.trim()) return true;
    const q = catalogQuery.toLowerCase();
    return (
      item.name.toLowerCase().includes(q) ||
      item.id.toLowerCase().includes(q) ||
      item.description.ru.toLowerCase().includes(q) ||
      item.description.en.toLowerCase().includes(q)
    );
  });

  const searchedCommunityCatalog = (publicCatalog?.items ?? [])
    .filter((item) => {
      const slug = (item.full_name || item.name || "").toLowerCase();
      const urlSlug = normalizeUrlSlug(item.html_url);
      if (
        verifiedRepoSlugs.has(slug) ||
        verifiedRepoSlugs.has(urlSlug) ||
        EXCLUDED_COMMUNITY_SLUGS.has(slug) ||
        EXCLUDED_COMMUNITY_SLUGS.has(urlSlug) ||
        item.name.toLowerCase() === "mod-playerbots" ||
        item.name.toLowerCase() === "mod-dungeon-clear"
      ) {
        return false;
      }
      if (!catalogQuery.trim()) return true;
      const q = catalogQuery.toLowerCase();
      return (
        (item.name || "").toLowerCase().includes(q) ||
        (item.full_name || "").toLowerCase().includes(q) ||
        (item.owner || "").toLowerCase().includes(q) ||
        (item.description || "").toLowerCase().includes(q) ||
        (item.topics || []).some((tp) => (tp || "").toLowerCase().includes(q))
      );
    })
    .sort((a, b) => {
      if (catalogSort === "stars") return (b.stars || 0) - (a.stars || 0);
      if (catalogSort === "updated") return (b.pushed_at || "").localeCompare(a.pushed_at || "");
      return (a.name || "").localeCompare(b.name || "");
    });

  type CatalogGroup = "verified" | "community" | "incompatible";
  const communityGroup = (status: string | undefined): CatalogGroup =>
    status === "Incompatible" || status === "Blocked" ? "incompatible" : "community";
  const inCategory = (code: string) => catalogCategory === "all" || code === catalogCategory;
  const isReadyItem = (item: PublicCatalogueItem) =>
    item.coa_status !== "Blocked" && (item.build_compat === "buildable" || item.coa_status === "Recommended" || item.coa_status === "Verified");

  const inFilter = (group: CatalogGroup, publicItem?: PublicCatalogueItem) => {
    if (catalogFilter === "all") return true;
    if (catalogFilter === "ready") {
      return publicItem ? isReadyItem(publicItem) : group === "verified";
    }
    return group === catalogFilter;
  };

  const catalogCounts = {
    verified: searchedVerifiedCatalog.filter((i) => inCategory(curatedCategory(i.id))).length,
    community: searchedCommunityCatalog.filter((i) => communityGroup(i.coa_status) === "community" && inCategory(i.category ?? "other")).length,
    incompatible: searchedCommunityCatalog.filter((i) => communityGroup(i.coa_status) === "incompatible" && inCategory(i.category ?? "other")).length,
    ready:
      searchedVerifiedCatalog.filter((i) => i.canInstall && inCategory(curatedCategory(i.id))).length +
      searchedCommunityCatalog.filter((i) => isReadyItem(i) && inCategory(i.category ?? "other")).length,
    all: 0,
  };
  catalogCounts.all = catalogCounts.verified + catalogCounts.community + catalogCounts.incompatible;

  const categoryCounts = new Map<string, number>();
  for (const i of searchedVerifiedCatalog) {
    if (catalogFilter !== "all" && catalogFilter !== "verified" && !(catalogFilter === "ready" && i.canInstall)) {
      continue;
    }
    const c = curatedCategory(i.id);
    categoryCounts.set(c, (categoryCounts.get(c) ?? 0) + 1);
  }
  for (const i of searchedCommunityCatalog) {
    if (!inFilter(communityGroup(i.coa_status), i)) continue;
    const c = i.category ?? "other";
    categoryCounts.set(c, (categoryCounts.get(c) ?? 0) + 1);
  }

  const catalogCategories = (publicCatalog?.categories ?? []).filter(
    (c) => (categoryCounts.get(c.code) ?? 0) > 0 || c.code === catalogCategory
  );

  const filteredVerifiedCatalog = searchedVerifiedCatalog.filter(
    (i) => (catalogFilter === "all" || catalogFilter === "verified" || (catalogFilter === "ready" && i.canInstall)) && inCategory(curatedCategory(i.id))
  );
  const filteredCommunityCatalog = searchedCommunityCatalog.filter(
    (i) => catalogFilter !== "verified" && inFilter(communityGroup(i.coa_status), i) && inCategory(i.category ?? "other")
  );

  function checkModuleInstalled(repoOrId: string, name: string) {
    const slug = normalizeUrlSlug(repoOrId);
    const shortName = slug.split("/").pop() || slug;

    const plug = installedPlugins.find((p) => {
      const pId = p.id.toLowerCase();
      const pName = p.name.toLowerCase();
      return pId === slug || pId === shortName || pName === name.toLowerCase() || pName === shortName;
    });
    if (plug) return { installed: true, enabled: plug.enabled, version: plug.version };

    const mod = modules?.find((m) => {
      const mId = m.id.toLowerCase();
      const mName = m.name.toLowerCase();
      return mId === slug || mId === shortName || mName === name.toLowerCase() || mName === shortName;
    });
    if (mod && mod.installed) return { installed: true, enabled: mod.enabled };

    return { installed: false, enabled: false };
  }

  return (
    <div className="space-y-5">
      {publicCatalog?.is_offline && (
        <div className="flex items-center justify-between rounded border border-warn/30 bg-warn/5 px-3 py-2 text-xs text-warn">
          <span className="flex items-center gap-2">
            <AlertTriangle className="h-4 w-4 shrink-0" aria-hidden />
            {t("mod.cat.offline", { date: formatDate(publicCatalog.cached_at) })}
          </span>
          <Button size="sm" variant="ghost" onClick={() => onLoadCatalog(true)} disabled={publicLoading} className="h-6 text-xs">
            {t("mod.cat.retry")}
          </Button>
        </div>
      )}

      {publicError && (
        <div className="flex items-center justify-between rounded border border-bad/40 bg-bad/10 px-3 py-2 text-xs text-bad">
          <span>{publicError}</span>
          <Button size="sm" variant="ghost" onClick={() => onLoadCatalog(true)} disabled={publicLoading} className="h-6 text-xs">
            {t("mod.cat.retry")}
          </Button>
        </div>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <div className="relative min-w-[220px] flex-1">
          <Search className="pointer-events-none absolute left-3 top-2.5 h-3.5 w-3.5 text-muted" aria-hidden />
          <input
            type="text"
            value={catalogQuery}
            onChange={(e) => setCatalogQuery(e.target.value)}
            placeholder={t("mod.cat.searchPlaceholder")}
            aria-label={t("mod.cat.searchLabel")}
            className="selectable w-full rounded-md border border-line bg-bg py-2 pl-8 pr-3 text-sm text-ink placeholder:text-muted/60 focus:border-gold focus:outline-none"
          />
        </div>

        <select
          value={catalogFilter}
          onChange={(e) => setCatalogFilter(e.target.value as CatalogFilter)}
          aria-label={t("mod.cat.filterLabel")}
          className="rounded-md border border-line bg-bg px-2.5 py-2 text-xs text-ink focus:border-gold focus:outline-none"
        >
          <option value="all">{t("mod.cat.filterAll", { n: catalogCounts.all })}</option>
          <option value="ready">{t("mod.cat.filterReady", { n: catalogCounts.ready })}</option>
          <option value="verified">{t("mod.cat.filterVerified", { n: catalogCounts.verified })}</option>
          <option value="community">{t("mod.cat.filterCommunity", { n: catalogCounts.community })}</option>
          <option value="incompatible">{t("mod.cat.filterIncompatible", { n: catalogCounts.incompatible })}</option>
        </select>

        <select
          value={catalogSort}
          onChange={(e) => setCatalogSort(e.target.value as "stars" | "name" | "updated")}
          aria-label={t("mod.cat.sortLabel")}
          className="rounded-md border border-line bg-bg px-2.5 py-2 text-xs text-ink focus:border-gold focus:outline-none"
        >
          <option value="stars">{t("mod.cat.sortStars")}</option>
          <option value="updated">{t("mod.cat.sortUpdated")}</option>
          <option value="name">{t("mod.cat.sortName")}</option>
        </select>

        <Button
          size="sm"
          variant="ghost"
          onClick={() => onLoadCatalog(true)}
          disabled={publicLoading}
          aria-label={t("mod.cat.refresh")}
          title={t("mod.cat.refresh")}
          className="h-8 w-8 p-0"
        >
          <RefreshCw className={cn("h-3.5 w-3.5", publicLoading && "animate-spin text-gold")} aria-hidden />
        </Button>
      </div>

      {catalogCategories.length > 0 && (
        <div className="flex flex-wrap items-center gap-1.5 text-xs" role="radiogroup" aria-label={t("mod.cat.categoryLabel")}>
          {[{ code: "all", ru: t("mod.cat.all"), en: t("mod.cat.all") }, ...catalogCategories]
            .filter((c, index) => allCategoryChips || index <= 8 || c.code === catalogCategory)
            .map((c) => {
              const on = catalogCategory === c.code;
              const count = c.code === "all" ? catalogCounts.all : (categoryCounts.get(c.code) ?? 0);
              return (
                <button
                  key={c.code}
                  role="radio"
                  aria-checked={on}
                  onClick={() => setCatalogCategory(c.code)}
                  className={cn(
                    "rounded-full border px-2.5 py-1 transition-colors",
                    on ? "border-gold/50 bg-gold/15 text-gold" : "border-line text-muted hover:text-ink"
                  )}
                >
                  {c.code === "all" ? t("mod.cat.all") : useRuCopy ? c.ru : c.en}
                  {c.code !== "all" && <span className="ml-1 tabular-nums opacity-70">{count}</span>}
                </button>
              );
            })}
          {catalogCategories.length > 8 && (
            <button onClick={() => setAllCategoryChips((v) => !v)} className="px-1.5 py-1 text-muted underline-offset-2 hover:text-ink hover:underline">
              {allCategoryChips ? t("mod.cat.fewer") : t("mod.cat.more", { n: catalogCategories.length - 8 })}
            </button>
          )}
        </div>
      )}

      {publicLoading && !publicCatalog && (
        <div className="flex items-center gap-2 p-4 text-xs text-muted">
          <Loader2 className="h-4 w-4 animate-spin text-gold" aria-hidden />
          {t("mod.cat.loading")}
        </div>
      )}

      <div className="divide-y divide-line rounded-lg border border-line">
        {filteredVerifiedCatalog.length + filteredCommunityCatalog.length === 0 && !publicLoading && (
          <p className="p-6 text-center text-xs text-muted">{t("mod.cat.none")}</p>
        )}

        {filteredVerifiedCatalog.map((item) => {
          const matchedModule = modules?.find(
            (m) => m.id === item.id || m.id === `coa-${item.id}` || m.id === `mod-coa-${item.id}` || m.name.toLowerCase() === item.name.toLowerCase()
          );
          const matchedPlugin = installedPlugins.find(
            (p) => p.id === item.id || p.id === `coa-${item.id}` || p.name.toLowerCase() === item.name.toLowerCase()
          );
          const isInstalled = Boolean(matchedModule?.installed || matchedPlugin);
          const racesPatchInstalled = racesPatchStatus?.state === "enabled" || racesPatchStatus?.state === "disabled";
          const showAsInstalled = item.id === "custom-races" ? isInstalled && racesPatchInstalled : isInstalled;
          const isEnabled = Boolean(matchedModule?.enabled ?? matchedPlugin?.enabled ?? false);
          const cat = (publicCatalog?.categories ?? []).find((c) => c.code === curatedCategory(item.id));
          const pushed = curatedPushed?.[normalizeUrlSlug(item.repo)] ?? null;

          return (
            <div key={item.id} className="grid grid-cols-[minmax(0,1fr)_128px] items-center gap-3 px-3 py-2.5 sm:grid-cols-[minmax(0,1fr)_176px_92px_60px_128px]">
              <button onClick={() => setSelectedCatalogModule(item)} className="min-w-0 text-left">
                <span className="flex items-center gap-2">
                  <span className="truncate text-sm font-medium text-ink">{item.name}</span>
                  <span className="shrink-0 rounded border border-gold/40 bg-gold/10 px-1.5 text-[10px] font-semibold text-gold">CoA</span>
                </span>
                <span className="block truncate text-xs text-muted">{useRuCopy ? item.description.ru : item.description.en}</span>
              </button>
              <span className="hidden truncate text-xs text-muted sm:block">{cat ? (useRuCopy ? cat.ru : cat.en) : ""}</span>
              <span
                className={cn("hidden text-xs tabular-nums sm:block", isStale(pushed) ? "text-muted/50" : "text-muted")}
                title={pushed ? t("mod.cat.lastCommit", { date: formatDate(pushed) }) : undefined}
              >
                {curatedPushed === null ? "…" : timeAgo(pushed, t)}
              </span>
              <span className="hidden text-xs text-muted sm:block" />
              <div className="flex justify-end">
                {showAsInstalled ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => onOpenSettingsTab(matchedModule?.id)}
                    className="h-7 px-2.5 text-xs text-ok"
                  >
                    <CheckCircle2 className="mr-1 h-3.5 w-3.5" aria-hidden />
                    {isEnabled ? t("mod.cat.active") : t("mod.cat.installed")}
                  </Button>
                ) : (item.id === "tbc-content" || item.id === "wotlk-content") && !isScalingInstalled ? (
                  <span className="px-2 text-xs text-muted">{t("mod.cat.needsScaling")}</span>
                ) : item.isOfficial && item.id !== "custom-races" ? (
                  <Button size="sm" variant="primary" disabled={toggling !== null} onClick={() => onEnableOfficial(item.id)} className="h-7 px-3 text-xs">
                    {toggling === item.id ? t("mod.installing") : t("mod.install")}
                  </Button>
                ) : item.id === "custom-races" ? (
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={racesInstalling}
                    onClick={onInstallCustomRacesPatch}
                    className="h-7 px-3 text-xs"
                  >
                    {racesInstalling && <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />}
                    {t("mod.cat.installPatch")}
                  </Button>
                ) : (
                  <Button size="sm" variant="primary" onClick={() => onBuildModule(item.repo)} disabled={building || installing} className="h-7 px-3 text-xs">
                    {(building || installing) && buildingRepoUrl && normalizeUrlSlug(buildingRepoUrl) === normalizeUrlSlug(item.repo) ? (
                      <>
                        <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />
                        {installing ? t("mod.cat.installingRow") : t("mod.cat.buildingRow")}
                      </>
                    ) : (
                      t("mod.cat.build")
                    )}
                  </Button>
                )}
              </div>
            </div>
          );
        })}

        {filteredCommunityCatalog.slice(0, communityDisplayLimit).map((item) => {
          const status = checkModuleInstalled(item.html_url, item.name);
          const isBlocked = item.coa_status === "Blocked";
          const isIncompatible = item.coa_status === "Incompatible";
          const cat = (publicCatalog?.categories ?? []).find((c) => c.code === (item.category ?? "other"));
          const sweep = sweepBadge(item.build_compat);

          return (
            <div key={item.id} className="grid grid-cols-[minmax(0,1fr)_128px] items-center gap-3 px-3 py-2.5 sm:grid-cols-[minmax(0,1fr)_176px_92px_60px_128px]">
              <button onClick={() => setSelectedPublicModule(item)} className="min-w-0 text-left">
                <span className="flex flex-wrap items-center gap-1.5">
                  <span className="truncate text-sm font-medium text-ink">{item.name}</span>
                  <span className="shrink-0 truncate font-mono text-[11px] text-muted">{item.owner}</span>
                  {sweep && (
                    <span className={cn("shrink-0 rounded border px-1.5 text-[10px]", sweep.tone)}>
                      {t(sweep.key)}
                      {item.est_build_seconds ? ` ${t("mod.cat.sweep.estSeconds", { s: item.est_build_seconds })}` : ""}
                    </span>
                  )}
                  {(isBlocked || isIncompatible) && (
                    <span
                      className={cn("shrink-0 rounded px-1.5 text-[10px]", isBlocked ? "bg-bad/15 text-bad" : "bg-warn/15 text-warn")}
                      title={item.conflict_reason ?? undefined}
                    >
                      {isBlocked ? t("mod.cat.blocked") : t("mod.cat.incompatible")}
                    </span>
                  )}
                </span>
                <span className="block truncate text-xs text-muted">
                  {(isBlocked || isIncompatible) && item.conflict_reason ? item.conflict_reason : item.description || t("mod.cat.noDesc")}
                </span>
              </button>
              <span className="hidden truncate text-xs text-muted sm:block">{cat ? (useRuCopy ? cat.ru : cat.en) : ""}</span>
              <span
                className={cn("hidden text-xs tabular-nums sm:block", isStale(item.pushed_at) ? "text-muted/50" : "text-muted")}
                title={item.pushed_at ? t("mod.cat.lastCommit", { date: formatDate(item.pushed_at) }) : undefined}
              >
                {timeAgo(item.pushed_at, t)}
              </span>
              <span className="hidden items-center gap-1 text-xs tabular-nums text-muted sm:flex">
                <Star className="h-3 w-3" aria-hidden /> {item.stars}
              </span>
              <div className="flex justify-end">
                {status.installed ? (
                  <Button size="sm" variant="ghost" onClick={() => onOpenSettingsTab()} className="h-7 px-2.5 text-xs text-ok">
                    <CheckCircle2 className="mr-1 h-3.5 w-3.5" aria-hidden />
                    {status.enabled ? t("mod.cat.active") : t("mod.cat.installed")}
                  </Button>
                ) : isBlocked || isIncompatible ? (
                  <Button size="sm" variant="ghost" onClick={() => setSelectedPublicModule(item)} className="h-7 px-2.5 text-xs text-muted">
                    {t("mod.cat.why")}
                  </Button>
                ) : (
                  <Button size="sm" variant="ghost" onClick={() => onBuildModule(item.html_url)} disabled={building || installing} className="h-7 border border-line px-3 text-xs">
                    {(building || installing) && buildingRepoUrl && normalizeUrlSlug(buildingRepoUrl) === normalizeUrlSlug(item.html_url) ? (
                      <>
                        <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />
                        {installing ? t("mod.cat.installingRow") : t("mod.cat.buildingRow")}
                      </>
                    ) : (
                      t("mod.cat.build")
                    )}
                  </Button>
                )}
              </div>
            </div>
          );
        })}
      </div>

      {(catalogFilter !== "all" || catalogCategory !== "all") && (
        <p className="flex flex-wrap items-center justify-center gap-2 text-xs text-muted">
          {t("mod.cat.filterNotice", {
            shown: filteredVerifiedCatalog.length + filteredCommunityCatalog.length,
            total: searchedVerifiedCatalog.length + searchedCommunityCatalog.length,
          })}
          <Button
            size="sm"
            variant="ghost"
            onClick={() => {
              setCatalogFilter("all");
              setCatalogCategory("all");
            }}
            className="h-6 border border-line px-2 text-xs"
          >
            {t("mod.cat.showAll")}
          </Button>
        </p>
      )}

      {filteredCommunityCatalog.length > communityDisplayLimit && (
        <div className="flex flex-col items-center gap-1.5 pt-1">
          <Button size="sm" variant="ghost" onClick={() => setCommunityDisplayLimit((prev) => prev + 50)} className="border border-line px-4 text-xs">
            {t("mod.cat.showMore")}
          </Button>
          <span className="text-[11px] text-muted">
            {t("mod.cat.showingOf", { shown: communityDisplayLimit, total: filteredCommunityCatalog.length })}
          </span>
        </div>
      )}

      {selectedCatalogModule && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4" role="dialog" aria-modal="true">
          <Card className="w-full max-w-lg space-y-4 border-line bg-card p-6 shadow-2xl">
            <div className="flex items-center justify-between border-b border-line pb-2">
              <h3 className="flex items-center gap-2 text-base font-semibold text-ink">
                {selectedCatalogModule.name}
                <span className="font-mono text-xs font-normal text-muted">({selectedCatalogModule.id})</span>
              </h3>
              <button onClick={() => setSelectedCatalogModule(null)} className="text-muted hover:text-ink" aria-label={t("mod.close")}>
                <X className="h-4 w-4" aria-hidden />
              </button>
            </div>

            <div className="space-y-3 text-xs">
              <div>
                <span className="block text-muted">{t("mod.modal.description")}</span>
                <p className="mt-0.5 text-ink">{useRuCopy ? selectedCatalogModule.description.ru : selectedCatalogModule.description.en}</p>
              </div>
              <div className="grid grid-cols-2 gap-2">
                <div className="rounded bg-black/30 p-2">
                  <span className="block text-muted">{t("mod.modal.verification")}</span>
                  <strong className="font-mono text-[11px] text-ink">{selectedCatalogModule.verificationLevel}</strong>
                </div>
                <div className="rounded bg-black/30 p-2">
                  <span className="block text-muted">{t("mod.modal.tier")}</span>
                  <strong className="font-mono text-[11px] text-ink">{selectedCatalogModule.tier}</strong>
                </div>
              </div>
              <div className="rounded border border-line bg-black/20 p-2.5">
                <span className="mb-1 block font-semibold text-muted">{t("mod.modal.notes")}</span>
                <p className="leading-relaxed text-zinc-300">{useRuCopy ? selectedCatalogModule.notes.ru : selectedCatalogModule.notes.en}</p>
              </div>
            </div>

            <div className="flex justify-end gap-2 border-t border-line pt-2">
              <Button size="sm" variant="ghost" onClick={() => void api.openLink(selectedCatalogModule.repo)} className="mr-auto">
                <GithubMark className="mr-1.5 h-3.5 w-3.5" /> GitHub
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setSelectedCatalogModule(null)}>
                {t("mod.close")}
              </Button>
              {selectedCatalogModule.canInstall && (
                <Button
                  size="sm"
                  variant="primary"
                  onClick={() => {
                    const repo = selectedCatalogModule.repo;
                    const isOff = selectedCatalogModule.isOfficial;
                    const modId = selectedCatalogModule.id;
                    setSelectedCatalogModule(null);
                    if (modId === "custom-races") onInstallCustomRacesPatch();
                    else if (isOff && modules?.some((x) => x.id === modId && x.installed)) onOpenSettingsTab(modId);
                    else if (isOff) onEnableOfficial(modId);
                    else onBuildModule(repo);
                  }}
                >
                  <Hammer className="mr-1 h-3.5 w-3.5" aria-hidden />
                  {selectedCatalogModule.isOfficial
                    ? t(selectedCatalogModule.id === "custom-races" || modules?.some((x) => x.id === selectedCatalogModule.id && x.installed) ? "mod.settings" : "mod.install")
                    : t("mod.modal.proceedBuild")}
                </Button>
              )}
            </div>
          </Card>
        </div>
      )}

      {selectedPublicModule && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4" role="dialog" aria-modal="true">
          <Card className="w-full max-w-xl space-y-4 border-line bg-card p-6 shadow-2xl">
            <div className="flex items-center justify-between border-b border-line pb-2">
              <div>
                <h3 className="flex items-center gap-2 text-base font-semibold text-ink">{selectedPublicModule.name}</h3>
                <span className="font-mono text-xs text-muted">{selectedPublicModule.full_name}</span>
              </div>
              <button onClick={() => setSelectedPublicModule(null)} className="text-muted hover:text-ink" aria-label={t("mod.close")}>
                <X className="h-4 w-4" aria-hidden />
              </button>
            </div>

            <div className="max-h-[70vh] space-y-3 overflow-y-auto pr-1 text-xs">
              <div>
                <span className="block text-muted">{t("mod.modal.description")}</span>
                <p className="mt-0.5 leading-relaxed text-ink">{selectedPublicModule.description || t("mod.cat.noDesc")}</p>
              </div>
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                <div className="rounded bg-black/30 p-2 text-center">
                  <span className="block text-[10px] text-muted">{t("mod.modal.stars")}</span>
                  <strong className="mt-0.5 flex items-center justify-center gap-1 font-mono text-sm text-ink">
                    <Star className="h-3.5 w-3.5 fill-gold text-gold" aria-hidden />
                    {selectedPublicModule.stars}
                  </strong>
                </div>
                <div className="rounded bg-black/30 p-2 text-center">
                  <span className="block text-[10px] text-muted">{t("mod.modal.forks")}</span>
                  <strong className="mt-0.5 flex items-center justify-center gap-1 font-mono text-sm text-ink">
                    <GitFork className="h-3.5 w-3.5" aria-hidden />
                    {selectedPublicModule.forks}
                  </strong>
                </div>
                <div className="rounded bg-black/30 p-2 text-center">
                  <span className="block text-[10px] text-muted">{t("mod.modal.license")}</span>
                  <strong className="mt-1 block truncate font-mono text-xs text-ink">{selectedPublicModule.license || "—"}</strong>
                </div>
                <div className="rounded bg-black/30 p-2 text-center">
                  <span className="block text-[10px] text-muted">{t("mod.modal.pushed")}</span>
                  <strong className="mt-1 block truncate font-mono text-xs text-ink">{formatDate(selectedPublicModule.pushed_at)}</strong>
                </div>
              </div>

              <div className="space-y-2 rounded border border-line bg-black/20 p-3">
                <div className="flex items-center justify-between">
                  <span className="font-semibold text-muted">{t("mod.modal.coaStatus")}</span>
                  <CoaStatusBadge status={selectedPublicModule.coa_status} conflictReason={selectedPublicModule.conflict_reason} />
                </div>
                {selectedPublicModule.conflict_reason && (
                  <div className="rounded border border-bad/30 bg-bad/10 p-2.5 text-xs text-bad">
                    <strong>{t("mod.modal.conflictReason")}</strong>
                    <p className="mt-1">{selectedPublicModule.conflict_reason}</p>
                  </div>
                )}
              </div>

              {selectedPublicModule.topics.length > 0 && (
                <div>
                  <span className="mb-1 block text-muted">{t("mod.modal.topics")}</span>
                  <div className="flex flex-wrap gap-1">
                    {selectedPublicModule.topics.map((tp) => (
                      <span key={tp} className="rounded border border-white/10 bg-white/5 px-2 py-0.5 font-mono text-[11px] text-muted">
                        #{tp}
                      </span>
                    ))}
                  </div>
                </div>
              )}
            </div>

            <div className="flex items-center justify-between border-t border-line pt-3">
              <Button size="sm" variant="ghost" onClick={() => void api.openLink(selectedPublicModule.html_url)} className="text-xs">
                <ExternalLink className="mr-1.5 h-3.5 w-3.5" aria-hidden />
                {t("mod.modal.viewGithub")}
              </Button>

              <div className="flex items-center gap-2">
                <Button size="sm" variant="ghost" onClick={() => setSelectedPublicModule(null)}>
                  {t("mod.close")}
                </Button>
                {selectedPublicModule.coa_status !== "Blocked" && (
                  <Button
                    size="sm"
                    variant="primary"
                    onClick={() => {
                      const url = selectedPublicModule.html_url;
                      setSelectedPublicModule(null);
                      onBuildModule(url);
                    }}
                    disabled={building}
                    className={cn("text-xs", selectedPublicModule.coa_status === "Incompatible" && "bg-warn/80 text-black hover:bg-warn")}
                  >
                    <Hammer className="mr-1 h-3.5 w-3.5" aria-hidden />
                    {selectedPublicModule.coa_status === "Incompatible" ? t("mod.modal.buildRisky") : t("mod.buildAndInstall")}
                  </Button>
                )}
              </div>
            </div>
          </Card>
        </div>
      )}
    </div>
  );
}
