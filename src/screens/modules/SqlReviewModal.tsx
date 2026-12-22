import { useEffect, useState } from "react";
import { AlertTriangle, Database, Eye, Loader2, ShieldAlert } from "lucide-react";
import { api, type CompatibilityReport, type PluginSqlPlan } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useI18n } from "@/i18n";

export function SqlReviewModal({
  serverId,
  moduleId,
  version,
  isOfficial,
  report,
  busy,
  onCancel,
  onConfirm,
}: {
  serverId: string;
  moduleId: string;
  version: string;
  isOfficial: boolean;
  report: CompatibilityReport | null;
  busy: boolean;
  onCancel: () => void;
  onConfirm: (opts: { applySql: boolean; createBackup: boolean; acknowledgeRisk: boolean }) => void;
}) {
  const { t } = useI18n();
  const [plan, setPlan] = useState<PluginSqlPlan | null>(null);
  const [loadingPlan, setLoadingPlan] = useState(true);
  const [previewPath, setPreviewPath] = useState<string | null>(null);
  const [previewSql, setPreviewSql] = useState<string | null>(null);
  const [loadingSql, setLoadingSql] = useState(false);
  const [createBackup, setCreateBackup] = useState(true);
  const [acknowledgeRisk, setAcknowledgeRisk] = useState(isOfficial);

  useEffect(() => {
    let cancelled = false;
    setLoadingPlan(true);
    void api
      .previewPluginSqlPlan(serverId, moduleId, version)
      .then((p) => {
        if (!cancelled) setPlan(p);
      })
      .catch(() => {
        if (!cancelled) setPlan(null);
      })
      .finally(() => {
        if (!cancelled) setLoadingPlan(false);
      });
    return () => {
      cancelled = true;
    };
  }, [serverId, moduleId, version]);

  async function inspectSql(relPath: string) {
    if (previewPath === relPath) {
      setPreviewPath(null);
      setPreviewSql(null);
      return;
    }
    setPreviewPath(relPath);
    setLoadingSql(true);
    try {
      const content = await api.previewReadPluginSql(serverId, moduleId, version, relPath);
      setPreviewSql(content);
    } catch (e) {
      setPreviewSql(`-- Failed to read SQL preview: ${String(e)}`);
    } finally {
      setLoadingSql(false);
    }
  }

  const packagedFiles = plan?.files ?? [];
  const reportFiles = report?.sql_files ?? [];
  const hasAnySql = packagedFiles.length > 0 || reportFiles.length > 0;
  const canSubmit = !busy && !loadingPlan && (isOfficial || acknowledgeRisk);

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4" role="dialog" aria-modal="true" aria-label={t("mod.sql.title")}>
      <Card className="w-full max-w-2xl space-y-4 border-line bg-card p-6 shadow-2xl">
        <div className="flex items-center gap-2 text-warn">
          <Database className="h-5 w-5" aria-hidden />
          <h3 className="text-base font-semibold text-ink">{t("mod.sql.title")}</h3>
        </div>

        <p className="text-xs text-muted">{t("mod.sql.subtitle")}</p>

        {loadingPlan && (
          <div className="flex items-center gap-2 rounded border border-line/60 bg-black/20 p-3 text-xs text-muted">
            <Loader2 className="h-4 w-4 animate-spin text-gold" aria-hidden />
            {t("mod.sql.loadingPlan")}
          </div>
        )}

        {!loadingPlan && (plan?.ambiguous_files.length ?? 0) > 0 && (
          <div className="flex items-start gap-2 rounded border border-bad/40 bg-bad/10 p-2.5 text-xs text-bad">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
            <span>{t("mod.sql.ambiguousWarning", { files: plan!.ambiguous_files.join(", ") })}</span>
          </div>
        )}

        {hasAnySql && (
          <div className="space-y-3 text-xs">
            <div className="max-h-64 space-y-1.5 overflow-y-auto rounded border border-line/60 bg-black/30 p-2.5">
              <span className="mb-1 block font-semibold text-muted">{t("mod.sql.files")}</span>
              {packagedFiles.length > 0 ? (
                <ul className="space-y-1.5 font-mono text-[11px] text-zinc-300">
                  {packagedFiles.map((f) => (
                    <li key={f.rel_path} className="space-y-1.5">
                      <div className="flex items-center justify-between gap-2">
                        <span className="truncate">
                          • {f.rel_path}{" "}
                          <span className="text-muted">
                            ({f.target_schema === "unspecified" ? t("mod.sql.schemaUnspecified") : f.target_schema}
                            {", "}
                            {f.has_ddl ? t("mod.sql.opCreate") : t("mod.sql.linesCount", { n: f.line_count })})
                          </span>
                        </span>
                        <Button size="sm" variant="ghost" className="h-6 px-2 text-[11px]" onClick={() => void inspectSql(f.rel_path)}>
                          <Eye className="mr-1 h-3 w-3" aria-hidden />
                          {t("mod.sql.previewBtn")}
                        </Button>
                      </div>
                      {previewPath === f.rel_path && (
                        <pre className="max-h-48 overflow-auto whitespace-pre-wrap rounded border border-line bg-black/70 p-2 text-[11px] text-zinc-200 select-text">
                          {loadingSql ? t("mod.sql.loadingPreview") : previewSql}
                        </pre>
                      )}
                    </li>
                  ))}
                </ul>
              ) : (
                <ul className="space-y-1 font-mono text-[11px] text-zinc-300">
                  {reportFiles.map((s, idx) => (
                    <li key={idx}>
                      • {s.file.split(/[\\/]/).pop()}{" "}
                      <span className="text-muted">
                        ({s.target_schema === "unspecified" ? t("mod.sql.schemaUnspecified") : s.target_schema}
                        {", "}
                        {[
                          s.has_create_table && t("mod.sql.opCreate"),
                          s.has_alter_table && t("mod.sql.opAlter"),
                          s.has_insert_replace && t("mod.sql.opInsert"),
                          s.has_delete_update && t("mod.sql.opDelete"),
                        ]
                          .filter(Boolean)
                          .join(", ") || t("mod.sql.linesCount", { n: s.line_count })}
                        )
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </div>

            <label className="flex cursor-pointer items-start gap-2 rounded border border-line/60 bg-black/20 p-2.5">
              <input
                type="checkbox"
                checked={createBackup}
                onChange={(e) => setCreateBackup(e.target.checked)}
                className="mt-0.5 accent-gold"
              />
              <span className="text-ink">{t("mod.sql.createBackup")}</span>
            </label>

            <div className="flex items-start gap-2 rounded border border-warn/30 bg-warn/10 p-2.5 text-warn">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
              <span>{t("mod.sql.warning")}</span>
            </div>
          </div>
        )}

        {!isOfficial && (
          <label className="flex cursor-pointer items-start gap-2 rounded border border-warn/40 bg-warn/5 p-3 text-xs">
            <input
              type="checkbox"
              checked={acknowledgeRisk}
              onChange={(e) => setAcknowledgeRisk(e.target.checked)}
              className="mt-0.5 accent-gold"
            />
            <span className="flex items-start gap-1.5 text-ink">
              <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-warn" aria-hidden />
              <span>{t("mod.sql.riskAck")}</span>
            </span>
          </label>
        )}

        <div className="flex justify-end gap-2 border-t border-line pt-2">
          <Button size="sm" variant="ghost" disabled={busy} onClick={onCancel}>
            {t("mod.cancel")}
          </Button>
          <Button
            size="sm"
            variant="primary"
            disabled={!canSubmit}
            onClick={() => onConfirm({ applySql: hasAnySql, createBackup, acknowledgeRisk })}
          >
            {busy && <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />}
            {hasAnySql ? t("mod.sql.confirmApply") : t("mod.sql.confirmInstall")}
          </Button>
        </div>
      </Card>
    </div>
  );
}
