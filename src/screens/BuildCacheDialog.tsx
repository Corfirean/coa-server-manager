import { useCallback, useEffect, useState } from "react";
import { Loader2, Trash2, X } from "lucide-react";
import { api, asUiError, type BuildCacheSummary } from "@/lib/api";
import { formatBytes } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useI18n } from "@/i18n";

/** What the module build cache takes, with removal of one module, all modules, or the downloaded sources. */
export function BuildCacheDialog(props: { serverId: string; locale?: string; onClose: () => void }) {
  const { t, locale: i18nLocale } = useI18n();
  const locale = props.locale ?? i18nLocale;
  const [summary, setSummary] = useState<BuildCacheSummary | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    void api
      .buildCacheSummary(props.serverId)
      .then(setSummary)
      .catch((e) => setError(asUiError(e).technical));
  }, [props.serverId]);
  useEffect(load, [load]);

  async function clear(key: string, module: string | null, sources: boolean) {
    setBusy(key);
    setError(null);
    try {
      const freed = await api.buildCacheClear(props.serverId, module, sources);
      setMessage(t("cache.freed", { size: formatBytes(freed) }));
      load();
    } catch (e) {
      setError(asUiError(e).technical);
    } finally {
      setBusy(null);
    }
  }

  const when = (secs: number) =>
    secs > 0 ? new Date(secs * 1000).toLocaleDateString(locale, { day: "numeric", month: "short" }) : "—";

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4" role="dialog" aria-modal aria-label={t("cache.title")}>
      <Card className="w-full max-w-lg space-y-4 border-line bg-card p-5 shadow-2xl">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h3 className="text-base font-semibold text-ink">{t("cache.title")}</h3>
            <p className="mt-1 text-xs text-muted">{t("cache.subtitle")}</p>
          </div>
          <button onClick={props.onClose} className="text-muted hover:text-ink" aria-label={t("cache.close")}>
            <X className="h-4 w-4" />
          </button>
        </div>

        {!summary && !error && <Loader2 className="h-4 w-4 animate-spin text-gold" />}

        {summary && (
          <>
            <div className="divide-y divide-line rounded border border-line text-sm">
              {summary.modules.length === 0 && <p className="p-3 text-xs text-muted">{t("cache.empty")}</p>}
              {summary.modules.map((m) => (
                <div key={m.module} className="flex items-center gap-3 px-3 py-2">
                  <div className="min-w-0 flex-1">
                    <p className="truncate font-medium text-ink">{m.module}</p>
                    <p className="text-[11px] text-muted">
                      {m.packed
                        ? t("cache.packedFrom", { size: formatBytes(m.unpacked_bytes) })
                        : t("cache.notPacked")}
                      {" · "}
                      {t("cache.built")}{" "}
                      {when(m.last_used)}
                      {!m.current_core && ` · ${t("cache.otherCore")}`}
                    </p>
                  </div>
                  <span className="text-xs tabular-nums text-muted">{formatBytes(m.bytes)}</span>
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy !== null}
                    onClick={() => void clear(m.module, m.module, false)}
                    aria-label={t("cache.removeModule", { name: m.module })}
                    className="h-7 w-7 p-0 text-muted hover:text-bad"
                  >
                    {busy === m.module ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Trash2 className="h-3.5 w-3.5" />}
                  </Button>
                </div>
              ))}
            </div>

            <div className="flex items-center justify-between text-xs text-muted">
              <span>
                {t("cache.sources")}: {formatBytes(summary.sources_bytes)}
              </span>
              <Button size="sm" variant="ghost" disabled={busy !== null || summary.sources_bytes === 0} onClick={() => void clear("sources", null, true)} className="h-7 text-xs">
                {busy === "sources" ? <Loader2 className="mr-1 h-3.5 w-3.5 animate-spin" /> : null}
                {t("cache.remove")}
              </Button>
            </div>

            <div className="flex items-center justify-between border-t border-line pt-3">
              <span className="text-xs text-muted">
                {t("cache.total")}: {formatBytes(summary.total_bytes)}
                {t("cache.limit", { size: formatBytes(summary.limit_bytes) })}
              </span>
              <Button size="sm" variant="ghost" disabled={busy !== null || summary.modules.length === 0} onClick={() => void clear("all", null, false)} className="h-7 border border-line text-xs">
                {busy === "all" ? <Loader2 className="mr-1 h-3.5 w-3.5 animate-spin" /> : <Trash2 className="mr-1 h-3.5 w-3.5" />}
                {t("cache.removeAll")}
              </Button>
            </div>
          </>
        )}

        {message && <p className="text-xs text-ok" role="status">{message}</p>}
        {error && <p className="text-xs text-bad" role="alert">{error}</p>}
      </Card>
    </div>
  );
}
