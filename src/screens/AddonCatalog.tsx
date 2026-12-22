import { useEffect, useState } from "react";
import { ChevronDown, ChevronRight, ExternalLink, FolderOpen, Loader2, Search } from "lucide-react";
import { api, asUiError, type AddonView, type ClientInfo } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { useI18n } from "@/i18n";

function megabytes(bytes: number): string {
  return (bytes / 1024 / 1024).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0);
}

/** Addons from the Manager's catalog: each pinned to a commit of its author's repository and checked file by file. */
export function AddonCatalog({
  serverId,
  companions,
  otherAddonNames = [],
  onOpenAddonsFolder,
  onCompanionsInstalled,
}: {
  serverId: string;
  companions?: ClientInfo["addon"] | null;
  otherAddonNames?: string[];
  onOpenAddonsFolder?: () => void;
  onCompanionsInstalled?: () => void;
}) {
  const { t, locale } = useI18n();
  const [addons, setAddons] = useState<AddonView[] | null>(null);
  const [working, setWorking] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<"all" | "installed" | "updates">("all");
  const [showOther, setShowOther] = useState(false);

  useEffect(() => {
    let alive = true;
    void api.addonsList(serverId).then(list => { if (alive) setAddons(list); }).catch(e => { if (alive) setError(asUiError(e).technical); });
    return () => { alive = false; };
  }, [serverId]);

  async function run(id: string, action: "install" | "remove") {
    setWorking(id); setError(null);
    try { setAddons(await (action === "install" ? api.addonsInstall : api.addonsRemove)(serverId, id)); }
    catch (e) { setError(asUiError(e).technical); }
    finally { setWorking(null); }
  }

  async function installCompanions() {
    setWorking("coa-companions"); setError(null);
    try { await api.installAddon(serverId); onCompanionsInstalled?.(); }
    catch (e) { setError(asUiError(e).technical); }
    finally { setWorking(null); }
  }

  const q = query.trim().toLowerCase();
  const filteredAddons = (addons ?? []).filter(a => {
    if (filter === "installed" && !a.installed) return false;
    if (filter === "updates" && !a.updateAvailable) return false;
    if (!q) return true;
    const desc = (a.description[locale] ?? a.description.en ?? "").toLowerCase();
    return a.name.toLowerCase().includes(q) || a.author.toLowerCase().includes(q) || desc.includes(q);
  });

  const installedCount = (addons ?? []).filter(a => a.installed).length;
  const updatesCount = (addons ?? []).filter(a => a.updateAvailable).length;

  return <div className="mt-5 border-t border-line pt-4">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h3 className="text-sm font-semibold">{t("addons.title")}</h3>
        <p className="mt-0.5 text-xs text-muted">{t("addons.hint")}</p>
      </div>
      {onOpenAddonsFolder && (
        <Button size="sm" variant="ghost" onClick={onOpenAddonsFolder} className="h-7 shrink-0 text-xs">
          <FolderOpen className="mr-1.5 h-3.5 w-3.5" aria-hidden />
          {t("client.openAddonsFolder")}
        </Button>
      )}
    </div>

    <div className="mt-3 flex flex-wrap items-center gap-2">
      <div className="relative min-w-[180px] flex-1">
        <Search className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-muted" aria-hidden />
        <input
          value={query}
          onChange={e => setQuery(e.target.value)}
          placeholder={t("addons.searchPlaceholder")}
          aria-label={t("addons.searchPlaceholder")}
          className="w-full rounded-md border border-line bg-bg py-1.5 pl-8 pr-3 text-xs text-ink placeholder:text-muted/60 focus:border-gold focus:outline-none"
        />
      </div>
      <div className="flex items-center gap-1 text-xs">
        {([
          ["all", t("addons.filterAll")],
          ["installed", `${t("addons.installed")} (${installedCount})`],
          ["updates", `${t("addons.filterUpdates")} (${updatesCount})`],
        ] as const).map(([key, label]) => (
          <button
            key={key}
            type="button"
            onClick={() => setFilter(key)}
            className={`cursor-pointer rounded border px-2 py-1 ${filter === key ? "border-gold/50 bg-gold/15 text-gold" : "border-line text-muted hover:text-ink"}`}
          >
            {label}
          </button>
        ))}
      </div>
    </div>

    <ul className="mt-3 space-y-3">
      {companions && filter !== "updates" && (!q || "coa companions coabotui".includes(q)) && <li className="rounded-md border border-line p-3">
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-medium">CoA Companions (CoABotUI)</span>
          {companions.installed && companions.up_to_date !== false && <span className="text-xs text-ok">{companions.version ? t("client.installedVersion", { v: companions.version }) : t("addons.installed")}</span>}
          {companions.up_to_date === false && <span className="text-xs text-warn">{t("addons.update")}</span>}
        </div>
        <p className="mt-1 text-sm text-muted">{t("client.addonWhat")}</p>
        <p className="mt-1 text-xs text-muted">{t("addons.withServer")}</p>
        {(!companions.installed || companions.up_to_date === false) && <div className="mt-2"><Button size="sm" disabled={working !== null} onClick={() => void installCompanions()}>
          {working === "coa-companions" && <Loader2 className="h-4 w-4 animate-spin" aria-hidden />}
          {companions.installed ? t("addons.doUpdate") : t("addons.doInstall")}
        </Button></div>}
      </li>}
      {filteredAddons.map(a => <li key={a.id} className="rounded-md border border-line p-3">
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-medium">{a.name}</span>
          <span className="text-xs text-muted">{t("addons.by", { author: a.author })}{a.size > 0 ? ` · ${megabytes(a.size)} MB` : ""}</span>
          {a.installed && !a.updateAvailable && <span className="text-xs text-ok">{t("addons.installed")}</span>}
          {a.updateAvailable && <span className="text-xs text-warn">{t("addons.update")}</span>}
          <button type="button" className="ml-auto text-muted hover:text-ink" title={a.repo} aria-label={`GitHub: ${a.name}`} onClick={() => void api.openLink(a.repo)}><ExternalLink className="h-4 w-4" aria-hidden /></button>
        </div>
        <p className="mt-1 text-sm text-muted">{a.description[locale] ?? a.description.en}</p>
        {a.needs === "playerbots" && <p className="mt-1 text-xs text-muted">{t("addons.needsSquid")}</p>}
        {a.bundled === "custom-races" && <p className="mt-1 text-xs text-muted">{a.installed ? t("addons.withRaces") : t("addons.withRacesMissing")}</p>}
        {a.foreignFolders.length > 0 && !a.installed && <p className="mt-1 text-xs text-warn">{t("addons.foreign", { folders: a.foreignFolders.join(", ") })}</p>}
        {!a.bundled && <div className="mt-2 flex gap-2">
          {(!a.installed || a.updateAvailable) && <Button size="sm" disabled={working !== null} onClick={() => void run(a.id, "install")}>
            {working === a.id && <Loader2 className="h-4 w-4 animate-spin" aria-hidden />}
            {a.updateAvailable ? t("addons.doUpdate") : t("addons.doInstall")}
          </Button>}
          {a.installed && <Button size="sm" variant="ghost" disabled={working !== null} onClick={() => void run(a.id, "remove")}>{t("addons.doRemove")}</Button>}
        </div>}
      </li>)}
      {addons !== null && filteredAddons.length === 0 && (
        <li className="rounded-md border border-line/60 p-4 text-center text-xs text-muted">{t("addons.noMatches")}</li>
      )}
    </ul>

    {otherAddonNames.length > 0 && (
      <div className="mt-4 rounded-md border border-line/60 bg-black/20 p-3 text-xs">
        <button
          type="button"
          onClick={() => setShowOther(v => !v)}
          className="flex w-full cursor-pointer items-center justify-between text-left font-medium text-ink"
        >
          <span>{t("addons.detectedLocal", { n: otherAddonNames.length })}</span>
          {showOther ? <ChevronDown className="h-4 w-4 text-muted" aria-hidden /> : <ChevronRight className="h-4 w-4 text-muted" aria-hidden />}
        </button>
        {showOther && (
          <div className="mt-2 flex flex-wrap gap-1.5 pt-1">
            {otherAddonNames.map(name => (
              <span key={name} className="rounded border border-white/10 bg-white/5 px-2 py-0.5 font-mono text-[11px] text-muted">
                {name}
              </span>
            ))}
          </div>
        )}
      </div>
    )}

    {error && <p className="mt-2 text-sm text-bad" role="alert">{error}</p>}
  </div>;
}
