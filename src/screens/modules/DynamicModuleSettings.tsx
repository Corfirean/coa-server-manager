import { useEffect, useState } from "react";
import { FileText, Loader2 } from "lucide-react";
import { api, asUiError, type ModuleSetting, type ModuleView, type UiError } from "@/lib/api";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { useHuman, useI18n, useSchemaText } from "@/i18n";
import { auctionWeightKey, canonicalModuleValue, moduleEnableKey, moduleField, retiredModuleKeys } from "@/lib/moduleSettings";
import { AuctionTypes } from "@/screens/AuctionTypes";
import type { UnsavedChangesGuard } from "@/lib/unsavedGuard";

export function DynamicModuleSettings({
  serverId,
  module,
  confFiles,
  onSaved,
  onRegisterGuard,
}: {
  serverId: string;
  module: ModuleView;
  confFiles?: string[];
  onSaved: () => void;
  onRegisterGuard?: (guard: UnsavedChangesGuard | null) => void;
}) {
  const { t, tn, locale } = useI18n();
  const sx = useSchemaText();
  const human = useHuman();
  const [advanced, setAdvanced] = useState(false);
  const [items, setItems] = useState<ModuleSetting[] | null>(null);
  const [edits, setEdits] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<UiError | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  useEffect(() => {
    let cancelled = false;
    setItems(null);
    setEdits({});
    setNote(null);
    setError(null);
    setFieldErrors({});
    void api
      .moduleSettings(serverId, module.id)
      .then((s) => {
        if (!cancelled) setItems(s);
      })
      .catch((e) => {
        if (!cancelled) setError(asUiError(e));
      });
    return () => {
      cancelled = true;
    };
  }, [serverId, module.id]);

  async function save(): Promise<boolean> {
    const errors: Record<string, string> = {};
    for (const [key, value] of Object.entries(edits)) {
      const field = moduleField(key, locale, items?.find((item) => item.key === key)?.field);
      if (field && ["int", "float", "range"].includes(field.type)) {
        const number = Number(value);
        const message =
          !value.trim() || !Number.isFinite(number)
            ? t("set.enterNumber")
            : field.type === "int" && !Number.isInteger(number)
            ? t("set.enterInt")
            : field.min !== undefined && number < field.min
            ? t("set.atLeast", { n: field.min })
            : field.max !== undefined && number > field.max
            ? t("set.atMost", { n: field.max })
            : null;
        if (message) errors[key] = message;
      }
    }
    setFieldErrors(errors);
    if (Object.keys(errors).length) return false;
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      const done = await api.moduleSaveSettings(serverId, module.id, edits);
      setEdits({});
      setItems(await api.moduleSettings(serverId, module.id));
      if (done.length) {
        onSaved();
        setNote(t("mod.saved", { n: done.length }));
      }
      return true;
    } catch (e) {
      setError(asUiError(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  const dirty = Object.keys(edits).length > 0;

  useEffect(() => {
    if (dirty) {
      onRegisterGuard?.({
        isDirty: () => Object.keys(edits).length > 0,
        save: () => save(),
        discard: () => {
          setEdits({});
          setFieldErrors({});
          setNote(null);
        },
      });
    } else {
      onRegisterGuard?.(null);
    }
    return () => onRegisterGuard?.(null);
  }, [dirty, edits, onRegisterGuard]);

  const edit = (key: string, value: string) =>
    setEdits((previous) => {
      const next = { ...previous };
      if (value === items?.find((item) => item.key === key)?.value) delete next[key];
      else next[key] = value;
      return next;
    });

  const available =
    items?.filter(
      (s) =>
        s.key !== moduleEnableKey(module.id) &&
        !["CoACustomRaces.DisabledRaceIds", "CoACustomRaces.DisabledRaceCatalogSha256", "PBC.DefaultConnection"].includes(s.key) &&
        !retiredModuleKeys.has(s.key)
    ) ?? [];

  // Dynamic third-party plugins have no curated catalog field definitions: show their non-hidden settings immediately.
  const hasCuratedSchema = available.some((s) => Boolean(moduleField(s.key, locale, s.field)));
  const advancedCount = hasCuratedSchema
    ? available.filter(
        (s) =>
          !auctionWeightKey(s.key) &&
          (!moduleField(s.key, locale, s.field) || moduleField(s.key, locale, s.field)?.advanced)
      ).length
    : 0;

  const visible = available.filter((s) => {
    if (module.id === "ah-bot" && auctionWeightKey(s.key)) return false;
    const field = moduleField(s.key, locale, s.field);
    if (hasCuratedSchema && !advanced && !query.trim() && (!field || field.advanced)) return false;
    const title = field ? (s.field ? field.title : sx.title({ key: s.key, title: field.title })) : s.key;
    const description = field
      ? s.field
        ? field.description
        : sx.description({ key: s.key, description: field.description })
      : s.doc;
    return `${title} ${description} ${s.key}`.toLocaleLowerCase(locale).includes(query.trim().toLocaleLowerCase(locale));
  });

  return (
    <div className="mt-3 border-t border-line pt-3">
      {items === null && !error && <Loader2 className="h-4 w-4 animate-spin text-muted" aria-hidden />}
      {module.id === "npc-enchanter" && (
        <div className="mb-4 space-y-2 text-sm text-muted">
          <p>{t("mod.enchanter.add")}</p>
          <p>{t("mod.enchanter.remove")}</p>
        </div>
      )}
      {module.id === "ah-bot" && (
        <div className="mb-4 space-y-2 text-sm text-muted">
          <p>{t("mod.ahbot.setup")}</p>
        </div>
      )}
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        {available.length >= 10 && (
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            aria-label={t("set.search")}
            placeholder={t("set.search")}
            className="min-w-[200px] flex-1 rounded-md border border-line bg-bg px-3 py-2 text-sm outline-none focus:border-gold"
          />
        )}
        {confFiles && confFiles.length > 0 && (
          <Button
            size="sm"
            variant="ghost"
            onClick={() => void api.previewOpenPluginConf(serverId, confFiles[0])}
            className="h-8 border border-line text-xs"
          >
            <FileText className="mr-1.5 h-3.5 w-3.5" aria-hidden />
            {t("mod.openConf")}
          </Button>
        )}
      </div>
      {advancedCount > 0 && (
        <label className="mb-3 flex items-center gap-2 text-sm text-muted">
          <input type="checkbox" checked={advanced} onChange={(e) => setAdvanced(e.target.checked)} />
          {t("set.advanced", { n: advancedCount })}
        </label>
      )}
      {module.id === "ah-bot" && (
        <AuctionTypes
          items={available}
          edits={edits}
          busy={busy}
          query={query}
          errors={fieldErrors}
          onChange={(changes) =>
            setEdits((previous) => {
              const next = { ...previous };
              for (const [key, value] of Object.entries(changes)) {
                if (value === items?.find((item) => item.key === key)?.value) delete next[key];
                else next[key] = value;
              }
              return next;
            })
          }
        />
      )}
      {items && !visible.length && !available.some((s) => module.id === "ah-bot" && auctionWeightKey(s.key)) && (
        <p className="py-3 text-sm text-muted">{t(available.length ? "all.none" : "mod.noSettings")}</p>
      )}
      <ul className="divide-y divide-line">
        {visible.map((s) => {
          const field = moduleField(s.key, locale, s.field);
          const title = field ? (s.field ? field.title : sx.title({ key: s.key, title: field.title })) : s.key;
          const description = field
            ? s.field
              ? field.description
              : sx.description({ key: s.key, description: field.description })
            : s.doc;
          const value = edits[s.key] ?? s.value;
          const normalized = canonicalModuleValue(s.key, value);
          const options = field?.options ?? [];
          const bool =
            field?.type === "bool" ||
            /^(true|false)$/i.test(normalized) ||
            (/^(0|1)$/.test(normalized) && /(?:\.Enable(?:d)?$|Enable\/Disable)/i.test(s.key + " " + s.doc));
          const on = /^(1|true|yes|on)$/i.test(normalized);
          const id = `${module.id}-${s.key}`;
          const controlClass =
            "selectable w-56 rounded-md border border-line bg-bg px-3 py-2 text-sm outline-none focus:border-gold";
          return (
            <li key={s.key} className="py-2.5">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="selectable text-sm font-medium">
                  <label htmlFor={id}>{title}</label>
                  {s.key in edits && <span className="ml-2 text-xs text-gold">{t("set.changed")}</span>}
                </div>
                {bool ? (
                  <button
                    id={id}
                    role="switch"
                    aria-checked={on}
                    disabled={busy}
                    onClick={() =>
                      edit(
                        s.key,
                        /^(true|false)$/i.test(canonicalModuleValue(s.key, s.value)) ? String(!on) : on ? "0" : "1"
                      )
                    }
                    className={cn("relative h-7 w-14 cursor-pointer rounded-full", on ? "bg-gold" : "bg-white/15")}
                  >
                    <span className={cn("absolute left-1 top-1 h-5 w-5 rounded-full bg-white transition-transform", on && "translate-x-7")} />
                    <span className="sr-only">{t(on ? "set.on" : "set.off")}</span>
                  </button>
                ) : options.length ? (
                  <select id={id} value={normalized} disabled={busy} onChange={(e) => edit(s.key, e.target.value)} className={controlClass}>
                    {!options.some((o) => String(o.value) === normalized) && <option value={normalized}>{normalized}</option>}
                    {options.map((o) => (
                      <option key={String(o.value)} value={String(o.value)}>
                        {sx.option(s.key, o)}
                      </option>
                    ))}
                  </select>
                ) : field?.type === "range" ? (
                  <div className="flex w-56 items-center gap-3">
                    <input
                      id={id}
                      type="range"
                      min={field.min}
                      max={field.max}
                      step={field.step}
                      value={Number(normalized)}
                      disabled={busy}
                      onChange={(e) => edit(s.key, e.target.value)}
                      aria-valuetext={`${Math.round(Number(normalized) * 100)}%`}
                      className="min-w-0 flex-1 accent-gold"
                    />
                    <output htmlFor={id} className="w-12 text-right text-sm">
                      {Math.round(Number(normalized) * 100)}%
                    </output>
                  </div>
                ) : (
                  <input
                    id={id}
                    type={field?.type === "int" || field?.type === "float" ? "number" : "text"}
                    min={field?.min}
                    max={field?.max}
                    step={field?.type === "float" ? "any" : 1}
                    value={value}
                    disabled={busy}
                    onChange={(e) => edit(s.key, e.target.value)}
                    className={controlClass}
                  />
                )}
              </div>
              {description && <p className="mt-1 text-sm text-muted">{description}</p>}
              {fieldErrors[s.key] && (
                <p className="mt-1 text-sm text-bad" role="alert">
                  {fieldErrors[s.key]}
                </p>
              )}
              {(advanced || !hasCuratedSchema) && <p className="selectable mt-1 text-xs text-muted/70">{s.key}</p>}
              {s.default !== null && (edits[s.key] ?? s.value) !== s.default && (
                <button
                  disabled={busy}
                  className="mt-1 cursor-pointer text-xs text-muted underline hover:text-ink"
                  onClick={() => edit(s.key, s.default ?? "")}
                >
                  {t("mod.default", { v: s.default })}
                </button>
              )}
            </li>
          );
        })}
      </ul>
      {available.length > 0 && (
        <div className="mt-3 flex items-center gap-3">
          <Button size="sm" variant="primary" disabled={!dirty || busy} onClick={() => void save()}>
            {busy && <Loader2 className="h-4 w-4 animate-spin" aria-hidden />}
            {t("acc.save")}
          </Button>
          {dirty && (
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={() => {
                setEdits({});
                setFieldErrors({});
                setNote(null);
              }}
            >
              {t("set.discard")}
            </Button>
          )}
          {note && (
            <span className="text-sm text-ok" role="status">
              {note}
            </span>
          )}
        </div>
      )}
      {error && (
        <p className="mt-2 text-sm text-bad" role="alert">
          {error.human ? human(error.human).message : error.technical}
        </p>
      )}
      {dirty && (
        <div className="fixed bottom-0 left-60 right-0 z-40 flex items-center justify-between border-t border-line bg-[#0b0c0e]/95 px-10 py-3 shadow-lg">
          <span className="text-sm text-muted">{tn("set.unsaved", Object.keys(edits).length)}</span>
          <div className="flex gap-2">
            <Button
              variant="ghost"
              size="sm"
              disabled={busy}
              onClick={() => {
                setEdits({});
                setFieldErrors({});
                setNote(null);
              }}
            >
              {t("set.discard")}
            </Button>
            <Button variant="primary" size="sm" disabled={busy} onClick={() => void save()}>
              {busy && <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />}
              {t("acc.save")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
