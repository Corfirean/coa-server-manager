import { api, type BuildCpuProfile, type ToolchainStatus } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";
import { useI18n } from "@/i18n";

export function ToolchainTab({
  serverId,
  toolchain,
  clang,
  imagePulling,
  imageError,
  onPullImage,
  cpuProfile,
  onChangeCpuProfile,
  msvcInstalling,
  setMsvcInstalling,
  msvcResult,
  setMsvcResult,
  setToolchain,
}: {
  serverId: string;
  toolchain: ToolchainStatus;
  clang: boolean;
  imagePulling: boolean;
  imageError: string | null;
  onPullImage: () => void;
  cpuProfile: BuildCpuProfile;
  onChangeCpuProfile: (profile: BuildCpuProfile) => void;
  msvcInstalling: boolean;
  setMsvcInstalling: (v: boolean) => void;
  msvcResult: { ready: boolean; restart_required: boolean; message: string } | null;
  setMsvcResult: (v: { ready: boolean; restart_required: boolean; message: string } | null) => void;
  setToolchain: (tc: ToolchainStatus) => void;
}) {
  const { t, locale } = useI18n();

  return (
    <Card className="space-y-4 border-line bg-card/60 p-5">
      <h3 className="text-base font-semibold text-ink">{t("mod.toolchain.title")}</h3>
      <p className="text-xs text-muted">{t("mod.toolchain.subtitle")}</p>

      <div className="space-y-2 text-xs">
        {clang ? (
          <>
            <div className="flex items-center justify-between rounded border border-line p-2.5">
              <span>{locale === "ru" ? "Сборка в Docker" : "Docker build"}</span>
              <span className="font-mono text-muted">
                {toolchain.docker_ok ? (locale === "ru" ? "ГОТОВО" : "READY") : (locale === "ru" ? "НЕТ ДОСТУПА" : "UNAVAILABLE")}
              </span>
            </div>
            <div className="flex items-center justify-between gap-3 rounded border border-line p-2.5">
              <span className="shrink-0">{locale === "ru" ? "Образ сборки" : "Build image"}</span>
              <span className="truncate font-mono text-muted" title={toolchain.builder_image ?? ""}>
                {toolchain.builder_image_present
                  ? (locale === "ru" ? "Загружен" : "Downloaded")
                  : toolchain.builder_image
                    ? (locale === "ru" ? "Не загружен" : "Not downloaded")
                    : "NOT FOUND"}
              </span>
            </div>
            <div className="flex items-center justify-between rounded border border-line p-2.5">
              <span>CoA Plugin SDK Directory</span>
              <span className="font-mono text-muted">{toolchain.sdk_dir || "NOT FOUND"}</span>
            </div>
            <div className="flex items-center justify-between rounded border border-line p-2.5">
              <span>Host SDK ABI Fingerprint</span>
              <span className="font-mono text-muted">{toolchain.sdk_abi_fingerprint || "UNKNOWN"}</span>
            </div>
          </>
        ) : (
          <>
            <div className="flex items-center justify-between rounded border border-line p-2.5">
              <span>MSVC Toolchain (vcvars64.bat)</span>
              <span className="font-mono text-muted">{toolchain.vcvars64_path || "NOT FOUND"}</span>
            </div>
            <div className="flex items-center justify-between rounded border border-line p-2.5">
              <span>CMake Executable</span>
              <span className="font-mono text-muted">{toolchain.cmake_path || "NOT FOUND"}</span>
            </div>
            <div className="flex items-center justify-between rounded border border-line p-2.5">
              <span>Ninja Build Driver</span>
              <span className="font-mono text-muted">{toolchain.ninja_path || "NOT FOUND"}</span>
            </div>
            <div className="flex items-center justify-between rounded border border-line p-2.5">
              <span>CoA Plugin SDK Directory</span>
              <span className="font-mono text-muted">{toolchain.sdk_dir || "NOT FOUND"}</span>
            </div>
            <div className="flex items-center justify-between rounded border border-line p-2.5">
              <span>Host SDK ABI Fingerprint</span>
              <span className="font-mono text-muted">{toolchain.sdk_abi_fingerprint || "UNKNOWN"}</span>
            </div>
            <div className="flex items-center justify-between rounded border border-line p-2.5">
              <span>{t("mod.toolchain.compiler")}</span>
              <span className="font-mono text-muted">
                {toolchain.required_cl_version ? `cl ${toolchain.required_cl_version}` : "—"} /{" "}
                {toolchain.msvc_cl_version ? `cl ${toolchain.msvc_cl_version} (${toolchain.msvc_toolset ?? ""})` : "NOT FOUND"}
              </span>
            </div>
          </>
        )}
        <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-line p-2.5">
          <span>{t("mod.build.cpuProfile")}</span>
          <div className="flex items-center gap-1.5">
            {(["background", "balanced", "max"] as const).map((p) => (
              <button
                key={p}
                type="button"
                onClick={() => onChangeCpuProfile(p)}
                className={cn(
                  "rounded border px-2 py-0.5 text-xs transition-colors",
                  cpuProfile === p ? "border-gold/50 bg-gold/15 text-gold" : "border-line text-muted hover:text-ink"
                )}
              >
                {t(`mod.build.profile.${p}`)}
              </button>
            ))}
          </div>
        </div>
      </div>

      {clang && toolchain.docker_ok && toolchain.builder_image && !toolchain.builder_image_present && (
        <div className="space-y-2 rounded border border-line p-3 text-xs">
          <p className="text-muted">
            {locale === "ru"
              ? "Модули собираются в закреплённом образе сборки (~1,2 ГБ). Его можно загрузить заранее или автоматически при первой сборке."
              : "Modules are built inside the pinned build image (~1.2 GB). You can download it now or let the first build fetch it automatically."}
          </p>
          <Button size="sm" disabled={imagePulling} onClick={onPullImage}>
            {imagePulling
              ? (locale === "ru" ? "Загрузка образа..." : "Downloading image...")
              : (locale === "ru" ? "Загрузить образ сборки" : "Download build image")}
          </Button>
          {imageError && <p className="text-warn" role="status">{imageError}</p>}
        </div>
      )}

      {!clang && !toolchain.ready && (
        <div className="space-y-2 rounded border border-line p-3 text-xs">
          <p className="text-muted">{t("mod.toolchain.installHint")}</p>
          <Button
            size="sm"
            disabled={msvcInstalling}
            onClick={async () => {
              setMsvcInstalling(true);
              setMsvcResult(null);
              try {
                const out = await api.previewInstallMsvc(serverId);
                setMsvcResult(out);
                setToolchain(out.toolchain);
              } catch (e) {
                setMsvcResult({ ready: false, restart_required: false, message: String(e) });
              } finally {
                setMsvcInstalling(false);
              }
            }}
          >
            {msvcInstalling ? t("mod.toolchain.installingMsvc") : t("mod.toolchain.installMsvc")}
          </Button>
          {msvcResult && (
            <p className={msvcResult.ready ? "text-ok" : "text-warn"} role="status">
              {msvcResult.message}
            </p>
          )}
        </div>
      )}
    </Card>
  );
}
