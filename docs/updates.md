# Android releases, signing and in-app updates

ProCraft Android ships two apps from the same Gradle module:

- **ProCraft** (`io.github.artcraftandroid.procraft`) — the full tablet interface.
- **ProCraft Pocket** (`io.github.artcraftandroid.procraftpocket`) — the phone interface, also
  carrying the full interface.

Both release APKs are signed with the same stable release key so that Android treats each new
build as an update of the old one. The in-app updater checks GitHub Releases for a newer
`arm64-v8a` APK matching the installed app, verifies its SHA-256 (when the release publishes one)
and hands it to the system installer.

## Release signing in Gradle

`android/app/build.gradle.kts` reads the release key from the environment (never from a file
committed in the repository):

| Value | Primary variable | Legacy fallback |
|---|---|---|
| Keystore file path | `KEYSTORE_PATH` | `PROCRAFT_KEYSTORE` |
| Keystore bytes, base64 | `KEYSTORE_BASE64` | `PROCRAFT_KEYSTORE_BASE64` |
| Keystore password | `KEYSTORE_PASSWORD` | `PROCRAFT_KEYSTORE_PASSWORD` |
| Key alias | `KEY_ALIAS` | `PROCRAFT_KEY_ALIAS` |
| Key password | `KEY_PASSWORD` | `PROCRAFT_KEY_PASSWORD` |

`KEYSTORE_BASE64` is decoded into a temporary file outside the repository (mode `0600`), so CI
never writes the key into the checkout. If `KEYSTORE_PATH` is given it is used directly.

A release build (`assembleFullRelease`, `assemblePocketRelease`, `bundle*Release`, etc.) without
complete signing values fails with a clear Gradle error instead of silently signing with the
debug key. `-Pprocraft.unsigned=true` explicitly requests an unsigned release APK for local
experiments and for CI's unsigned release/lint job. Debug builds are unaffected.

`applicationId` stays stable (`io.github.artcraftandroid.procraft` for Full,
`io.github.artcraftandroid.procraftpocket` for Pocket; debug builds keep their `.debug` suffix).

### Versioning

- `versionName` comes from, in order: `-Pprocraft.version`, `PROCRAFT_VERSION`, a git tag in
  CI (`v1.2.3` names `1.2.3`, `v1.2.3-beta.1` names `1.2.3-beta.1`, build metadata after `+` is
  dropped), then the `procraft.version` property in `android/gradle.properties`. The release
  workflow sets it from the pushed tag (or the `version`/`tag` input) the same way, so a tagged
  prerelease keeps its suffix in `versionName` and `versionCode` (`-beta` and `-beta.1` rank below
  the final release).
- `versionCode` is computed monotonically from the version name:
  `base = ((major * 100 + minor) * 100 + patch) * 100 + pre`, where `pre` is `99` for a final
  release and the numeric pre-release suffix (or `1` when there is none; `1..98` is allowed).
  When exactly one ABI is built the code becomes `base * 10 + abi` (`armeabi-v7a` 1, `arm64-v8a`
  2, `x86_64` 3; `0` for multi-ABI builds), so each APK of a release has its own code. Every later
  version has a higher code than the one before it without manual bookkeeping. A nightly
  (`<version>-nightly.YYYYMMDD.N`) keeps its base version's code. `procraft.versionCode` (and
  `pocket.versionCode` in `pocket/android/version.properties`) is checked against the computed
  base for the listed version, not used as an override.
- Pocket uses `pocket.version` from `pocket/android/version.properties` (or `-Ppocket.version` /
  `PROCRAFT_POCKET_VERSION`, or the workflow's `pocket_version` input), with the same `versionCode`
  rule.

## GitHub Actions release pipeline

`.github/workflows/android-release.yml` runs on:

- **Push of a version tag matching `v*`** — builds both signed `arm64-v8a` APKs, verifies
  their signatures, generates release notes and publishes a GitHub Release with the APKs and
  `SHA256SUMS.txt`.
- **Manual dispatch** (`workflow_dispatch`) — dry-run by default: builds the same signed APKs and
  uploads them as workflow artifacts. Optional inputs: `version`, `tag`, `pocket_version`, `notes`,
  and `publish` (set true to also create a GitHub Release for `tag` or `v<version>`).

What the workflow does:

1. Refuses to run if any `.jks`, `.keystore`, `.p12` or `.pfx` file is tracked in git.
2. Resolves the version/tag and checks the four signing secrets (legacy `PROCRAFT_*` names are
   accepted too).
3. Sets JDK 17, Rust `aarch64-linux-android`, installs `cargo-ndk` 4.1.2 and Android
   SDK/NDK `29.0.14206865`.
4. Decodes the keystore into `$RUNNER_TEMP` (outside the checkout, `0600`).
5. Runs `:app:assembleFullRelease :app:assemblePocketRelease` with
   `-Pprocraft.abis=arm64-v8a`, naming the outputs
   `procraft-<version>-android-arm64.apk` and
   `procraft-pocket-<pocket-version>-android-arm64.apk`.
6. Computes `sha256sum` into `SHA256SUMS.txt` and verifies with `apksigner verify --print-certs`
   that neither APK is signed with the debug key.
7. Builds release notes with sections **New Features**, **Fixes**, **Improvements** (from commit
   subjects since the previous tag, or the optional `notes` input) followed by **SHA-256
   checksums**.
8. On a tag (or `publish=true`), creates the GitHub Release with both APKs and `SHA256SUMS.txt`.
9. Always deletes the decoded keystore from the runner.

## One-time setup for a signed release

1. **Create (or reuse) the release keystore** and keep a backup somewhere safe outside the
   repository, together with its passwords:

   ```sh
   keytool -genkeypair -v -keystore procraft-release.jks -alias procraft \
     -keyalg RSA -keysize 2048 -validity 10000 \
     -storetype PKCS12 -storepass '<STORE_PASSWORD>' -keypass '<KEY_PASSWORD>' \
     -dname 'CN=ProCraft, O=ProCraft, C=US'
   base64 -w0 procraft-release.jks > procraft-release.jks.b64
   ```

   Never commit the `.jks` or `.b64` file, and never paste passwords into the repository. If the
   keystore is lost, existing installs can no longer be updated by APKs signed with a new key.

2. **Add repository secrets** (Settings → Secrets and variables → Actions) — either the primary
   names or the legacy `PROCRAFT_*` names:

   | Secret | Value |
   |---|---|
   | `KEYSTORE_BASE64` | base64 of the keystore file (single line) |
   | `KEYSTORE_PASSWORD` | keystore password |
   | `KEY_ALIAS` | `procraft` |
   | `KEY_PASSWORD` | key password |

3. **Record the keystore's SHA-256** for verification:

   ```sh
   sha256sum procraft-release.jks
   ```

## Cutting a signed release

1. Make sure `main` (or the release branch) is green in CI and the version is chosen, e.g.
   `1.2.3` (and Pocket's version in `pocket/android/version.properties` if it should move).
2. Tag and push the tag:

   ```sh
   git checkout main
   git pull
   git tag -a v1.2.3 -m "ProCraft 1.2.3"
   git push origin v1.2.3
   ```

   Pushing the tag triggers **Android Release**. It builds signed Full and Pocket `arm64-v8a`
   APKs, publishes the GitHub Release `v1.2.3` with release notes
   (**New Features**, **Fixes**, **Improvements**, **SHA-256 checksums**) and attaches:
   - `procraft-1.2.3-android-arm64.apk`
   - `procraft-pocket-<pocket-version>-android-arm64.apk`
   - `SHA256SUMS.txt`

   Alternatively, run **Android Release** manually with `workflow_dispatch` to build a dry-run
   artifact, or with `publish=true` and a `tag`/`version` to publish from a branch.
3. Verify the published files match the checksums (`sha256sum -c SHA256SUMS.txt`) and that the
   APKs are signed with the release certificate (not `CN=Android Debug`); the workflow's
   `apksigner` step logs the certificate SHA-256.

CI builds the unsigned arm64 Full and Pocket release APKs
(`:app:assembleFullRelease :app:assemblePocketRelease -Pprocraft.unsigned=true`) on every PR
update and uploads them as the `procraft-android-arm64` artifact. It deliberately runs no
lint, clippy or tests; those are kept out of GitHub Actions to keep builds fast.

## In-app updater

The Android app checks GitHub Releases (`/repos/nuerem/ProCraft-Clone/releases/latest`) for a
newer version.

- **Automatic check:** on launch, throttled to once per 24 hours and run off the main thread, so
  startup is never blocked. `UpdateManager.onStart` / `onResume` are called from both
  `MainActivity` and `PocketActivity`.
- **Manual check:** **Actions › Prefs › Check for Updates** (shows the current version in the
  Full interface; Pocket's Prefs has the same **Check for Updates** row).
- **Version comparison:** the latest release's semver is compared with `BuildConfig.VERSION_NAME`
  (major/minor/patch and pre-release precedence). Full takes the release's version from its tag;
  Pocket takes its own version from the named Pocket APK asset (`procraft-pocket-<version>-android-arm64.apk`),
  falling back to the tag, because Pocket has its own version alongside the Full app's tag. A
  release is offered only when it is strictly newer and matches the installed app: Full looks for
  `procraft-<version>-android-arm64.apk` (or the first full arm64 `.apk` asset), Pocket looks for
  the Pocket arm64 APK asset.
- **Dismissed / skipped versions:** "Later" remembers the version for 24 hours; "Skip This
  Version" suppresses that version until an even newer version appears. Both are stored in
  SharedPreferences (`procraft_updates`).
- **Notification:** updates found while the app is in the background or when permission allows
  post a notification on channel `app_updates` with a **View Update** action. Android 13+ asks
  for `POST_NOTIFICATIONS` when an update is found and posts once answered.
- **Update dialog:** a theme-aware Compose modal shows the version badge, release date, download
  size, release notes categorized into New Features / Fixes / Improvements, and the actions
  **Update Now**, **Later**, and **Skip This Version**.
- **Download and install:** **Update Now** streams the matching arm64 APK from the release asset
  to the app's `updates/` folder with a live progress bar (percent, MB downloaded / total, transfer
  speed), retry on failure, and an animated completion burst before "Preparing installer…". If the
  release provides a SHA-256 (from `SHA256SUMS.txt` or asset digest), the downloaded file is
  verified before install. The APK is then shared through `FileProvider`
  (`${applicationId}.files`) and installed via `ACTION_VIEW` / `application/vnd.android.package-archive`
  with `REQUEST_INSTALL_PACKAGES` and the system's unknown-sources permission prompt when needed.
