import { Loader2, Trash2, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useI18n } from "@/i18n";

export function RemovePluginModal({
  moduleName,
  busy,
  onCancel,
  onConfirm,
}: {
  moduleName: string;
  busy: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4" role="dialog" aria-modal="true" aria-label={t("mod.removeTitle", { name: moduleName })}>
      <Card className="w-full max-w-md space-y-4 border-line bg-card p-6 shadow-2xl">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2 text-bad">
            <Trash2 className="h-5 w-5 shrink-0" aria-hidden />
            <h3 className="text-base font-semibold text-ink">{t("mod.removeTitle", { name: moduleName })}</h3>
          </div>
          <button onClick={onCancel} disabled={busy} className="text-muted hover:text-ink" aria-label={t("mod.close")}>
            <X className="h-4 w-4" />
          </button>
        </div>

        <p className="text-sm text-muted">{t("mod.removeBody")}</p>

        <div className="flex justify-end gap-2 border-t border-line pt-3">
          <Button size="sm" variant="ghost" disabled={busy} onClick={onCancel}>
            {t("mod.cancel")}
          </Button>
          <Button
            size="sm"
            variant="primary"
            disabled={busy}
            onClick={onConfirm}
            className="bg-bad text-white hover:bg-bad/90"
          >
            {busy && <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />}
            {t("mod.confirmRemove")}
          </Button>
        </div>
      </Card>
    </div>
  );
}
