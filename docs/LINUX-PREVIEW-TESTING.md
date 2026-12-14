# Linux Modules Preview: test plan for a real Linux PC

This branch (`feat/linux-preview-manager`) is the Linux version of the CSM Modules Preview Manager: an AppImage that
installs a CoA server in Docker, builds modules (Companions, Content Scaling, SQUID + Dungeon Clear) as `.so` plugins
inside a pinned Docker builder image, and updates the server from the signed `preview-linux` channel.

Nothing is published yet. Everything below uses build artifacts from GitHub Actions. **Do not publish releases, move
channels, push to `master`/`main` or merge branches.** Report findings; fixes go on this branch (or a branch made
from it) as normal commits.

## What CI already proves

| Check | Where | Result |
|---|---|---|
| Manager unit tests on Windows and Ubuntu | `check.yml` (this repo), run 49270389453 | green |
| Linux plugin host core + SDK, sample plugin loads | `preview-build-linux.yml` (coa-server-build) | green |
| Manager builds all preview modules in the builder image, `worldserver --plugins-check` loads them | `preview-modules-linux.yml`, run 48562701538 | green |
| Linux stable package rebuilt from the stable 0.261209.141 lock, preview package 0.261209.14190 derived, signed and verified | `preview-package-linux.yml`, run 49277319263 | green |
| Manager's Docker installer installs that package (3 databases, 4707 migrations recorded), `worldserver --plugins-check` in the runtime image: `anyFaulted: false` | `preview-linux-e2e.yml` (job `e2e` of run 49277319263) | green |
| AppImage builds, is signed for the updater and starts under xvfb | `preview-release.yml` on branch `ci/preview-release-linux-test`, run 49287259267 | green |

CI has no game data (dbc/maps), so **a real server start, logging in, and updates are only tested on a real PC**.
That is this test plan.

## Machine

- Ubuntu 24.04 (a real install or WSL2 with WSLg). Keep the server and data on the Linux file system (`~/`), never
  under `/mnt/c`.
- Docker Engine running and usable without sudo (`docker run --rm hello-world`). In WSL either Docker Engine inside the
  distribution or Docker Desktop with WSL integration.
- `sudo apt install libfuse2t64` (AppImage needs FUSE 2). Without FUSE: `./CSM*.AppImage --appimage-extract-and-run`.
- The game data folder of a WotLK 3.3.5a CoA server: `dbc`, `maps`, `vmaps`, `mmaps` (copy it from an existing server's
  `Data` folder).
- About 15 GB free; the builder image is about 1.2 GB.

## Artifacts

All from GitHub Actions (`gh run download <run> -n <artifact>`):

- AppImage (Manager 0.9.20 built from this branch): repository `Corfirean/coa-server-manager`, run 49287259267
  (workflow `preview-release`, branch `ci/preview-release-linux-test`), artifact `preview-linux-0.9.20`:
  `gh run download 49287259267 -R Corfirean/coa-server-manager -n preview-linux-0.9.20`.
- Server package 0.261209.14190: repository `Corfirean/coa-server-build`, run 49277319263, artifact
  `preview-linux-package` (about 2.8 GB; folder `_out` with `manifest.json`, `manifest.json.sig`, `*.tar.zst.*`,
  `recommended.json`): `gh run download 49277319263 -R Corfirean/coa-server-build -n preview-linux-package`.
  It is signed with the preview key, which the Manager accepts for a package chosen as a folder. It is a test build:
  the stable sources were compiled with three fixes not yet in a stable release (core `a6a5da2`, `2396b82`,
  Companions `2d049cb`) and accepts Manager 0.9.20 and newer.
- A second package for step 7 (same stable, next preview number): run the workflow again with the same inputs and
  `preview_number=91`:
  `gh workflow run preview-package-linux.yml -R Corfirean/coa-server-build --ref feat/linux-preview-builder -f stable_version=0.261209.141 -f preview_number=91 -f publish=false -f min_manager_version=0.9.20 -f stable_compile_fixes="core:a6a5da28df4cd3b7f176f1f5e979267669ae0bb5 core:2396b82b10306f6406b4a641ce48245dbdf763f3 bots:2d049cb50dd91a345bf4b20a397cdc8ac9a2cb71 manager:0500062eb4ba810c631bada226fc43891ae2f9c5"`
  (`publish=false` is required; about 45 minutes).
- Builder image: the test package's SDK names an image built inside that CI run, which cannot be downloaded. Until the
  image is published to GHCR, module builds on a PC fail at "pull builder image". Workaround for testing: build it
  locally from coa-server-build branch `feat/linux-preview-builder`
  (`docker build -f docker/Dockerfile.plugin-builder -t coa-plugin-builder:local docker`). Open the Modules page once
  so the Manager unpacks the SDK, then set the field `builderImage` in
  `<server>/.manager/sdk/<16 hex>/sdk.json` to `coa-plugin-builder:local`. Note this in the report; it is a
  test-only edit. The CI gate built the modules with the very same Dockerfile.

## Steps

Record for each step: what you did, what you saw, the Manager log (`~/.local/share/<app>/logs`) and, for the server,
`<server>/Core/Logs/Server.log` and `<server>/Core/plugin-boot-report.json`.

1. **Start the AppImage.** `chmod +x` and run it. Expected: the window opens (no blank WebKit page). If blank, retry with
   `WEBKIT_DISABLE_DMABUF_RENDERER=1` and report it.
2. **Install a server.** Choose "new server", a folder such as `~/CoaServer`, the game data folder, and the package
   folder (`_out`). Expected: download/verify/unpack/database steps finish, the server appears in the list.
3. **Start it.** Expected: MySQL, auth and world containers run (`docker ps`), the dashboard shows the server online,
   `Server.log` ends with the world ready.
4. **Modules page.** Expected: the build tool section shows the Docker builder image (present or "download"), no MSVC
   wizard, no "DLL" wording. Enable Companions, Content Scaling, then SQUID + Dungeon Clear (SQUID and Companions are
   mutually exclusive: test them one at a time). Each build ends with a ready plugin; after a restart `Server.log` has
   `Plugin '<id>' is ready` and `plugin-boot-report.json` has `"anyFaulted": false`.
5. **Play (optional).** Client through Wine/umu from the Manager, realmlist `127.0.0.1`; log in, make a character,
   check bots (Companions) or SQUID bots appear.
6. **Broken module.** Edit a module source so it does not compile and rebuild. Expected: the build fails with the clang
   error shown, the module is switched off with the reason, the server still starts.
7. **Server update.** Needs a second package (same stable, next preview number, from another `preview-package-linux`
   run). Use the Updates page with that folder. Expected: stop, recovery point, apply, migrations, module rebuild,
   validation start, success; on a forced failure the update rolls back automatically.
8. **Manager self-update.** Needs a second AppImage build with a higher version and a test updater manifest; skip
   unless set up.

## Report

One Markdown file `docs/linux-preview-test-report-<date>.md` on your branch: environment (distribution, kernel, Docker
version, WSL or not), the run ids of the artifacts used, a table step / result / evidence, and every problem with its
log lines. Claims need evidence: a log line, a file content or a screenshot, not a summary.
