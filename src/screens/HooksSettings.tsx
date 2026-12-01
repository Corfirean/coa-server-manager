import { useEffect, useState } from "react";
import { Card } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { api, asUiError, type ServerHooks } from "@/lib/api";
import { useT } from "@/i18n";

const EMPTY: ServerHooks = { beforeStart: "", afterStart: "", beforeStop: "", afterStop: "", timeoutSecs: 60 };
const POINTS = ["beforeStart", "afterStart", "beforeStop", "afterStop"] as const;

export function HooksSettings({ serverId }: { serverId: string }) {
  const t = useT();
  const [saved, setSaved] = useState<ServerHooks | null>(null);
  const [draft, setDraft] = useState<ServerHooks>(EMPTY);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    let alive = true;
    void api.hooks(serverId)
      .then(h => { if (alive) { setSaved(h); setDraft(h); } })
      .catch(err => { if (alive) setError(asUiError(err).technical); });
    return () => { alive = false; };
  }, [serverId]);

  async function save() {
    setBusy(true); setDone(false); setError("");
    try {
      const h = await api.hooksSave(serverId, draft);
      setSaved(h); setDraft(h); setDone(true);
    } catch (err) {
      setError(asUiError(err).technical);
    } finally {
      setBusy(false);
    }
  }

  const changed = !!saved && JSON.stringify(saved) !== JSON.stringify(draft);
  const timeoutOk = Number.isInteger(draft.timeoutSecs) && draft.timeoutSecs >= 1 && draft.timeoutSecs <= 3600;
  const input = "rounded border border-line bg-bg px-2 py-1 text-sm text-ink outline-none focus:border-gold";

  return <Card className="mt-6 p-6" aria-busy={busy}>
    <h2 className="font-semibold">{t("hooks.title")}</h2>
    <p className="mt-2 text-sm text-muted">{t("hooks.description")}</p>
    <div className="mt-4 grid gap-3">
      {POINTS.map(point => <label key={point} className="grid gap-1 text-sm">
        <span>{t(`hooks.${point}`)}</span>
        <input
          type="text"
          spellCheck={false}
          className={`${input} font-mono`}
          value={draft[point]}
          disabled={busy || !saved}
          placeholder={t("hooks.placeholder")}
          onChange={e => { const value = e.target.value; setDraft(d => ({ ...d, [point]: value })); setDone(false); }}
        />
      </label>)}
    </div>
    <div className="mt-4 flex flex-wrap items-center gap-3 text-sm">
      <label className="flex items-center gap-2">
        <span>{t("hooks.timeout")}</span>
        <input
          type="number"
          min={1}
          max={3600}
          className={`${input} w-24`}
          value={draft.timeoutSecs}
          disabled={busy || !saved}
          onChange={e => { setDraft(d => ({ ...d, timeoutSecs: Number(e.target.value) })); setDone(false); }}
        />
        <span className="text-muted">{t("hooks.seconds")}</span>
      </label>
      <Button size="sm" disabled={busy || !changed || !timeoutOk} onClick={() => void save()}>{t("sched.save")}</Button>
      {done && <span role="status" className="text-xs text-ok">{t("sched.saved")}</span>}
    </div>
    <p className="mt-3 text-xs text-muted">{t("hooks.env")}</p>
    <p className="mt-1 text-xs text-muted">{t("hooks.rules")}</p>
    <p className="mt-1 text-xs text-warn">{t("hooks.trust")}</p>
    {error && <p role="alert" className="mt-3 text-sm text-bad">{error}</p>}
  </Card>;
}
