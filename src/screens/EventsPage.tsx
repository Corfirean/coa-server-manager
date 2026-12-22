import { useCallback, useEffect, useRef, useState } from "react";
import { Loader2, Play, RefreshCw, Square } from "lucide-react";
import { api, asUiError, type EventChoice, type EventGroup, type EventsView, type RealmMode, type UiError } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useHuman, useT, type Key } from "@/i18n";
import { cn } from "@/lib/utils";

const GROUPS: { id: EventGroup; label: Key }[] = [
  { id: "holidays", label: "events.holidays" },
  { id: "darkmoon", label: "events.darkmoon" },
  { id: "battlegrounds", label: "events.battlegrounds" },
  { id: "world", label: "events.world" },
  { id: "coa", label: "events.coa" },
];

const CHOICES: { id: EventChoice; label: Key }[] = [
  { id: "calendar", label: "events.calendar" },
  { id: "off", label: "events.off" },
  { id: "always", label: "events.always" },
];

const REALM_NAMES: Record<RealmMode, string> = { coa: "Conquest of Azeroth", wildcard: "Wildcard", reborn: "Warcraft Reborn" };

export function EventsPage({ serverId }: { serverId: string }) {
  const t = useT();
  const human = useHuman();
  const [realms, setRealms] = useState<RealmMode[]>(["coa"]);
  const [realm, setRealm] = useState<RealmMode | null>(null);
  const [view, setView] = useState<EventsView | null>(null);
  const [filter, setFilter] = useState("");
  const [busy, setBusy] = useState<number | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [restartNeeded, setRestartNeeded] = useState(false);
  // Answers for a realm that is no longer shown are dropped.
  const shown = useRef<RealmMode | null>(null);

  useEffect(() => {
    let alive = true;
    void api.realmProfiles(serverId)
      .then((p) => {
        if (!alive) return;
        setRealms((["coa", "wildcard", "reborn"] as const).filter((m) => m === "coa" || (m === "wildcard" ? p.wildcard_created : p.reborn_created)));
        setRealm(p.active);
      })
      .catch(() => { if (alive) setRealm("coa"); });
    return () => { alive = false; };
  }, [serverId]);

  const load = useCallback(async (mode: RealmMode) => {
    try {
      const next = await api.events(serverId, mode);
      if (shown.current !== mode) return;
      setView(next);
      setError(null);
      if (!next.worldRunning) setRestartNeeded(false);
    } catch (e) {
      if (shown.current === mode) setError(asUiError(e));
    }
  }, [serverId]);

  useEffect(() => {
    if (!realm) return;
    shown.current = realm;
    setView(null);
    setError(null);
    setNote(null);
    setRestartNeeded(false);
    void load(realm);
  }, [realm, load]);

  async function act(id: number, work: (mode: RealmMode) => Promise<string>) {
    if (!realm) return;
    setBusy(id);
    setError(null);
    setNote(null);
    try {
      const message = await work(realm);
      await load(realm);
      setNote(message);
    } catch (e) {
      await load(realm);
      setError(asUiError(e));
    } finally {
      setBusy(null);
    }
  }

  const choose = (id: number, choice: EventChoice) =>
    act(id, async (mode) => {
      const effect = await api.eventChoice(serverId, mode, id, choice);
      if (effect === "restart") setRestartNeeded(true);
      return t(effect === "now" ? "events.savedNow" : effect === "restart" ? "events.savedRestart" : "events.savedNextStart");
    });

  const run = (id: number, start: boolean) =>
    act(id, async (mode) => {
      await api.eventRun(serverId, mode, id, start);
      return t(start ? "events.started" : "events.stopped");
    });

  const wanted = filter.trim().toLowerCase();
  const visible = view?.events.filter((e) => e.name.toLowerCase().includes(wanted)) ?? [];

  return (
    <div className="max-w-4xl">
      <h1 className="text-2xl font-semibold">{t("events.title")}</h1>
      <p className="mt-1 text-muted">{t("q.events")}</p>
      <p className="mt-3 text-sm text-muted">{t("events.hint")}</p>

      <div className="mt-4 flex flex-wrap items-center gap-2">
        {realms.length > 1 && (
          <select
            className="rounded-md border border-line bg-card px-3 py-2 text-sm"
            value={realm ?? ""}
            disabled={busy !== null}
            aria-label={t("events.realm")}
            onChange={(e) => setRealm(e.target.value as RealmMode)}
          >
            {realms.map((m) => <option key={m} value={m}>{REALM_NAMES[m]}</option>)}
          </select>
        )}
        <input
          className="min-w-0 flex-1 rounded-md border border-line bg-bg px-3 py-2 text-sm outline-none focus:border-gold"
          value={filter}
          placeholder={t("events.search")}
          aria-label={t("events.search")}
          onChange={(e) => setFilter(e.target.value)}
        />
        <Button size="sm" variant="ghost" disabled={busy !== null || !realm} onClick={() => realm && void load(realm)}>
          <RefreshCw className="h-4 w-4" aria-hidden />
          {t("events.refresh")}
        </Button>
      </div>

      <div className="sticky top-0 z-10" role="status">
        {note && <p className="mt-3 rounded-md border border-line bg-card-2 px-4 py-2.5 text-sm">{note}</p>}
        {restartNeeded && <p className="mt-3 rounded-md border border-warn/40 bg-card-2 px-4 py-2.5 text-sm text-warn">{t("events.restartNeeded")}</p>}
        {error && (
          <div className="mt-3 rounded-md border border-bad/40 bg-card-2 px-4 py-2.5 text-sm" role="alert">
            <p className="text-bad">{human(error.human).title}</p>
            <p className="mt-1 text-muted">{error.technical}</p>
          </div>
        )}
      </div>

      {!view && !error && (
        <p className="mt-6 flex items-center gap-2 text-sm text-muted">
          <Loader2 className="h-4 w-4 animate-spin" aria-hidden />
          {t("events.loading")}
        </p>
      )}

      {view && GROUPS.map((group) => {
        const events = visible.filter((e) => e.group === group.id);
        if (events.length === 0) return null;
        return (
          <Card key={group.id} className="mt-6 p-6">
            <h2 className="font-semibold">{t(group.label)}</h2>
            <ul className="mt-2 divide-y divide-line">
              {events.map((event) => {
                const active = view.active.includes(event.id);
                return (
                  <li key={event.id} className="flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5">
                    <span className="min-w-48 flex-1 text-sm">
                      {event.name}
                      {active && <span className="ml-2 rounded bg-gold/15 px-1.5 py-0.5 text-xs text-gold">{t("events.active")}</span>}
                      {!event.canRestore && <span className="mt-0.5 block text-xs text-warn">{t("events.noOriginal")}</span>}
                    </span>
                    {busy === event.id && <Loader2 className="h-4 w-4 animate-spin text-muted" aria-hidden />}
                    <div className="flex overflow-hidden rounded-md border border-line" role="group" aria-label={event.name}>
                      {CHOICES.filter((c) => c.id !== "always" || event.canForce).map((c) => (
                        <button
                          key={c.id}
                          className={cn(
                            "cursor-pointer px-3 py-1.5 text-sm transition-colors disabled:pointer-events-none disabled:opacity-45",
                            event.choice === c.id ? "bg-gold text-[#17130a]" : "text-muted hover:bg-white/5 hover:text-ink",
                          )}
                          aria-pressed={event.choice === c.id}
                          disabled={busy !== null || (c.id === "calendar" && !event.canRestore)}
                          onClick={() => { if (event.choice !== c.id) void choose(event.id, c.id); }}
                        >
                          {t(c.label)}
                        </button>
                      ))}
                    </div>
                    {view.worldRunning && (
                      <Button
                        size="sm"
                        variant="ghost"
                        className="w-32"
                        disabled={busy !== null || (!active && event.choice === "off")}
                        onClick={() => void run(event.id, !active)}
                      >
                        {active ? <Square className="h-3.5 w-3.5" aria-hidden /> : <Play className="h-3.5 w-3.5" aria-hidden />}
                        {t(active ? "events.stopNow" : "events.startNow")}
                      </Button>
                    )}
                  </li>
                );
              })}
            </ul>
          </Card>
        );
      })}
      {view && visible.length === 0 && <p className="mt-6 text-sm text-muted">{t("events.none")}</p>}
    </div>
  );
}
