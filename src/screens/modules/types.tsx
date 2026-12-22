import { useEffect, useRef, type ComponentType, type ReactNode } from "react";
import {
  AlertTriangle,
  Ban,
  Bot,
  CheckCircle2,
  Clock,
  Flame,
  Gavel,
  Plug,
  Puzzle,
  Scaling,
  Snowflake,
  Sparkles,
  Star,
  Swords,
  Users,
  type LucideProps,
} from "lucide-react";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";
import { useI18n, type Key } from "@/i18n";
import type { CoaCompatibilityStatus } from "@/lib/api";

export type TabId = "installed" | "catalog" | "builds" | "toolchain" | "github";
export type CatalogFilter = "all" | "verified" | "ready" | "community" | "incompatible";

export interface BuildProgressState {
  step: string;
  progress_pct: number;
  message: string;
  elapsedSeconds: number;
  compiled_files?: number | null;
  total_files?: number | null;
  current_file?: string | null;
}

export interface OperationProgressState {
  moduleId: string;
  displayName: string;
  progress: import("@/lib/api").ModuleOperationProgress;
  startedAt: number;
  elapsedSeconds: number;
}

const STAGE_KEYS: Record<string, Key> = {
  CHECKING: "mod.stage.CHECKING",
  ANALYZING: "mod.stage.ANALYZING",
  FETCHING: "mod.stage.FETCHING",
  PREPARING: "mod.stage.PREPARING",
  STAGING: "mod.stage.STAGING",
  CONFIGURING: "mod.stage.CONFIGURING",
  COMPILING: "mod.stage.COMPILING",
  LINKING: "mod.stage.LINKING",
  QUALIFYING: "mod.stage.QUALIFYING",
  PACKAGING: "mod.stage.PACKAGING",
  BACKING_UP: "mod.stage.BACKING_UP",
  STARTING_DB: "mod.stage.STARTING_DB",
  APPLYING_SQL: "mod.stage.APPLYING_SQL",
  INSTALLING: "mod.stage.INSTALLING",
  DONE: "mod.stage.DONE",
};

export function stageLabel(
  stage: string,
  t: (key: Key, vars?: Record<string, string | number>) => string
): string {
  const key = STAGE_KEYS[stage];
  return key ? t(key) : stage;
}

export interface VerifiedCatalogModule {
  id: string;
  name: string;
  repo: string;
  category: "official" | "utility" | "economy" | "social" | "profession" | "scaling";
  description: { ru: string; en: string };
  qualification: "OPTIMIZED_COA" | "OFFICIAL_CORE" | "INSTALL_VERIFIED" | "LINK_VERIFIED" | "BUILT";
  tier: string;
  verificationLevel: string;
  notes: { ru: string; en: string };
  sqlRequired: boolean;
  canInstall: boolean;
  isOfficial?: boolean;
  icon?: string;
}

export const OFFICIAL_IDS = new Set([
  "companions",
  "content-scaling",
  "tbc-content",
  "wotlk-content",
  "ah-bot",
  "npc-buffer",
  "congrats-on-level",
  "npc-enchanter",
  "playerbots",
  "custom-races",
  "time-is-time",
  "mod-pbc",
  "client-compat",
]);

export const VERIFIED_CATALOG: VerifiedCatalogModule[] = [
  {
    id: "companions",
    name: "CoA Companions",
    repo: "https://github.com/Corfirean/mod-coa-playerbots",
    category: "official",
    description: {
      ru: "Боты-компаньоны для групп, подземелий и гильдии.",
      en: "Companion bots for groups, dungeons and your guild.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Оптимизированный модуль ботов-компаньонов для сервера. Взаимоисключение со SQUID's Playerbots.",
      en: "Optimized companion bots module for server. Mutually exclusive with Playerbots.",
    },
    sqlRequired: false,
    canInstall: true,
    isOfficial: true,
    icon: "bot",
  },
  {
    id: "content-scaling",
    name: "Content Scaling",
    repo: "https://github.com/Corfirean/mod-coa-content-scaling",
    category: "official",
    description: {
      ru: "Подстраивает подземелья и рейды под вашу группу, есть соло-режимы.",
      en: "Scales dungeons and raids to your group, with solo modes.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Оптимизированный модуль динамического масштабирования подземелий.",
      en: "Optimized dynamic dungeon scaling module.",
    },
    sqlRequired: false,
    canInstall: true,
    isOfficial: true,
    icon: "scaling",
  },
  {
    id: "tbc-content",
    name: "TBC Content",
    repo: "https://github.com/Corfirean/mod-coa-content-scaling",
    category: "official",
    description: {
      ru: "Подземелья и рейды Запределья, подогнанные под ваши уровни.",
      en: "Outland dungeons and raids, scaled to your level range.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Content Pack",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Оптимизированный пакет контента Burning Crusade для Content Scaling.",
      en: "Optimized Burning Crusade content pack for Content Scaling.",
    },
    sqlRequired: false,
    canInstall: true,
    isOfficial: true,
    icon: "tbc",
  },
  {
    id: "wotlk-content",
    name: "WotLK Content",
    repo: "https://github.com/Corfirean/mod-coa-content-scaling",
    category: "official",
    description: {
      ru: "Подземелья и рейды Нордскола, подогнанные под ваши уровни.",
      en: "Northrend dungeons and raids, scaled to your level range.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Content Pack",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Оптимизированный пакет контента Wrath of the Lich King для Content Scaling.",
      en: "Optimized Wrath of the Lich King content pack for Content Scaling.",
    },
    sqlRequired: false,
    canInstall: true,
    isOfficial: true,
    icon: "wotlk",
  },
  {
    id: "playerbots",
    name: "SQUID's Playerbots",
    repo: "https://github.com/Zyth45/mod-playerbots",
    category: "official",
    description: {
      ru: "Альтернативная система ботов со случайными ботами и полным ИИ.",
      en: "An alternative bot system with random bots and full AI.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Оптимизированная система случайных ботов SQUID. Взаимоисключение с CoA Companions.",
      en: "Optimized SQUID random bots system. Mutually exclusive with CoA Companions.",
    },
    sqlRequired: true,
    canInstall: true,
    isOfficial: true,
    icon: "swords",
  },
  {
    id: "mod-pbc",
    name: "Playerbot Characters",
    repo: "https://github.com/deseven/mod-pbc",
    category: "official",
    description: {
      ru: "Подключает языковые модели (LLM) к ботам CoA Companions и SQUID Playerbots: живые диалоги, характеры и долгосрочная память.",
      en: "Connects LLMs to CoA Companions and SQUID Playerbots for natural dialogue, distinct personalities, and persistent memory.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Отдельный модуль, совместим с обоими типами ботов. После включения настройте подключение к OpenAI-совместимому API или локальной модели.",
      en: "A module of its own, compatible with both bot systems. Configure an OpenAI-compatible or local model endpoint after enabling.",
    },
    sqlRequired: true,
    canInstall: true,
    isOfficial: true,
    icon: "bot",
  },
  {
    id: "custom-races",
    name: "Custom Races",
    repo: "https://github.com/Corfirean/azerothcore-wotlk-coa",
    category: "official",
    description: {
      ru: "Пользовательские расы (Esteria и другие) с расширенной внешностью и патчем клиента.",
      en: "Playable custom races (Esteria and additional races) with extended appearances.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Client Patch",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Оптимизированный модуль рас CoA. Требуется клиентский MPQ-патч.",
      en: "Optimized CoA custom races module. Requires client MPQ patch.",
    },
    sqlRequired: true,
    canInstall: true,
    isOfficial: true,
    icon: "races",
  },
  {
    id: "time-is-time",
    name: "TimeIsTime",
    repo: "https://github.com/Corfirean/azerothcore-wotlk-coa",
    category: "official",
    description: {
      ru: "Настройка скорости смены дня и ночи и начального времени игрового мира.",
      en: "Adjust the day and night cycle speed and starting game time.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Оптимизированный модуль синхронизации игрового времени с сервером.",
      en: "Optimized world time synchronization module.",
    },
    sqlRequired: false,
    canInstall: true,
    isOfficial: true,
    icon: "sparkles",
  },
  {
    id: "npc-buffer",
    name: "NPC Buffer",
    repo: "https://github.com/azerothcore/mod-npc-buffer",
    category: "utility",
    description: {
      ru: "NPC-баффер для наложения положительных эффектов, снятия усталости и лечения персонажей.",
      en: "NPC buff master offering spells, resurrection sickness removal, and player restoration.",
    },
    qualification: "INSTALL_VERIFIED",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "L0-L4 PASS, L6 PASS",
    notes: {
      ru: "Сборка, связывание и динамическая загрузка в реалм подтверждены. Требуется импорт SQL.",
      en: "Compilation, linking and dynamic realm load verified. Requires SQL migration.",
    },
    sqlRequired: true,
    canInstall: true,
    icon: "plug",
  },
  {
    id: "ah-bot",
    name: "Auction House Bot",
    repo: "https://github.com/Corfirean/azerothcore-wotlk-coa/tree/coa-bots/modules/mod-ah-bot-plus",
    category: "official",
    description: {
      ru: "Наполняет аукцион реалистичными настраиваемыми лотами.",
      en: "Fills the auction house with realistic, adjustable listings.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Оптимизированный модуль аукциона виртуальных персонажей для CoA.",
      en: "Optimized virtual characters auction house module for CoA.",
    },
    sqlRequired: false,
    canInstall: true,
    isOfficial: true,
    icon: "gavel",
  },
  {
    id: "congrats-on-level",
    name: "Congrats On Level",
    repo: "https://github.com/azerothcore/mod-congrats-on-level",
    category: "social",
    description: {
      ru: "Анимации, салюты и оповещения в чат при повышении уровня игрока.",
      en: "Server-wide or local celebrations, fireworks and announcements on level up.",
    },
    qualification: "INSTALL_VERIFIED",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "L0-L4 PASS, L6 PASS",
    notes: {
      ru: "Полный жизненный цикл динамического плагина проверен на CoA Plugin SDK.",
      en: "Full lifecycle verified against CoA Plugin SDK.",
    },
    sqlRequired: false,
    canInstall: true,
    icon: "sparkles",
  },
  {
    id: "npc-enchanter",
    name: "NPC Enchanter",
    repo: "https://github.com/azerothcore/mod-npc-enchanter",
    category: "official",
    description: {
      ru: "НПС, который зачаровывает ваше снаряжение.",
      en: "An NPC that enchants your gear for you.",
    },
    qualification: "OPTIMIZED_COA",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "PRODUCTION_SUPPORTED",
    notes: {
      ru: "Оптимизированный модуль зачарования экипировки у НПС для CoA.",
      en: "Optimized NPC equipment enchanting module for CoA.",
    },
    sqlRequired: false,
    canInstall: true,
    isOfficial: true,
    icon: "sparkles",
  },
  {
    id: "reward-played-time",
    name: "Reward Played Time",
    repo: "https://github.com/azerothcore/mod-reward-played-time",
    category: "social",
    description: {
      ru: "Периодическая выдача наград и валюты игрокам за время, проведённое на сервере.",
      en: "Periodic rewards and tokens granted to players based on active playtime.",
    },
    qualification: "INSTALL_VERIFIED",
    tier: "Tier 1: Dynamic DLL",
    verificationLevel: "L0-L4 PASS, L6 PASS",
    notes: {
      ru: "Сборка и установка подтверждены. Содержит миграции базы данных characters.",
      en: "Build and install verified. Contains characters DB migrations.",
    },
    sqlRequired: true,
    canInstall: true,
    icon: "plug",
  },
];

export const CURATED_CATEGORY: Record<string, string> = {
  companions: "bots",
  playerbots: "bots",
  "content-scaling": "pve",
  "tbc-content": "pve",
  "wotlk-content": "pve",
  "custom-races": "classes",
  "time-is-time": "world",
  "mod-pbc": "bots",
  "npc-buffer": "npc",
  "npc-enchanter": "npc",
  "ah-bot": "economy",
  "congrats-on-level": "progression",
  "reward-played-time": "progression",
};

export function curatedCategory(id: string): string {
  return CURATED_CATEGORY[id] ?? "other";
}

export function cleanModuleName(name: string, id: string): string {
  if (name && (name.length !== 40 || !/^[0-9a-f]+$/i.test(name))) {
    return name;
  }
  if (id === "npc-buffer" || id.includes("npc_buffer") || name.includes("npc_buffer")) return "NPC Buffer";
  if (id === "ah-bot" || id.includes("ah_bot") || name.includes("ah_bot")) return "Auction House Bot";
  if (id === "npc-enchanter" || id.includes("enchanter")) return "NPC Enchanter";
  if (id === "congrats-on-level" || id.includes("congrats")) return "Congrats On Level";
  if (id === "reward-played-time" || id.includes("reward_played")) return "Reward Played Time";
  if (id === "solocraft" || id.includes("solocraft")) return "Solocraft";
  if (id && id.length === 40 && /^[0-9a-f]+$/i.test(id)) return `Module (${id.slice(0, 8)})`;
  return id || name;
}

export function normalizeUrlSlug(url: string): string {
  const clean = url.trim().toLowerCase().replace(/^https?:\/\/github\.com\//, "").replace(/\.git$/, "");
  const parts = clean.split("/tree/")[0].split("/");
  return parts.length >= 2 ? `${parts[parts.length - 2]}/${parts[parts.length - 1]}` : clean;
}

export function formatDate(dateStr?: string | null): string {
  if (!dateStr) return "—";
  try {
    const d = new Date(dateStr);
    return d.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
  } catch {
    return dateStr;
  }
}

export const DAY_MS = 86_400_000;

export function isStale(dateStr: string | null | undefined): boolean {
  const t = dateStr ? Date.parse(dateStr) : NaN;
  return !Number.isNaN(t) && Date.now() - t > 2 * 365 * DAY_MS;
}

export type TranslateFn = (key: Key, vars?: Record<string, string | number>) => string;

export function timeAgo(dateStr: string | null | undefined, t: TranslateFn): string {
  if (!dateStr) return "—";
  const ts = Date.parse(dateStr);
  if (Number.isNaN(ts)) return "—";
  const days = Math.max(0, Math.floor((Date.now() - ts) / DAY_MS));
  if (days < 1) return t("mod.cat.today");
  if (days < 31) return t("mod.cat.daysAgo", { n: days });
  if (days < 365) return t("mod.cat.monthsAgo", { n: Math.floor(days / 30) });
  return t("mod.cat.yearsAgo", { n: Math.floor(days / 365) });
}

export function humanizeRawError(raw: string, t: TranslateFn): string {
  if (raw.includes("[NO_LOADER_FOUND]")) return t("mod.err.noLoader");
  if (raw.includes("No C++ (.cpp) source files found") || raw.includes("No C++ (.cpp), SQL")) return t("mod.err.noCpp");
  if (raw.includes("Repository not found") || raw.includes("[REPOSITORY_NOT_FOUND]")) return t("mod.err.repoNotFound");
  if (raw.includes("Failed to locate cached repository sources")) return t("mod.err.cacheMissing");
  if (raw.includes("[REPOSITORY_TOO_LARGE]")) {
    return t("mod.err.repoTooLarge", { detail: raw.replace(/^\[REPOSITORY_TOO_LARGE\]\s*/, "") });
  }
  if (raw.includes("[MODULE_BLOCKED]")) return t("mod.err.blocked", { detail: raw });
  if (raw.includes("[MANUAL_ADAPTER_REQUIRED]")) return t("mod.err.manualAdapter", { detail: raw });
  if (raw.includes("[TOOLCHAIN_ERROR]")) return t("mod.err.toolchain", { detail: raw });
  return raw;
}

export function formatErrorMessage(e: unknown, t: TranslateFn): string {
  if (!e) return t("mod.err.unknown");
  if (typeof e === "string" && e !== "[object Object]") return humanizeRawError(e, t);
  if (e instanceof Error) return humanizeRawError(e.message, t);
  if (typeof e === "object") {
    const obj = e as {
      technical?: unknown;
      human?: { title?: unknown; message?: unknown };
      message?: unknown;
      error?: unknown;
      reason?: unknown;
    };
    const raw =
      (typeof obj.technical === "string" && obj.technical !== "[object Object]" && obj.technical) ||
      (obj.human && typeof obj.human.message === "string" && obj.human.message !== "[object Object]" && obj.human.message) ||
      (typeof obj.message === "string" && obj.message !== "[object Object]" && obj.message) ||
      (typeof obj.error === "string" && obj.error !== "[object Object]" && obj.error) ||
      (typeof obj.reason === "string" && obj.reason !== "[object Object]" && obj.reason) ||
      "";
    if (raw) return humanizeRawError(raw, t);
    try {
      const json = JSON.stringify(e);
      if (json && json !== "{}" && json !== "[]") return json;
    } catch {}
  }
  return t("mod.err.unknown");
}

export function GithubMark(props: { className?: string }) {
  return (
    <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden className={props.className}>
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82a7.6 7.6 0 0 1 4 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8z" />
    </svg>
  );
}

const TILES: Record<string, { icon: ComponentType<LucideProps>; from: string; to: string }> = {
  clock: { icon: Clock, from: "from-indigo-400", to: "to-violet-800" },
  bot: { icon: Bot, from: "from-emerald-500", to: "to-teal-700" },
  scaling: { icon: Scaling, from: "from-violet-500", to: "to-indigo-700" },
  plug: { icon: Plug, from: "from-amber-500", to: "to-orange-700" },
  tbc: { icon: Flame, from: "from-lime-500", to: "to-emerald-800" },
  wotlk: { icon: Snowflake, from: "from-sky-400", to: "to-blue-700" },
  gavel: { icon: Gavel, from: "from-yellow-500", to: "to-amber-700" },
  sparkles: { icon: Sparkles, from: "from-fuchsia-500", to: "to-purple-700" },
  swords: { icon: Swords, from: "from-rose-500", to: "to-red-800" },
  races: { icon: Users, from: "from-cyan-500", to: "to-blue-800" },
};
const DEFAULT_TILE = { icon: Puzzle, from: "from-slate-500", to: "to-slate-700" };

const STATUS: Record<string, { label: Key; hint: Key; tone: string }> = {
  soon: { label: "mod.status.soon", hint: "mod.hint.soon", tone: "border-violet-400/50 bg-violet-400/10 text-violet-300" },
  early: { label: "mod.status.early", hint: "mod.hint.early", tone: "border-warn/50 bg-warn/10 text-warn" },
  beta: { label: "mod.status.beta", hint: "mod.hint.beta", tone: "border-sky-400/50 bg-sky-400/10 text-sky-300" },
  release: { label: "mod.status.release", hint: "mod.hint.release", tone: "border-ok/50 bg-ok/10 text-ok" },
};

export function SettingsPanel({ className, children }: { className?: string; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, []);
  return (
    <div ref={ref} className={className}>
      <Card className="border-gold/50 p-5">{children}</Card>
    </div>
  );
}

export function StatusBadge({ status }: { status: string }) {
  const { t } = useI18n();
  const s = STATUS[status] ?? STATUS.release;
  return (
    <span className={cn("shrink-0 rounded-full border px-2 py-0.5 text-[11px] font-medium uppercase tracking-wide", s.tone)} title={t(s.hint)}>
      {t(s.label)}
    </span>
  );
}

export function Tile({ icon, off }: { icon: string; off: boolean }) {
  const tile = TILES[icon] ?? DEFAULT_TILE;
  const Icon = tile.icon;
  return (
    <div
      aria-hidden
      className={cn(
        "flex h-16 w-16 shrink-0 items-center justify-center rounded-2xl bg-gradient-to-br shadow-lg ring-1 ring-white/10 transition",
        tile.from,
        tile.to,
        off && "opacity-40 grayscale"
      )}
    >
      <Icon className="h-8 w-8 text-white drop-shadow" strokeWidth={1.75} />
    </div>
  );
}

export function CoaStatusBadge({ status, conflictReason }: { status: CoaCompatibilityStatus; conflictReason?: string | null }) {
  const { t } = useI18n();
  switch (status) {
    case "Recommended":
      return (
        <span className="flex items-center gap-1 rounded border border-gold/40 bg-gold/15 px-2 py-0.5 text-[11px] font-semibold text-gold shadow-sm">
          <Star className="h-3 w-3 fill-gold text-gold" />
          {t("mod.cat.badgeRecommended")}
        </span>
      );
    case "Verified":
      return (
        <span className="flex items-center gap-1 rounded border border-ok/40 bg-ok/15 px-2 py-0.5 text-[11px] font-medium text-ok shadow-sm">
          <CheckCircle2 className="h-3 w-3 text-ok" />
          {t("mod.cat.badgeVerified")}
        </span>
      );
    case "RequiresAdapter":
      return (
        <span className="flex items-center gap-1 rounded border border-sky-500/40 bg-sky-500/15 px-2 py-0.5 text-[11px] font-medium text-sky-400">
          <Sparkles className="h-3 w-3 text-sky-400" />
          {t("mod.cat.badgeAdapter")}
        </span>
      );
    case "Incompatible":
      return (
        <span className="flex items-center gap-1 rounded border border-warn/40 bg-warn/15 px-2 py-0.5 text-[11px] font-medium text-warn" title={conflictReason || undefined}>
          <AlertTriangle className="h-3 w-3 text-warn" />
          {t("mod.cat.badgeIncompatible")}
        </span>
      );
    case "Blocked":
      return (
        <span className="flex items-center gap-1 rounded border border-bad/50 bg-bad/20 px-2 py-0.5 text-[11px] font-semibold text-bad" title={conflictReason || undefined}>
          <Ban className="h-3 w-3 text-bad" />
          {t("mod.cat.badgeBlocked")}
        </span>
      );
    default:
      return (
        <span className="rounded border border-white/10 bg-white/5 px-2 py-0.5 text-[11px] font-medium text-muted">
          {t("mod.cat.badgeCommunity")}
        </span>
      );
  }
}
