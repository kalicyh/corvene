# Corvene for Android (Kotlin + Compose)

The native Android app: a Jetpack Compose UI over Corvene's Rust engine
(`crates/corvene-ffi`, called through UniFFI's Kotlin bindings on JNA). The
GPUI build in `packaging/android/` keeps working until this app reaches parity
(milestone M-A6). Design: `.docs/android/design-compose-app.md`; status and
measurements: `NOTES.md`; what the Kotlin side needs from the engine:
`FFI-REQUESTS.md`.

## Build, install, run

Needs JDK 17+ (Android Studio's JBR is fine), the Android SDK with platform
36.1, NDK 27.3.13750724, Rust (the workspace's `rust-toolchain.toml`) with the
Android targets, `cargo install cargo-ndk` (4.1.2), and the bundled git built
once by `packaging/android/git/build.sh` (or copied from a checkout that has it).

```sh
export JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home"
export ANDROID_HOME=$HOME/Library/Android/sdk
cd android
./gradlew :app:assembleFossDebug                 # app/build/outputs/apk/foss/debug/
./gradlew :app:installFossDebug                  # onto the connected device
adb shell am start -W -n com.wasimaster.corvene.compose/com.wasimaster.corvene.MainActivity
adb logcat -s corvene                            # the engine and the app log under one tag
```

The first build compiles the engine (`cargoNdkDebug`, several minutes); later
builds reuse cargo's output. Debug builds install as
`com.wasimaster.corvene.compose`, next to the GPUI app and the release build.

| Task | What |
|---|---|
| `:app:assemble{Foss,Play}{Debug,Release,Fast}` | APKs. `fast` = release without R8, one ABI, not debuggable |
| `unitTests` | every module's fossDebug unit tests (JVM, Robolectric, Compose, Roborazzi capture) + Konsist rules |
| `staticAnalysis` | type-resolved detekt per module, Android Lint (`:app`, checkAll), Konsist rules |
| `recordRoborazziFossDebug` | every module's screenshots to its `src/test/screenshots/` |
| `verifyRoborazziFossDebug` | compare against them |
| `:app:checkElfAlignmentFossDebug` | every 64-bit `.so` in the APK aligned to 16 KB |
| `:app:checkApkSize<Variant>` | the APK by part (engine, git, JNA, dex, fonts, …) against `app/apk-budget.txt`; report in `app/build/reports/apk-size/` |
| `:app:generateFossReleaseBaselineProfile -Pcorvene.benchmark=true` | the baseline profile from `:benchmark`'s journey on a connected phone (Android 13+ or rooted) |
| `:benchmark:connectedFossBenchmarkReleaseAndroidTest -Pcorvene.benchmark=true` | StartupBenchmark, DiffScrollBenchmark, HistoryScrollBenchmark on the phone |
| `:app:licenseeAndroidFossRelease` | licence audit of what the APK ships |
| `buildHealth` | unused / mis-scoped dependencies (advice only) |
| `koverHtmlReportUnit` | merged unit-test coverage |
| `:core:ffi:cargoNdkDebug`, `:core:ffi:generateUniffiDebug`, `:core:ffi:syncBundledGitDebug` | the native pipeline's steps on their own |

## Properties

`-P<name>=…`, a line in `android/local.properties`, or the environment
(`corvene.rustProfile` → `CORVENE_RUST_PROFILE`).

| Property | Default | |
|---|---|---|
| `corvene.abis` | `arm64-v8a` for debug and fast, all four for release | ABIs of the engine, the bundled git and the APK |
| `corvene.rustProfile` | `dev` (debug), `release` (release, fast) | cargo profile; `profiling` = optimised with symbols |
| `corvene.rustFeatures` | none | cargo features of corvene-ffi (`full` = every grammar compiled in) |
| `corvene.prebuiltRustDir` | unset | copy `<dir>/<abi>/*.so` instead of running cargo |
| `corvene.cargoTargetDir` | the workspace's `target/` | `CARGO_TARGET_DIR` for the cargo tasks |
| `corvene.rustDebugInfo` | `line-tables-only` | `CARGO_PROFILE_DEV_DEBUG` of dev builds (`full` for a debugger) |
| `corvene.uniffiBindgen` | `workspace` | `standalone` generates with `tools/uniffi-bindgen` instead of `cargo run -p corvene-ffi --bin uniffi-bindgen`: no host build of the engine |
| `corvene.rustWorkspace` | the checkout above `android/` | the Cargo workspace the engine is built from |
| `corvene.bundledGitDir` | `../packaging/android/app/src/main/jniLibs` | where `lib{git,git-*,ssh,ssh-keygen}.so` live per ABI |
| `corvene.idSuffix` | `.compose` | `applicationIdSuffix` of debug builds |
| `corvene.versionCode` | `1` (gradle.properties) | versionName comes from `../Cargo.toml` |
| `corvene.splitApks` | `false` | one APK per ABI plus a universal one |
| `corvene.benchmark` | `false` | include `:benchmark` (macrobenchmarks, baseline profile generator) |
| `warningsAsErrors` | `false` | Kotlin warnings fail the build (CI) |
| `composeMetrics` | `false` | Compose compiler reports under `build/compose/` (with `--rerun`) |

A git worktree has no bundled git of its own (`jniLibs/` is ignored); point
`corvene.bundledGitDir` at the main checkout's in `local.properties`.

Janky frames, tagged with the Navigation 3 key on top, go to logcat once
`adb shell setprop log.tag.CorveneJank DEBUG` is set (restart the app):
`adb logcat -s CorveneJank`. The benchmark journeys open the first
repository of the list; on a fresh install of the benchmark variant they add
`/sdcard/Corvene/bench` (instrumentation argument `corvene.benchRepo`) through
`x-corvene://openLocalRepo`, which needs All files access granted.

Debug builds also accept `--es corvene.debug.addRepository <path>` on the
`am start` line: the engine adds that folder as if it had been picked
(scripted tests on a phone without touching the system picker).

The engine starts in `MainActivity.onCreate`, not in `CorveneApp`: a process
WorkManager starts for the hourly fetch has no activity and runs
`headlessFetch` instead. Force it with the app killed:
`adb shell cmd jobscheduler run -f <package> <job id>` (the id from
`adb shell dumpsys jobscheduler | grep -B2 <package>`).

## Where things are

```
settings.gradle.kts  build.gradle.kts (unitTests, staticAnalysis)  gradle/libs.versions.toml (every version, with reasons)
build-logic/                      convention plugins, reading the catalog
  corvene.android.{library,application,compose,feature}   corvene.{detekt,rust,screenshots,root,kotlin-options}
  com/wasimaster/corvene/buildlogic/{CargoNdkTask,GenerateUniffiTask,BundledGitSyncTask,ElfAlignmentTask,ApkBudgetTask}.kt
config/  detekt/detekt.yml  lint/lint.xml  compose/stability.conf
core/common      logging (tag `corvene`), trace sections (`Corvene:*`), LiveState
core/design      DesignStyle, PrimerColors + palettes (3 styles × light/dark × contrast), CorveneTheme, DiffPalette,
                 Inter + JetBrains Mono, Octicons, the Primer component set (buttons, ActionList/ActionMenu, SelectPanel,
                 PrimerDialog, Flash, labels, Avatar (Coil), inputs, SegmentedControl, UnderlineNav, chips, Truncate/FilePath,
                 PrimerTopAppBar, RepositoryTopChrome, StyleMiniature)
core/ffi         the engine: generated bindings (build/generated/uniffi), Core, rememberCoreQuery, HostEventsBridge
core/platform    HostRequestHandler (every HostRequest), FolderResolver (own provider / shared storage / SAF import) + pickers,
                 CorveneDocumentsProvider, CorveneFetchWorker (hourly, headless), TransferService + TransferController,
                 Notifications (channels, pull requests), OpenPath (view / reveal / share), Termux, Custom Tabs, AppLinks
                 (intent → appUrl), AvatarCache
feature/repositories   RepositoryListScreen, RepositoryPicker (SelectPanel), Clone (GitHub.com | URL), Add, Create,
                 clone progress (+ routes, grouping, tests, screenshots)
feature/onboarding     Welcome (Start → Sign in → Configure Git), SignInPanel (device code, browser, Enterprise token)
feature/changes  ChangesScreen (+ CommitPanel/CommitForm, filters), DiffScreen (+ DiffPager, DiffLineCache), routes
feature/branches BranchSheet (groups, pull requests, menu), branch dialogs, sync button model/menu/controller, remote dialogs
feature/history  HistoryScreen (+ CommitPager, compare, commit menu, multi-select), CommitDetailScreen, history dialogs
feature/mco      ConflictsScreen, MultiCommitOperationRoute (choose branch, progress, abort), ChooseBranchSheet
feature/settings Settings sections list + SettingsPanes (list-detail on medium/expanded), Accounts, Integrations,
                 Git, Appearance, Notifications, Prompts, Advanced, Accessibility, About + licences, FlagsScreen
                 (filter, controls by kind, presets, Reset all, Relaunch), RepositorySettingsDialog
app              CorveneApp (process lifecycle → appVisible/focus), MainActivity (splash, edge to edge, keyboard shortcut
                 list, setHostInfo on resume), Navigation 3, CorveneScaffold (repository chrome, NavigationRail, 250 dp
                 sidebar on expanded, Shortcut keys), PopupHost (PopupDialog), BannerFlash, JankMonitor, RelaunchActivity,
                 apk-budget.txt
benchmark        (-Pcorvene.benchmark) BaselineProfileGenerator, StartupBenchmark, DiffScrollBenchmark, HistoryScrollBenchmark
tools/architecture     Konsist rules        tools/octicons/gen.py + icons.txt        tools/tokens/gen.py
```

Generated files that are committed: `core/design/.../Palettes.kt`
(`python3 tools/tokens/gen.py`), `core/design/.../Octicons.kt` and
`res/drawable/cvd_oct_*.xml` (`python3 tools/octicons/gen.py`). The UniFFI
bindings are never committed; Gradle generates them from the built library.


## CI

`.github/workflows/ci.yml` job `android-compose` (every push): clippy of `corvene-ffi` for
`aarch64-linux-android`, then `./gradlew -Pcorvene.uniffiBindgen=standalone unitTests staticAnalysis
:app:assembleFossDebug :app:checkApkSizeFossDebug :app:checkElfAlignmentFossDebug`; the foss debug APK
is the `corvene-android-compose-debug` artifact, reports are uploaded on failure. The Release workflow
builds only the Compose FOSS APK with `-Pcorvene.abis=arm64-v8a -Pcorvene.rustFeatures=full`.
It uses the run number as `versionCode` and the `CORVENE_ANDROID_*` secrets for signing.
The job checks ELF alignment, the APK signature and the packaged ABI before uploading
`Corvene-Full-<version>-android-foss-arm64.apk`.

## Conventions

Kotlin style per `.editorconfig` (WMKeyboard's, ktlint android_studio, 140
columns), no auto-formatter. No ViewModel and no DI: the engine is the state,
`Core` is wired explicitly and handed down with `LocalCore`; screens take view
models and lambdas, routes query. Strings live in each module's `strings.xml`
with its resource prefix (`cvd_`, `repo_`, `chg_`, `br_`, `hist_`, `mco_`, `set_`, `onb_`, `plt_`, `app_`). Every task name
carries the flavour (`testFossDebugUnitTest`); use the root aggregates.
