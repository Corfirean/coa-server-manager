import { useEffect } from "react";
import { Snowflake, Sparkles, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useNewYearGreeting } from "@/lib/holidayPrefs";
import { useI18n } from "@/i18n";

export function NewYearGreeting() {
  const { t } = useI18n();
  const [open, setOpen] = useNewYearGreeting();

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, setOpen]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
      role="dialog"
      aria-modal="true"
      aria-labelledby="ny-greeting-title"
      onClick={(e) => {
        if (e.target === e.currentTarget) setOpen(false);
      }}
    >
      <div className="relative w-full max-w-lg overflow-hidden rounded-xl border border-gold/40 bg-card p-7 shadow-2xl">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute -top-16 -right-16 h-44 w-44 rounded-full bg-gold/15 blur-3xl"
        />
        <div
          aria-hidden="true"
          className="pointer-events-none absolute -bottom-20 -left-12 h-44 w-44 rounded-full bg-sky-300/10 blur-3xl"
        />

        <button
          type="button"
          onClick={() => setOpen(false)}
          aria-label={t("holiday.nyClose")}
          className="absolute top-4 right-4 cursor-pointer rounded-md p-1.5 text-muted hover:bg-white/10 hover:text-ink"
        >
          <X className="h-4 w-4" aria-hidden />
        </button>

        <div className="relative flex items-center gap-3 text-gold">
          <div className="flex h-11 w-11 items-center justify-center rounded-full border border-gold/30 bg-gold/10">
            <Sparkles className="h-5 w-5" aria-hidden />
          </div>
          <div>
            <p className="flex items-center gap-1.5 text-xs font-medium tracking-wider text-gold/90 uppercase">
              <Snowflake className="h-3.5 w-3.5" aria-hidden />
              {t("holiday.nySubtitle")}
            </p>
            <h2 id="ny-greeting-title" className="text-xl font-semibold text-ink">
              {t("holiday.nyTitle")}
            </h2>
          </div>
        </div>

        <p className="relative mt-5 whitespace-pre-line text-sm leading-relaxed text-ink/90">
          {t("holiday.nyBody")}
        </p>

        <div className="relative mt-6 flex items-center justify-between gap-4 border-t border-line pt-4">
          <p className="text-sm font-medium text-gold">{t("holiday.nySignoff")}</p>
          <Button variant="primary" onClick={() => setOpen(false)}>
            {t("holiday.nyClose")}
          </Button>
        </div>
      </div>
    </div>
  );
}
