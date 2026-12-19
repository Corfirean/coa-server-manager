import { CheckCircle2, Loader2, Square, Terminal, XCircle } from "lucide-react";
import type { BuildCpuProfile, BuildResult } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";
import { useI18n } from "@/i18n";
import { stageLabel, type BuildProgressState, type OperationProgressState } from "./types";

export function BuildConsoleTab({
  clang,
  building,
  cancelling,
  buildProgress,
  buildResult,
  buildLogs,
  installing,
  activeInstall,
  cpuProfile,
  onChangeCpuProfile,
  onCancelBuild,
  onInstallClick,
}: {
  clang: boolean;
  building: boolean;
  cancelling: boolean;
  buildProgress: BuildProgressState | null;
  buildResult: BuildResult | null;
  buildLogs: string[];
  installing: boolean;
  activeInstall: OperationProgressState | null;
  cpuProfile: BuildCpuProfile;
  onChangeCpuProfile: (profile: BuildCpuProfile) => void;
  onCancelBuild: () => void;
  onInstallClick: () => void;
}) {
  const { t } = useI18n();

  const etaSeconds =
    buildProgress?.compiled_files &&
    buildProgress.total_files &&
    buildProgress.compiled_files > 0 &&
    buildProgress.total_files > buildProgress.compiled_files &&
    buildProgress.elapsedSeconds > 1
      ? Math.max(
          1,
          Math.round(
            (buildProgress.elapsedSeconds / buildProgress.compiled_files) *
              (buildProgress.total_files - buildProgress.compiled_files)
          )
        )
      : null;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-line bg-card/40 px-3 py-2 text-xs">
        <div className="flex items-center gap-2">
          <span className="text-muted">{t("mod.build.cpuProfile")}</span>
          {(["background", "balanced", "max"] as const).map((profile) => (
            <button
              key={profile}
              type="button"
              disabled={building}
              onClick={() => onChangeCpuProfile(profile)}
              className={cn(
                "rounded border px-2 py-0.5 text-xs transition-colors",
                cpuProfile === profile ? "border-gold/50 bg-gold/15 text-gold" : "border-line text-muted hover:text-ink"
              )}
            >
              {t(`mod.build.profile.${profile}`)}
            </button>
          ))}
        </div>
        {building && (
          <Button size="sm" variant="ghost" disabled={cancelling} onClick={onCancelBuild} className="h-7 border border-bad/40 text-xs text-bad hover:bg-bad/10">
            <Square className="mr-1.5 h-3 w-3 fill-bad" aria-hidden />
            {cancelling ? t("mod.build.cancelling") : t("mod.build.cancelBtn")}
          </Button>
        )}
      </div>

      {building && buildProgress && (
        <Card className="space-y-3 border border-gold/40 bg-gold/5 p-4 shadow-lg">
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
            <div className="flex items-center gap-2">
              <Loader2 className="h-4 w-4 animate-spin text-gold" aria-hidden />
              <span className="font-semibold text-ink">{stageLabel(buildProgress.step, t)}</span>
              <span className="text-zinc-300">— {buildProgress.current_file ? buildProgress.current_file : buildProgress.message}</span>
            </div>
            <div className="flex items-center gap-2 font-mono">
              {buildProgress.compiled_files != null && buildProgress.total_files != null && (
                <span className="text-zinc-300">
                  {t("mod.build.filesProgress", { done: buildProgress.compiled_files, total: buildProgress.total_files })}
                </span>
              )}
              <span className="font-bold text-gold">{buildProgress.progress_pct}%</span>
              <span className="text-zinc-400">({buildProgress.elapsedSeconds.toFixed(1)}s)</span>
              {etaSeconds !== null && <span className="text-zinc-400">{t("mod.build.eta", { s: etaSeconds })}</span>}
            </div>
          </div>

          <div className="h-2 w-full overflow-hidden rounded-full border border-line/40 bg-black/60">
            <div
              className="h-full bg-gradient-to-r from-amber-500 via-yellow-400 to-amber-300 transition-all duration-300 ease-out"
              style={{ width: `${Math.max(5, Math.min(100, buildProgress.progress_pct))}%` }}
            />
          </div>

          <div className="flex items-center justify-between border-t border-line/30 pt-1 text-[11px] text-zinc-400">
            <span>{t("mod.build.engineNote")}</span>
            <span>{t("mod.build.progressNote")}</span>
          </div>
        </Card>
      )}

      {buildResult && (
        <Card className={cn("border p-4", buildResult.success ? "border-ok/40 bg-ok/5" : "border-bad/40 bg-bad/5")}>
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              {buildResult.success ? <CheckCircle2 className="h-5 w-5 text-ok" aria-hidden /> : <XCircle className="h-5 w-5 text-bad" aria-hidden />}
              <div>
                <h4 className="text-sm font-semibold text-ink">
                  {buildResult.display_name || buildResult.module_name} ({buildResult.duration_seconds.toFixed(1)}s)
                </h4>
                <p className="text-xs text-muted">
                  {buildResult.success
                    ? buildResult.dll_sha256
                      ? `Package Qualified: ${buildResult.dll_sha256.substring(0, 24)}...`
                      : "Package Qualified"
                    : `Build failed with ${buildResult.errors.length} diagnostic error(s)`}
                </p>
              </div>
            </div>

            {buildResult.success && (
              <Button size="sm" variant="primary" onClick={onInstallClick} disabled={installing}>
                {installing && <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" aria-hidden />}
                {installing ? t("mod.install.installingBtn") : t("mod.installToRealm")}
              </Button>
            )}
          </div>

          {activeInstall && (
            <div className="mt-3 space-y-2 border-t border-line/40 pt-3 text-xs">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="flex items-center gap-2 font-medium text-gold">
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden />
                  {stageLabel(activeInstall.progress.stage, t)}
                  {activeInstall.progress.current_step != null && activeInstall.progress.total_steps != null && (
                    <span className="font-mono text-zinc-300">
                      ({t("mod.install.stepOf", { cur: activeInstall.progress.current_step, total: activeInstall.progress.total_steps })})
                    </span>
                  )}
                </span>
                <span className="font-mono text-zinc-300">
                  {activeInstall.progress.progress_pct}% · {activeInstall.elapsedSeconds.toFixed(1)}s
                </span>
              </div>
              {activeInstall.progress.detail && (
                <p className="truncate font-mono text-[11px] text-muted">{activeInstall.progress.detail}</p>
              )}
              <div className="h-1.5 w-full overflow-hidden rounded-full bg-black/50">
                <div
                  className="h-full bg-gradient-to-r from-amber-500 via-yellow-400 to-amber-300 transition-all duration-300"
                  style={{ width: `${Math.max(5, Math.min(100, activeInstall.progress.progress_pct))}%` }}
                />
              </div>
            </div>
          )}

          {buildResult.errors.length > 0 && (
            <div className="mt-3 space-y-1">
              <h5 className="text-xs font-semibold uppercase text-bad">
                {clang ? "clang Compiler / Linker Errors:" : "MSVC Compiler / Linker Errors:"}
              </h5>
              <ul className="space-y-1.5 text-xs">
                {buildResult.errors.map((err, i) => (
                  <li key={i} className="rounded bg-black/40 p-2 font-mono text-bad">
                    <div>
                      [{err.error_code}] {err.file}:{err.line} - {err.message}
                    </div>
                    {err.actionable_resolution && <div className="mt-1 font-sans text-[11px] text-zinc-300">➜ {err.actionable_resolution}</div>}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </Card>
      )}

      <div className="rounded border border-line bg-black/80 p-4 font-mono text-xs text-zinc-300">
        <div className="mb-2 flex items-center justify-between border-b border-zinc-800 pb-2 text-zinc-400">
          <span className="flex items-center gap-2">
            <Terminal className="h-4 w-4" aria-hidden />
            {clang ? "clang / CMake Build Output" : "MSVC / CMake Build Output"}
          </span>
          <span>{buildLogs.length}</span>
        </div>
        <pre className="max-h-96 select-text overflow-y-auto whitespace-pre-wrap pr-2 leading-relaxed">
          {buildLogs.length === 0 ? t("mod.build.noLogs") : buildLogs.join("\n")}
        </pre>
      </div>
    </div>
  );
}
