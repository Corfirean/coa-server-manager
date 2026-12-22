import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { api, asUiError, type ClientInfo, type UiError } from "@/lib/api";
import { checkClient } from "@/lib/clientUpdate";
import { ClientGraphics } from "./ClientGraphics";
import { AddonCatalog } from "./AddonCatalog";
import { CLIENT_SITE, ClientDialog } from "@/screens/ClientDialog";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useHuman, useT } from "@/i18n";
import { formatBytes } from "@/lib/utils";

export function ClientCard({ serverId, remote = false }: { serverId: string; remote?: boolean }) {
  const t = useT();
  const human = useHuman();
  const [info, setInfo] = useState<ClientInfo | null | undefined>(undefined);
  const [error, setError] = useState<UiError | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [patchProgress, setPatchProgress] = useState<string | null>(null);
  const [dialog, setDialog] = useState(false);

  const refresh = () => {
    return api.clientInfo(serverId).then(setInfo).catch((e) => setError(asUiError(e)));
  };
  useEffect(() => {
    void refresh();
    const unlisten = listen<{ id: string; step: string; percent: number }>("custom-races-progress", e => {
      if (e.payload.id === serverId) setPatchProgress(`${e.payload.step} (${Math.round(e.payload.percent * 100)}%)`);
    });
    return () => { void unlisten.then(f => f()); };
  }, [serverId]); // eslint-disable-line react-hooks/exhaustive-deps

  async function run(fn: () => Promise<string | void>) {
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      const msg = await fn();
      if (msg) setNote(msg);
      await refresh();
      void checkClient(serverId);
    } catch (e) {
      setError(asUiError(e));
    } finally {
      setBusy(false);
      setPatchProgress(null);
    }
  }

  async function choose() {
    const picked = await open({ directory: true, multiple: false, title: t("client.dialogTitle") });
    if (typeof picked === "string") await run(async () => void (await api.setClient(serverId, picked)));
  }

  const hosts = info?.realmlists.map((r) => r.host) ?? [];
  const pointsLocal = hosts.length > 0 && hosts.every((h) => h === "127.0.0.1" || h === "localhost");

  return (
    <Card className="mt-6 p-6">
      <h2 className="font-semibold">{t("client.title")}</h2>
      {info === undefined && <p className="mt-2 text-sm text-muted">{t("client.looking")}</p>}
      {info === null && (
        <>
          <p className="mt-1 text-sm text-muted">{t(remote ? "remote.clientIntro" : "client.intro")}</p>
          <Button className="mt-4" onClick={() => setDialog(true)} disabled={busy}>{t("btn.setupClient")}</Button>
        </>
      )}
      {info && (
        <>
          <p className="selectable mt-1 break-all text-sm text-muted">{info.path}</p>
          <dl className="mt-4 grid grid-cols-[auto_1fr] gap-x-6 gap-y-2 text-sm">
            <dt className="text-muted">{t("client.executable")}</dt>
            <dd className="font-mono text-xs text-ink">{info.executable}</dd>
            {info.disk_free_bytes != null && (
              <>
                <dt className="text-muted">{t("client.freeSpace")}</dt>
                <dd>{formatBytes(info.disk_free_bytes)}</dd>
              </>
            )}
            <dt className="text-muted">{t("client.connectsTo")}</dt>
            <dd>
              {hosts.length ? hosts.filter(Boolean).join(", ") : "—"}
              {!remote && (pointsLocal ? <span className="ml-2 text-ok">{t("client.thisComputer")}</span> : <span className="ml-2 text-warn">{t("client.notThisServer")}</span>)}
            </dd>
            <dt className="text-muted">{t("client.otherAddons")}</dt>
            <dd>{t("client.leftAsIs", { n: info.other_addons })}</dd>
          </dl>
          <ClientGraphics key={info.path} serverId={serverId} />
          <div className="mt-4 flex flex-wrap gap-2">
            {!remote && !pointsLocal && (
              <Button size="sm" disabled={busy} onClick={() => void run(async () => { await api.setRealmlist(serverId, "127.0.0.1"); return t("client.pointedNote"); })}>
                {t("client.pointLocal")}
              </Button>
            )}
            {!remote && (!info.addon.installed || info.addon.up_to_date === false) && (
              <Button size="sm" disabled={busy} onClick={() => void run(async () => { await api.installAddon(serverId); return t("client.addonNote"); })}>
                {info.addon.installed ? t("client.updateAddon") : t("client.installAddon")}
              </Button>
            )}
            {remote && <Button size="sm" disabled={busy} onClick={() => void run(() => api.customRacesInstall(serverId))}>{t("client.races.install")}</Button>}
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => void run(async () => { const n = await api.clientClearCache(serverId); return t("client.cacheCleared", { n }); })}>{t("client.clearCacheNow")}</Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => void api.clientOpenFolder(serverId).catch((e) => setError(asUiError(e)))}>{t("client.openFolder")}</Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => void choose()}>{t("client.changeFolder")}</Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => void api.openLink(CLIENT_SITE).catch((e) => setError(asUiError(e)))}>{t("client.getFromSite")}</Button>
          </div>
          <AddonCatalog
            key={"addons-" + info.path}
            serverId={serverId}
            companions={remote ? null : info.addon}
            otherAddonNames={info.other_addon_names ?? []}
            onOpenAddonsFolder={() => void api.clientOpenAddonsFolder(serverId).catch((e) => setError(asUiError(e)))}
            onCompanionsInstalled={() => void refresh()}
          />
        </>
      )}
      {patchProgress && <p className="mt-3 text-sm text-muted" role="status">{patchProgress}</p>}
      {note && <p className="mt-3 text-sm text-ok" role="status">{note}</p>}
      {error && <p className="mt-3 text-sm text-bad" role="alert">{error.human.code === "unknown" ? error.technical : human(error.human).message}</p>}
      {dialog && (
        <ClientDialog
          serverId={serverId}
          onClose={() => setDialog(false)}
          onChanged={() => {
            void refresh();
            void checkClient(serverId);
          }}
        />
      )}
    </Card>
  );
}
