import { useEffect, useState } from "react";
import { ExternalLink, FolderOpen, Gauge, Globe, Plus, Puzzle, Settings, SlidersHorizontal, Swords, Trash2, X } from "lucide-react";
import { api, asUiError, REMOTE_CLIENT_ID, type ClientInfo, type SavedHost } from "@/lib/api";
import { checkClient, useClientStatus } from "@/lib/clientUpdate";
import { ClientCard } from "@/screens/ClientCard";
import { ClientDialog } from "@/screens/ClientDialog";
import { AboutCard } from "@/screens/AboutCard";
import { PortablePage } from "@/screens/PortablePage";
import { BrowsePage } from "@/screens/BrowsePage";
import { WindowSettings } from "./WindowSettings";
import { PublicServerSettings } from "./PublicServerSettings";
import { LanguagePicker } from "@/components/LanguagePicker";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useHuman, useT } from "@/i18n";
import { cn, formatBytes } from "@/lib/utils";
import logo from "@/assets/logo.png";

const OFFICIAL_COA_HOST = "logon.conquestofazerothcore.to";
const LAUNCHER_RESOURCES = [
  { key: "remote.link.website", url: "https://conquestofazerothcore.to/" },
  { key: "remote.link.account", url: "https://conquestofazerothcore.to/account" },
  { key: "remote.link.register", url: "https://conquestofazerothcore.to/register" },
  { key: "remote.link.armory", url: "https://conquestofazerothcore.to/armory" },
  { key: "remote.link.database", url: "https://conquestofazerothcore.to/database" },
  { key: "remote.link.builder", url: "https://conquestofazerothcore.to/talents" },
  { key: "remote.link.changelog", url: "https://conquestofazerothcore.to/changelog" },
  { key: "remote.link.wiki", url: "https://conquestofazerothcore.to/faq" },
  { key: "remote.link.discord", url: "https://discord.gg/2gmvcRXZTK" },
  { key: "remote.link.bugs", url: "https://github.com/Conquest-of-AzerothCore/azerothcore-wotlk-coa/issues" },
] as const;

export function RemoteClient({ onHost }: { onHost: () => void }) {
  const t = useT();
  const human = useHuman();
  const [page, setPage] = useState<"servers" | "overview" | "characters" | "settings">("servers");
  const [settingsSection, setSettingsSection] = useState<"client" | "interface">("client");
  const [host, setHost] = useState("");
  const [savedHost, setSavedHost] = useState("");
  const [savedHosts, setSavedHosts] = useState<SavedHost[]>([]);
  const [presetLabel, setPresetLabel] = useState("");
  const [addingPreset, setAddingPreset] = useState(false);
  const [clientInfo, setClientInfo] = useState<ClientInfo | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [dialog, setDialog] = useState(false);
  const { status } = useClientStatus(REMOTE_CLIENT_ID);

  function fail(e: unknown) {
    const err = asUiError(e);
    setError(err.human.code === "unknown" ? err.technical : human(err.human).message);
  }

  useEffect(() => {
    void api.remoteConnection()
      .then(p => {
        setHost(p.host);
        setSavedHost(p.host);
        setSavedHosts(p.saved_hosts ?? []);
      })
      .catch(fail)
      .finally(() => setLoading(false));
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    void checkClient(REMOTE_CLIENT_ID);
    void api.clientInfo(REMOTE_CLIENT_ID).then(setClientInfo).catch(() => setClientInfo(null));
  }, [revision, page]);

  async function save(nextHost?: string) {
    const target = (nextHost ?? host).trim();
    if (!target) return;
    setBusy(true); setError(null); setNote(null);
    try {
      const profile = await api.remoteConnect(target);
      setHost(profile.host); setSavedHost(profile.host);
      setSavedHosts(profile.saved_hosts ?? savedHosts);
      setRevision(n => n + 1);
      setNote(t("remote.saved"));
    } catch (e) { fail(e); } finally { setBusy(false); }
  }

  async function persistSavedHosts(next: SavedHost[]) {
    setBusy(true); setError(null);
    try {
      const profile = await api.remoteSaveHosts(next);
      setSavedHosts(profile.saved_hosts ?? next);
    } catch (e) { fail(e); } finally { setBusy(false); }
  }

  async function addCurrentPreset() {
    const cleanHost = host.trim();
    if (!cleanHost) return;
    const label = presetLabel.trim() || cleanHost;
    const filtered = savedHosts.filter(x => x.host.toLowerCase() !== cleanHost.toLowerCase());
    await persistSavedHosts([...filtered, { name: label, host: cleanHost }]);
    setPresetLabel("");
    setAddingPreset(false);
  }

  async function clearCache() {
    setBusy(true); setError(null); setNote(null);
    try {
      const removed = await api.clientClearCache(REMOTE_CLIENT_ID);
      setNote(t("client.cacheCleared", { n: removed }));
    } catch (e) { fail(e); } finally { setBusy(false); }
  }

  async function launch() {
    setBusy(true); setError(null); setNote(null);
    try { await api.play(REMOTE_CLIENT_ID); } catch (e) { fail(e); } finally { setBusy(false); }
  }

  function play() {
    if (!status?.linked) setDialog(true);
    else void launch();
  }

  return <div className="flex h-full">
    <nav className="flex w-60 shrink-0 flex-col border-r border-line bg-[#0b0c0e] p-3" aria-label={t("nav.main")}>
      <div className="flex items-center gap-2 px-3 pb-4 pt-2 text-sm font-semibold tracking-wide text-gold"><img src={logo} alt="" className="h-7 w-7" />{t("app.name")}</div>
      <ul className="flex flex-col gap-0.5">
        {(["servers", "overview", "characters", "settings"] as const).map(id => { const Icon = id === "servers" ? Globe : id === "overview" ? Gauge : id === "characters" ? Swords : Settings; return <li key={id}>
          <button onClick={() => setPage(id)} aria-current={page === id ? "page" : undefined} className={cn("flex h-10 w-full cursor-pointer items-center gap-3 rounded-md px-3 text-left text-[15px]", page === id ? "bg-white/[0.07] text-ink" : "text-muted hover:bg-white/5 hover:text-ink")}><Icon className="h-[18px] w-[18px]" aria-hidden />{t(id === "servers" ? "nav.servers" : id === "overview" ? "nav.overview" : id === "characters" ? "nav.characters" : "nav.settings")}</button>
        </li>; })}
      </ul>
      <div className="mt-auto border-t border-line pt-3"><Button variant="ghost" size="sm" className="w-full justify-start" onClick={onHost}>{t("remote.hostInstead")}</Button></div>
    </nav>
    <main className="h-full flex-1 overflow-y-auto px-10 py-8">
      {page === "servers" ? <BrowsePage /> : page === "characters" ? <PortablePage /> : page === "settings" ? (
        <div className="mx-auto w-full max-w-4xl pb-8">
          <div className="flex items-center justify-between">
            <h1 className="text-2xl font-semibold">{t("nav.settings")}</h1>
            <LanguagePicker />
          </div>
          <nav aria-label={t("nav.settings")} className="mt-6 flex flex-wrap gap-1 border-b border-line pb-3">
            <button
              type="button"
              onClick={() => setSettingsSection("client")}
              className={cn("flex cursor-pointer items-center gap-2 rounded-md px-3 py-2 text-sm", settingsSection === "client" ? "bg-gold/10 text-gold" : "text-muted hover:bg-white/5 hover:text-ink")}
            >
              <Puzzle className="h-4 w-4" aria-hidden />
              {t("remote.settingsTab.client")}
            </button>
            <button
              type="button"
              onClick={() => setSettingsSection("interface")}
              className={cn("flex cursor-pointer items-center gap-2 rounded-md px-3 py-2 text-sm", settingsSection === "interface" ? "bg-gold/10 text-gold" : "text-muted hover:bg-white/5 hover:text-ink")}
            >
              <SlidersHorizontal className="h-4 w-4" aria-hidden />
              {t("remote.settingsTab.interface")}
            </button>
          </nav>
          {settingsSection === "client" ? (
            <div className="max-w-3xl">
              <ClientCard key={revision} serverId={REMOTE_CLIENT_ID} remote />
            </div>
          ) : (
            <div className="max-w-3xl">
              <Card className="mt-6 p-6">
                <h2 className="font-semibold">{t("settings.language")}</h2>
                <p className="mt-1 text-sm text-muted">{t("settings.languageHint")}</p>
                <LanguagePicker className="mt-4" />
              </Card>
              <WindowSettings />
              <PublicServerSettings />
              <AboutCard />
            </div>
          )}
        </div>
      ) : (
        <div className="mx-auto w-full max-w-4xl pb-8">
          <div className="flex items-center justify-between"><h1 className="text-2xl font-semibold">{t("welcome.connect.title")}</h1><LanguagePicker /></div>
          <p className="mt-2 text-muted">{t("remote.intro")}</p>
          <Card className="mt-6 p-6">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-medium uppercase tracking-wide text-muted">{t("remote.savedHosts")}</span>
              {host.trim() && host.trim().toLowerCase() !== OFFICIAL_COA_HOST && (
                <button type="button" onClick={() => setAddingPreset(v => !v)} className="inline-flex cursor-pointer items-center gap-1 text-xs text-gold hover:underline">
                  <Plus className="h-3.5 w-3.5" aria-hidden />
                  {t("remote.savePreset")}
                </button>
              )}
            </div>
            <div className="mt-2 flex flex-wrap gap-1.5">
              <button
                type="button"
                disabled={busy}
                onClick={() => void save(OFFICIAL_COA_HOST)}
                className={cn(
                  "cursor-pointer rounded-full border px-3 py-1 text-xs transition-colors",
                  savedHost.toLowerCase() === OFFICIAL_COA_HOST ? "border-gold/60 bg-gold/15 text-gold" : "border-line text-muted hover:text-ink"
                )}
              >
                {t("remote.officialRealm")}
              </button>
              {savedHosts.map(item => (
                <span key={item.host} className={cn("inline-flex items-center gap-1 rounded-full border px-2.5 py-1 text-xs", savedHost.toLowerCase() === item.host.toLowerCase() ? "border-gold/60 bg-gold/15 text-gold" : "border-line text-muted")}>
                  <button type="button" disabled={busy} onClick={() => void save(item.host)} className="cursor-pointer hover:text-ink">
                    {item.name}
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    aria-label={t("addons.doRemove")}
                    onClick={() => void persistSavedHosts(savedHosts.filter(x => x.host !== item.host))}
                    className="cursor-pointer text-muted hover:text-bad"
                  >
                    <X className="h-3 w-3" aria-hidden />
                  </button>
                </span>
              ))}
            </div>
            {addingPreset && (
              <div className="mt-3 flex flex-wrap items-center gap-2 rounded border border-line/60 bg-black/20 p-2.5 text-xs">
                <input
                  value={presetLabel}
                  onChange={e => setPresetLabel(e.target.value)}
                  placeholder={t("remote.presetNamePlaceholder")}
                  className="min-w-[180px] flex-1 rounded border border-line bg-bg px-2.5 py-1 text-ink focus:border-gold focus:outline-none"
                />
                <Button size="sm" disabled={busy || !host.trim()} onClick={() => void addCurrentPreset()}>{t("access.save")}</Button>
              </div>
            )}

            <form className="mt-4 border-t border-line/50 pt-4" onSubmit={e => { e.preventDefault(); void save(); }}>
              <label htmlFor="remote-host" className="font-semibold">{t("remote.address")}</label>
              <p id="remote-host-hint" className="mt-1 text-sm text-muted">{t("remote.addressHint")}</p>
              <div className="mt-3 flex gap-3"><input id="remote-host" aria-describedby="remote-host-hint" value={host} onChange={e => { setHost(e.target.value); setNote(null); }} disabled={loading || busy} placeholder="192.168.1.10" className="min-w-0 flex-1 rounded-md border border-line bg-card px-3 py-2" /><Button type="submit" disabled={loading || busy || !host.trim()}>{t("remote.save")}</Button></div>
            </form>
            <p className="mt-3 text-sm text-muted">{t("remote.accountHint")}</p>

            {clientInfo && (
              <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded border border-line/60 bg-black/20 px-3 py-2 text-xs text-muted">
                <span className="truncate">
                  {clientInfo.executable}
                  {clientInfo.disk_free_bytes != null ? ` · ${formatBytes(clientInfo.disk_free_bytes)} ${t("client.freeSpaceShort")}` : ""}
                </span>
                <div className="flex flex-wrap items-center gap-2">
                  <button type="button" onClick={() => void api.clientOpenFolder(REMOTE_CLIENT_ID).catch(fail)} className="inline-flex cursor-pointer items-center gap-1 hover:text-ink">
                    <FolderOpen className="h-3.5 w-3.5" aria-hidden />{t("client.openFolder")}
                  </button>
                  <button type="button" onClick={() => void clearCache()} className="inline-flex cursor-pointer items-center gap-1 hover:text-ink">
                    <Trash2 className="h-3.5 w-3.5" aria-hidden />{t("client.clearCacheNow")}
                  </button>
                </div>
              </div>
            )}

            <div className="mt-4 flex flex-wrap items-center gap-2">
              <Button variant="primary" disabled={loading || busy || !savedHost || host.trim() !== savedHost || status === null} onClick={play}>{t("btn.play")}</Button>
              <Button variant="ghost" onClick={() => { setSettingsSection("client"); setPage("settings"); }}>
                <Puzzle className="mr-1.5 h-4 w-4" aria-hidden />
                {t("remote.manageClientAddons")}
              </Button>
            </div>
            {note && <p className="mt-3 text-sm text-ok" role="status">{note}</p>}
            {error && <p className="mt-3 text-sm text-bad" role="alert">{error}</p>}
          </Card>

          <ClientCard key={revision} serverId={REMOTE_CLIENT_ID} remote />

          <Card className="mt-6 p-6">
            <h2 className="font-semibold">{t("remote.communityLinks")}</h2>
            <p className="mt-1 text-xs text-muted">{t("remote.communityLinksHint")}</p>
            <div className="mt-4 grid grid-cols-2 gap-2 sm:grid-cols-5">
              {LAUNCHER_RESOURCES.map(link => (
                <button
                  key={link.key}
                  type="button"
                  onClick={() => void api.openLink(link.url).catch(fail)}
                  className="flex cursor-pointer items-center justify-between rounded-md border border-line bg-white/[0.02] px-3 py-2 text-left text-xs text-ink transition-colors hover:border-gold/50 hover:bg-white/[0.05]"
                >
                  <span className="truncate">{t(link.key)}</span>
                  <ExternalLink className="ml-1.5 h-3 w-3 shrink-0 text-muted" aria-hidden />
                </button>
              ))}
            </div>
          </Card>
        </div>
      )}
    </main>
    {dialog && <ClientDialog serverId={REMOTE_CLIENT_ID} onClose={() => setDialog(false)} onChanged={() => setRevision(n => n + 1)} />}
  </div>;
}
