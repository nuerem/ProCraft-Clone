// i18n: literal file (HTTP headers, URLs, prefs keys, logs and error codes only; user-facing words are in UpdateDialog.kt and UpdateNotifications.kt)
package io.github.artcraftandroid.procraft.update

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.SharedPreferences
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import io.github.artcraftandroid.procraft.AppLog
import io.github.artcraftandroid.procraft.BuildConfig
import io.github.artcraftandroid.procraft.tr
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.Locale

/**
 * The in-app updater: checks GitHub's latest release for this edition (Full or Pocket), decides
 * whether it is newer, downloads the arm64 APK with progress, verifies its SHA-256 and hands it to
 * Android's installer. One app-wide instance; activities bind to it in onCreate/unbind in
 * onDestroy, start automatic checks in onStart (at most once a day), and resume an install after
 * the unknown-sources settings page. [state] is Compose state driving [UpdateDialogHost].
 */
object UpdateManager {
    /** Extra a notification's intent carries to open the update modal. */
    const val EXTRA_SHOW_UPDATE = "io.github.artcraftandroid.procraft.SHOW_UPDATE"

    private const val TAG = "ProCraft"
    private const val API_URL = "https://api.github.com/repos/nuerem/ProCraft-Clone/releases/latest"
    private const val USER_AGENT = "ProCraft-Android-Updater"
    private const val PREFS = "procraft_updates"
    private const val KEY_LAST_CHECK = "last_check_ms"
    private const val KEY_SKIPPED = "skipped_version"
    private const val KEY_DISMISSED = "dismissed_version"
    private const val KEY_DISMISSED_AT = "dismissed_at_ms"
    private const val AUTO_CHECK_INTERVAL_MS = 24L * 60L * 60L * 1000L
    private const val LATER_SUPPRESS_MS = 24L * 60L * 60L * 1000L
    private const val CONNECT_TIMEOUT_MS = 20_000
    private const val READ_TIMEOUT_MS = 30_000
    private const val BUFFER_SIZE = 64 * 1024
    private const val PROGRESS_EVERY_MS = 100L
    private const val SPEED_WINDOW_MS = 500L
    private const val MIN_VERIFY_SHOW_MS = 600L
    internal const val UPDATES_DIR = "updates"

    /** What the update modal shows. */
    var state by mutableStateOf<UpdateDialogState>(UpdateDialogState.Hidden)
        private set

    private val scope by lazy { CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate) }

    private var appContext: Context? = null
    private var activity: Activity? = null
    private var notificationPermissionRequest: (() -> Unit)? = null
    private var pendingNotification: UpdateInfo? = null
    private var permissionRequestInFlight = false
    private var checkJob: Job? = null
    private var downloadJob: Job? = null
    private var generation = 0

    @Volatile
    private var activeConnection: HttpURLConnection? = null

    private sealed interface FetchResult {
        data class Available(val update: UpdateInfo) : FetchResult
        data class UpToDate(val currentVersion: String, val latestVersion: String) : FetchResult
        data class Failed(val failure: UpdateFailure) : FetchResult
    }

    private class ApiFailure(val failure: UpdateFailure) : Exception()

    // ---- edition, version and preferences ----

    /** Which edition this build is: the `flavor` build's name, or the package ID's suffix as a fallback. */
    fun flavorFor(context: Context): UpdateFlavor {
        val flavor = BuildConfig.FLAVOR
        if (flavor.equals("pocket", ignoreCase = true)) return UpdateFlavor.POCKET
        if (flavor.equals("full", ignoreCase = true)) return UpdateFlavor.FULL
        val pkg = context.packageName.lowercase(Locale.ROOT)
        return if (pkg.startsWith("io.github.artcraftandroid.procraftpocket")) UpdateFlavor.POCKET else UpdateFlavor.FULL
    }

    /** The installed version name (BuildConfig, with PackageManager as a fallback). */
    fun currentVersion(context: Context): String {
        val build = BuildConfig.VERSION_NAME
        if (build.isNotBlank()) return build
        return runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull()
            ?.takeIf { it.isNotBlank() } ?: "0.0.0"
    }

    private fun prefs(context: Context): SharedPreferences = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private fun isDismissedRecently(p: SharedPreferences, key: String, now: Long): Boolean {
        if (p.getString(KEY_DISMISSED, null) != key) return false
        val at = p.getLong(KEY_DISMISSED_AT, 0L)
        if (at <= 0L) return false
        val elapsed = now - at
        return elapsed >= 0L && elapsed < LATER_SUPPRESS_MS
    }

    // ---- activity life cycle ----

    /** Binds the activity showing the modal and the launcher asking for Android 13's notification permission. */
    fun bind(activity: Activity, requestNotificationPermission: () -> Unit) {
        this.activity = activity
        this.appContext = activity.applicationContext
        this.notificationPermissionRequest = requestNotificationPermission
        runCatching { UpdateNotifications.ensureChannel(activity.applicationContext) }
    }

    fun unbind(activity: Activity) {
        if (this.activity === activity) {
            this.activity = null
            this.notificationPermissionRequest = null
            permissionRequestInFlight = false
        }
    }

    /** Called from onStart: checks at most once a day, silently in the background. */
    fun onStart(activity: Activity) {
        if (state != UpdateDialogState.Hidden) return
        if (checkJob?.isActive == true) return
        val ctx = activity.applicationContext
        val now = System.currentTimeMillis()
        val last = prefs(ctx).getLong(KEY_LAST_CHECK, 0L)
        val elapsed = now - last
        if (last > 0L && elapsed >= 0L && elapsed < AUTO_CHECK_INTERVAL_MS) return
        check(activity, manual = false)
    }

    /** Called from onResume: continues the install if the user just allowed installs from this source. */
    fun onResume(activity: Activity) {
        if (this.activity !== activity) return
        val current = state
        if (current !is UpdateDialogState.PermissionNeeded) return
        val ctx = activity.applicationContext
        if (!canInstallFromUnknownSources(ctx)) return
        val launched = installApk(activity, current.apk)
        if (launched) {
            pendingNotification = null
            UpdateNotifications.cancel(ctx)
            state = UpdateDialogState.Hidden
        } else {
            state = UpdateDialogState.Failed(current.update, UpdateStage.INSTALL, UpdateFailure.INSTALL)
        }
    }

    /** A row in Actions › Prefs (or Pocket's Prefs): asks GitHub now and shows the result in the modal. */
    fun checkManually(context: Context) {
        val activity = context.findActivity() ?: return
        if (this.activity == null) {
            this.activity = activity
            this.appContext = activity.applicationContext
        }
        val current = state
        if (current is UpdateDialogState.Checking ||
            current is UpdateDialogState.Downloading ||
            current is UpdateDialogState.Verifying ||
            current is UpdateDialogState.PermissionNeeded
        ) return
        check(activity, manual = true)
    }

    /** Handles a launch or new intent from the update notification: opens the modal and checks. */
    fun handleIntent(activity: Activity, intent: Intent?) {
        if (intent == null || !intent.getBooleanExtra(EXTRA_SHOW_UPDATE, false)) return
        intent.removeExtra(EXTRA_SHOW_UPDATE)
        val current = state
        if (current is UpdateDialogState.Checking ||
            current is UpdateDialogState.Available ||
            current is UpdateDialogState.Downloading ||
            current is UpdateDialogState.Verifying ||
            current is UpdateDialogState.PermissionNeeded
        ) return
        if (this.activity == null) {
            this.activity = activity
            this.appContext = activity.applicationContext
        }
        check(activity, manual = true)
    }

    // ---- checking ----

    private fun check(activity: Activity, manual: Boolean) {
        val ctx = activity.applicationContext
        val current = state
        if (manual && (current is UpdateDialogState.Downloading || current is UpdateDialogState.Verifying || current is UpdateDialogState.PermissionNeeded)) return
        if (!manual && current != UpdateDialogState.Hidden) return
        val gen = ++generation
        checkJob?.cancel()
        prefs(ctx).edit().putLong(KEY_LAST_CHECK, System.currentTimeMillis()).apply()
        if (manual) state = UpdateDialogState.Checking
        checkJob = scope.launch {
            val result = withContext(Dispatchers.IO) { fetchUpdate(ctx, flavorFor(ctx), currentVersion(ctx)) }
            if (gen != generation) return@launch
            applyResult(result, manual)
        }
    }

    private fun applyResult(result: FetchResult, manual: Boolean) {
        val ctx = appContext ?: return
        val act = activity
        when (result) {
            is FetchResult.Available -> {
                val update = result.update
                val key = versionKey(update.version) ?: update.version
                val p = prefs(ctx)
                val skipped = p.getString(KEY_SKIPPED, null) == key
                val dismissed = isDismissedRecently(p, key, System.currentTimeMillis())
                if (!manual && (skipped || dismissed)) {
                    state = UpdateDialogState.Hidden
                    return
                }
                if (act == null) {
                    state = UpdateDialogState.Hidden
                    if (UpdateNotifications.canNotify(ctx)) UpdateNotifications.notifyUpdate(ctx, update)
                    return
                }
                state = UpdateDialogState.Available(update)
                announce(ctx, act, update)
            }
            is FetchResult.UpToDate -> {
                state = if (manual) UpdateDialogState.UpToDate(result.currentVersion, result.latestVersion) else UpdateDialogState.Hidden
            }
            is FetchResult.Failed -> {
                state = if (manual && act != null) {
                    UpdateDialogState.Failed(null, UpdateStage.CHECK, result.failure)
                } else {
                    UpdateDialogState.Hidden
                }
            }
        }
    }

    private fun announce(ctx: Context, activity: Activity, update: UpdateInfo) {
        when {
            UpdateNotifications.canNotify(ctx) -> {
                pendingNotification = null
                UpdateNotifications.notifyUpdate(activity, update)
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !UpdateNotifications.hasPermission(ctx) -> {
                pendingNotification = update
                if (!permissionRequestInFlight) {
                    val request = notificationPermissionRequest
                    if (request != null) {
                        permissionRequestInFlight = true
                        runCatching { request() }.onFailure {
                            permissionRequestInFlight = false
                            pendingNotification = null
                            AppLog.w(TAG, "requesting notification permission", it)
                        }
                    } else {
                        pendingNotification = null
                    }
                }
            }
            else -> pendingNotification = null
        }
    }

    /** The activity's permission launcher's answer: post the waiting update notice if allowed. */
    fun onNotificationPermissionResult(granted: Boolean) {
        permissionRequestInFlight = false
        val ctx = appContext ?: return
        val pending = pendingNotification
        pendingNotification = null
        if (!granted || pending == null) return
        val showing = currentUpdate()?.version == pending.version && state != UpdateDialogState.Hidden
        if (showing && UpdateNotifications.canNotify(ctx)) UpdateNotifications.notifyUpdate(ctx, pending)
    }

    private fun fetchUpdate(context: Context, flavor: UpdateFlavor, currentVersion: String): FetchResult {
        val release = try {
            fetchRelease()
        } catch (e: ApiFailure) {
            return FetchResult.Failed(e.failure)
        } catch (e: IOException) {
            AppLog.w(TAG, "checking for updates: network error (${e.message})", e)
            return FetchResult.Failed(UpdateFailure.NETWORK)
        } catch (e: Exception) {
            AppLog.w(TAG, "checking for updates: ${e.message}", e)
            return FetchResult.Failed(UpdateFailure.UNKNOWN)
        }
        return when (val decision = decideUpdate(release, currentVersion, flavor)) {
            is UpdateCheck.Available -> {
                var update = decision.update
                decision.checksumAsset?.let { asset ->
                    val text = runCatching { fetchText(asset.downloadUrl) }.getOrNull()
                    val hash = checksumFor(text, update.assetName)
                    if (hash != null) {
                        update = update.copy(sha256 = hash)
                    } else {
                        AppLog.w(TAG, "checksum file ${asset.name} has no usable entry for ${update.assetName}")
                    }
                }
                FetchResult.Available(update)
            }
            is UpdateCheck.UpToDate -> FetchResult.UpToDate(decision.currentVersion, decision.latestVersion)
            is UpdateCheck.NoAsset -> FetchResult.Failed(UpdateFailure.NO_ASSET)
            is UpdateCheck.Unusable -> FetchResult.Failed(UpdateFailure.UNUSABLE)
        }
    }

    private fun open(url: String, accept: String): HttpURLConnection =
        (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = CONNECT_TIMEOUT_MS
            readTimeout = READ_TIMEOUT_MS
            instanceFollowRedirects = true
            setRequestProperty("Accept", accept)
            setRequestProperty("User-Agent", USER_AGENT)
        }

    private fun fetchRelease(): ReleaseInfo {
        val conn = open(API_URL, "application/vnd.github+json").apply {
            setRequestProperty("X-GitHub-Api-Version", "2022-11-28")
        }
        try {
            val code = conn.responseCode
            if (code != HttpURLConnection.HTTP_OK) {
                val failure = when (code) {
                    404 -> UpdateFailure.NO_RELEASE
                    403, 429 -> UpdateFailure.RATE_LIMIT
                    else -> UpdateFailure.INVALID_RESPONSE
                }
                AppLog.w(TAG, "update check answered HTTP $code")
                throw ApiFailure(failure)
            }
            val body = conn.inputStream.bufferedReader(Charsets.UTF_8).use { it.readText() }
            return parseRelease(body)
        } finally {
            runCatching { conn.disconnect() }
        }
    }

    private fun parseRelease(body: String): ReleaseInfo {
        val json = try {
            JSONObject(body)
        } catch (e: Exception) {
            AppLog.w(TAG, "reading the release answer: ${e.message}", e)
            throw ApiFailure(UpdateFailure.INVALID_RESPONSE)
        }
        val tag = optString(json, "tag_name") ?: throw ApiFailure(UpdateFailure.INVALID_RESPONSE)
        val assets = ArrayList<ReleaseAsset>()
        json.optJSONArray("assets")?.let { array ->
            for (i in 0 until array.length()) {
                val a = array.optJSONObject(i) ?: continue
                val name = optString(a, "name") ?: continue
                assets += ReleaseAsset(
                    name = name,
                    size = a.optLong("size", 0L),
                    downloadUrl = optString(a, "browser_download_url").orEmpty(),
                    digest = optString(a, "digest"),
                )
            }
        }
        return ReleaseInfo(
            tagName = tag,
            name = optString(json, "name").orEmpty(),
            body = optString(json, "body").orEmpty(),
            publishedAt = optString(json, "published_at").orEmpty(),
            htmlUrl = optString(json, "html_url").orEmpty(),
            assets = assets,
            prerelease = json.optBoolean("prerelease", false),
            draft = json.optBoolean("draft", false),
        )
    }

    private fun optString(obj: JSONObject, name: String): String? {
        if (!obj.has(name) || obj.isNull(name)) return null
        val value = obj.optString(name, "")
        return value.takeIf { it.isNotBlank() && it != "null" }
    }

    private fun fetchText(url: String): String {
        val conn = open(url, "application/octet-stream")
        try {
            val code = conn.responseCode
            if (code != HttpURLConnection.HTTP_OK) throw IOException("HTTP $code")
            val limit = 256 * 1024
            val out = StringBuilder()
            conn.inputStream.bufferedReader(Charsets.UTF_8).use { reader ->
                val buffer = CharArray(4096)
                while (out.length < limit) {
                    val read = reader.read(buffer, 0, minOf(buffer.size, limit - out.length))
                    if (read < 0) break
                    out.append(buffer, 0, read)
                }
            }
            return out.toString()
        } finally {
            runCatching { conn.disconnect() }
        }
    }

    // ---- modal actions ----

    /** "Update Now": downloads the offered APK, verifies it and opens the installer. */
    fun updateNow() {
        val update = (state as? UpdateDialogState.Available)?.update ?: return
        appContext?.let { UpdateNotifications.cancel(it) }
        pendingNotification = null
        beginDownload(update)
    }

    /** "Cancel" while downloading or verifying: removes the partial file and returns to the offer. */
    fun cancelDownload() {
        val current = state
        val update = when (current) {
            is UpdateDialogState.Downloading -> current.update
            is UpdateDialogState.Verifying -> current.update
            else -> return
        }
        generation++
        val job = downloadJob
        downloadJob = null
        job?.cancel()
        activeConnection?.let { runCatching { it.disconnect() } }
        activeConnection = null
        appContext?.let { cleanupDownloadDir(it) }
        pendingNotification = null
        state = UpdateDialogState.Available(update)
    }

    /** "Retry": checks again after a check failure, or downloads/installs again after a failed update. */
    fun retry() {
        val current = state as? UpdateDialogState.Failed ?: return
        val update = current.update ?: run {
            val act = activity
            if (act != null) check(act, manual = true) else close()
            return
        }
        if (current.stage == UpdateStage.INSTALL) {
            val ctx = appContext ?: return
            val apk = File(File(ctx.cacheDir, UPDATES_DIR), apkFileName(update.version))
            when {
                !apk.isFile -> beginDownload(update)
                canInstallFromUnknownSources(ctx) -> {
                    if (installApk(ctx, apk)) {
                        pendingNotification = null
                        UpdateNotifications.cancel(ctx)
                        state = UpdateDialogState.Hidden
                    } else {
                        state = UpdateDialogState.Failed(update, UpdateStage.INSTALL, UpdateFailure.INSTALL)
                    }
                }
                else -> {
                    state = UpdateDialogState.PermissionNeeded(update, apk)
                    openInstallSettings()
                }
            }
        } else {
            beginDownload(update)
        }
    }

    /** "Later" and a tap outside: dismisses the offer for now (the same version is not offered automatically for a day). */
    fun later() {
        val update = currentUpdate()
        hideAndCleanup(markDismissed = update != null, version = update?.version)
    }

    /** "Skip This Version": automatic checks stay quiet about this version; a manual check still shows it. */
    fun skipThisVersion() {
        val update = currentUpdate()
        if (update == null) {
            close()
            return
        }
        appContext?.let { ctx ->
            val key = versionKey(update.version) ?: update.version
            prefs(ctx).edit().putString(KEY_SKIPPED, key).apply()
        }
        hideAndCleanup(markDismissed = false, version = null)
    }

    /** "Done"/"Close" on a check result, or a back/outside tap while checking: hides without remembering anything. */
    fun close() {
        if (state == UpdateDialogState.Hidden) return
        hideAndCleanup(markDismissed = false, version = null)
    }

    /** Back press or a tap beside the modal. */
    fun dismissDialog() {
        val current = state
        if (current == UpdateDialogState.Hidden) return
        when (current) {
            // let the short checkmark animation and install launch finish
            is UpdateDialogState.Verifying -> Unit
            is UpdateDialogState.Checking, is UpdateDialogState.UpToDate -> close()
            is UpdateDialogState.Available, is UpdateDialogState.Downloading, is UpdateDialogState.PermissionNeeded -> later()
            is UpdateDialogState.Failed -> if (current.update != null) later() else close()
            UpdateDialogState.Hidden -> Unit
        }
    }

    /** Opens Android's "install unknown apps" page for this app. */
    fun openInstallSettings() {
        val ctx = activity ?: appContext ?: return
        val intent = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${ctx.packageName}")).apply {
            if (ctx !is Activity) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching { ctx.startActivity(intent) }.onFailure { AppLog.w(TAG, "opening the install permission settings", it) }
    }

    private fun currentUpdate(): UpdateInfo? = when (val s = state) {
        is UpdateDialogState.Available -> s.update
        is UpdateDialogState.Downloading -> s.update
        is UpdateDialogState.Verifying -> s.update
        is UpdateDialogState.PermissionNeeded -> s.update
        is UpdateDialogState.Failed -> s.update
        else -> null
    }

    private fun hideAndCleanup(markDismissed: Boolean, version: String?) {
        generation++
        val check = checkJob
        checkJob = null
        check?.cancel()
        val download = downloadJob
        downloadJob = null
        download?.cancel()
        activeConnection?.let { runCatching { it.disconnect() } }
        activeConnection = null
        appContext?.let { ctx ->
            cleanupDownloadDir(ctx)
            UpdateNotifications.cancel(ctx)
            if (markDismissed && version != null) {
                val key = versionKey(version) ?: version
                prefs(ctx).edit()
                    .putString(KEY_DISMISSED, key)
                    .putLong(KEY_DISMISSED_AT, System.currentTimeMillis())
                    .apply()
            }
        }
        pendingNotification = null
        permissionRequestInFlight = false
        state = UpdateDialogState.Hidden
    }

    // ---- downloading, verifying, installing ----

    private fun beginDownload(update: UpdateInfo) {
        val ctx = appContext ?: return
        generation++
        val previousCheck = checkJob
        checkJob = null
        previousCheck?.cancel()
        val previousDownload = downloadJob
        downloadJob = null
        previousDownload?.cancel()
        activeConnection?.let { runCatching { it.disconnect() } }
        activeConnection = null
        cleanupDownloadDir(ctx)
        val dir = File(ctx.cacheDir, UPDATES_DIR).apply { mkdirs() }
        val target = File(dir, apkFileName(update.version))
        val part = File(dir, target.name + ".part")
        state = UpdateDialogState.Downloading(update, 0L, update.assetSize, 0L)
        downloadJob = scope.launch {
            var stage = UpdateStage.DOWNLOAD
            try {
                val apk = withContext(Dispatchers.IO) {
                    downloadApk(update, part, target) { downloaded, total, speed ->
                        withContext(Dispatchers.Main) {
                            val showing = state as? UpdateDialogState.Downloading
                            if (showing != null && showing.update.version == update.version) {
                                state = UpdateDialogState.Downloading(update, downloaded, total, speed)
                            }
                        }
                    }
                }
                if (!isActive) return@launch
                stage = UpdateStage.VERIFY
                state = UpdateDialogState.Verifying(update, apk)
                val verifyStarted = SystemClock.elapsedRealtime()
                val actual = withContext(Dispatchers.IO) { sha256Of(apk) }
                val expected = update.sha256
                if (expected != null && !expected.equals(actual, ignoreCase = true)) {
                    AppLog.w(TAG, "update checksum mismatch for ${update.version}")
                    withContext(Dispatchers.IO) { apk.delete() }
                    state = UpdateDialogState.Failed(update, UpdateStage.VERIFY, UpdateFailure.VERIFY)
                    return@launch
                }
                val elapsed = SystemClock.elapsedRealtime() - verifyStarted
                if (elapsed < MIN_VERIFY_SHOW_MS) delay(MIN_VERIFY_SHOW_MS - elapsed)
                if (!isActive) return@launch
                val ctxNow = appContext ?: run {
                    state = UpdateDialogState.Hidden
                    return@launch
                }
                if (!canInstallFromUnknownSources(ctxNow)) {
                    state = UpdateDialogState.PermissionNeeded(update, apk)
                    openInstallSettings()
                    return@launch
                }
                stage = UpdateStage.INSTALL
                if (installApk(ctxNow, apk)) {
                    pendingNotification = null
                    UpdateNotifications.cancel(ctxNow)
                    state = UpdateDialogState.Hidden
                } else {
                    state = UpdateDialogState.Failed(update, UpdateStage.INSTALL, UpdateFailure.INSTALL)
                }
            } catch (e: CancellationException) {
                runCatching { part.delete(); target.delete() }
                throw e
            } catch (e: Exception) {
                AppLog.w(TAG, "updating (${stage.name.lowercase(Locale.ROOT)}): ${e.message}", e)
                runCatching { part.delete(); target.delete() }
                val current = state
                if (current is UpdateDialogState.Downloading || current is UpdateDialogState.Verifying || current is UpdateDialogState.PermissionNeeded) {
                    val failure = when (stage) {
                        UpdateStage.VERIFY -> UpdateFailure.VERIFY
                        UpdateStage.INSTALL -> UpdateFailure.INSTALL
                        else -> UpdateFailure.DOWNLOAD
                    }
                    state = UpdateDialogState.Failed(update, stage, failure)
                }
            }
        }
    }

    private suspend fun downloadApk(
        update: UpdateInfo,
        part: File,
        target: File,
        onProgress: suspend (downloaded: Long, total: Long, speed: Long) -> Unit,
    ): File {
        currentCoroutineContext().ensureActive()
        val conn = open(update.downloadUrl, "application/octet-stream")
        activeConnection = conn
        try {
            val code = conn.responseCode
            if (code != HttpURLConnection.HTTP_OK) throw IOException("HTTP $code")
            val headerTotal = conn.contentLengthLong
            val total = if (headerTotal > 0L) headerTotal else update.assetSize
            var downloaded = 0L
            var speed = 0L
            var windowBytes = 0L
            var windowAt = SystemClock.elapsedRealtime()
            var lastPosted = 0L
            conn.inputStream.use { input ->
                FileOutputStream(part).use { output ->
                    val buffer = ByteArray(BUFFER_SIZE)
                    while (true) {
                        currentCoroutineContext().ensureActive()
                        val read = input.read(buffer)
                        if (read < 0) break
                        if (read == 0) continue
                        output.write(buffer, 0, read)
                        downloaded += read
                        windowBytes += read
                        val now = SystemClock.elapsedRealtime()
                        val window = now - windowAt
                        if (window >= SPEED_WINDOW_MS) {
                            speed = windowBytes * 1000L / window
                            windowBytes = 0L
                            windowAt = now
                        }
                        if (now - lastPosted >= PROGRESS_EVERY_MS) {
                            lastPosted = now
                            onProgress(downloaded, total, speed)
                        }
                    }
                    output.flush()
                }
            }
            if (headerTotal > 0L && downloaded != headerTotal) throw IOException("incomplete download $downloaded/$headerTotal")
            if (downloaded <= 0L) throw IOException("empty download")
            onProgress(downloaded, if (total > 0L) total else downloaded, speed)
            if (target.exists() && !target.delete()) throw IOException("could not replace the old download")
            if (!part.renameTo(target)) {
                part.copyTo(target, overwrite = true)
                part.delete()
            }
            return target
        } finally {
            if (activeConnection === conn) activeConnection = null
            runCatching { conn.disconnect() }
        }
    }

    private fun cleanupDownloadDir(context: Context) {
        val dir = File(context.cacheDir, UPDATES_DIR)
        if (!dir.isDirectory) return
        dir.listFiles()?.forEach { file -> runCatching { file.delete() } }
    }

    private fun sha256Of(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buffer = ByteArray(BUFFER_SIZE)
            while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                if (read > 0) digest.update(buffer, 0, read)
            }
        }
        val bytes = digest.digest()
        val digits = "0123456789abcdef"
        val hex = CharArray(bytes.size * 2)
        for (i in bytes.indices) {
            val v = bytes[i].toInt() and 0xFF
            hex[i * 2] = digits[v ushr 4]
            hex[i * 2 + 1] = digits[v and 0x0F]
        }
        return String(hex)
    }

    private fun canInstallFromUnknownSources(context: Context): Boolean =
        runCatching { context.packageManager.canRequestPackageInstalls() }.getOrDefault(false)

    private fun installApk(context: Context, apk: File): Boolean {
        if (!apk.isFile) return false
        return try {
            val uri = FileProvider.getUriForFile(context, context.packageName + ".files", apk)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                clipData = ClipData.newRawUri("update", uri)
                if (context !is Activity) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(intent)
            true
        } catch (e: Exception) {
            AppLog.w(TAG, "opening the installer", e)
            false
        }
    }
}

private fun Context.findActivity(): Activity? {
    var context: Context? = this
    while (context is ContextWrapper) {
        if (context is Activity) return context
        context = context.baseContext
    }
    return null
}
