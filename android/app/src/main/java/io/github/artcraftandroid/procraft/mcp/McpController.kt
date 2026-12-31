package io.github.artcraftandroid.procraft.mcp

import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Handler
import android.os.Looper
import io.github.artcraftandroid.procraft.AppLog
import io.github.artcraftandroid.procraft.core.CanvasSession
import io.github.artcraftandroid.procraft.core.McpHost
import io.github.artcraftandroid.procraft.core.McpServer
import io.github.artcraftandroid.procraft.core.McpStatus
import java.io.ByteArrayOutputStream
import java.io.File
import java.lang.ref.WeakReference
import java.net.Inet4Address
import java.net.NetworkInterface
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

/**
 * Owns the process-wide MCP server the Full and Pocket interfaces share: its persisted settings
 * (off first), the connection token, and the last open artwork session. The Rust core does the
 * work; this only supplies the app's folders, preferences, LAN addresses and a screenshot hook.
 */
object McpController {
    private const val PREFS = "mcp"
    private const val KEY_ENABLED = "enabled"
    private const val KEY_PORT = "port"
    private const val KEY_LAN = "allow_lan"
    private const val KEY_TOKEN = "token"
    private const val KEY_PREFS_JSON = "prefs_json"
    const val DEFAULT_PORT = 8765

    private val lock = Any()
    private var appContext: Context? = null
    private var server: McpServer? = null
    private var restored = false
    private val activity = AtomicReference<WeakReference<Activity>?>(null)

    private class AndroidMcpHost(private val app: Context) : McpHost {
        override fun galleryRoot(): String = File(app.filesDir, "artworks").absolutePath
        override fun palettesPath(): String = File(app.filesDir, "palettes.json").absolutePath
        override fun pluginsDir(): String = File(app.filesDir, "plugins").absolutePath
        override fun prefsJson(): String =
            app.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY_PREFS_JSON, "{}") ?: "{}"
        override fun setPrefsJson(json: String) {
            app.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(KEY_PREFS_JSON, json).apply()
        }
        override fun screenshotPng(): ByteArray? = captureScreenshot()
        override fun exportMp4(path: String, fps: Float): Boolean = false
        override fun lanAddresses(): List<String> = localLanAddresses()
    }

    private fun prefs(context: Context) = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private fun ensureServer(context: Context): McpServer {
        val app = context.applicationContext
        synchronized(lock) {
            appContext = app
            server?.let { return it }
            return McpServer(AndroidMcpHost(app)).also { server = it }
        }
    }

    /** Records the app context and restarts the server if it was left on. */
    fun restore(context: Context) {
        val app = context.applicationContext
        synchronized(lock) {
            appContext = app
            if (restored) return
            restored = true
        }
        val p = prefs(app)
        if (!p.getBoolean(KEY_ENABLED, false)) return
        Thread {
            runCatching {
                val srv = ensureServer(app)
                if (!srv.status().running) {
                    val port = p.getInt(KEY_PORT, DEFAULT_PORT).coerceIn(1024, 65535)
                    val lan = p.getBoolean(KEY_LAN, false)
                    val token = p.getString(KEY_TOKEN, null)?.takeIf { it.isNotBlank() }
                    val status = srv.start(port.toUInt(), lan, token)
                    saveStatus(app, status)
                }
            }.onFailure { AppLog.e("ProCraft", "starting MCP server", it) }
        }.start()
    }

    fun isEnabled(context: Context): Boolean = prefs(context).getBoolean(KEY_ENABLED, false)

    fun currentStatus(context: Context): McpStatus = ensureServer(context).status()

    fun savedPort(context: Context): Int = prefs(context).getInt(KEY_PORT, DEFAULT_PORT).coerceIn(1024, 65535)

    fun savedAllowLan(context: Context): Boolean = prefs(context).getBoolean(KEY_LAN, false)

    private fun saveStatus(context: Context, status: McpStatus) {
        prefs(context).edit()
            .putInt(KEY_PORT, status.port.toInt())
            .putBoolean(KEY_LAN, status.allowLan)
            .putString(KEY_TOKEN, status.token)
            .apply()
    }

    /** Starts (or restarts) the server with [port], [allowLan] and [token] (reusing the saved one when null). */
    @Synchronized
    fun start(context: Context, port: Int, allowLan: Boolean, token: String?): McpStatus {
        val app = context.applicationContext
        val srv = ensureServer(app)
        val p = prefs(app)
        val useToken = token?.takeIf { it.isNotBlank() } ?: p.getString(KEY_TOKEN, null)?.takeIf { it.isNotBlank() }
        val status = srv.start(port.coerceIn(1024, 65535).toUInt(), allowLan, useToken)
        p.edit().putBoolean(KEY_ENABLED, true).apply()
        saveStatus(app, status)
        return status
    }

    @Synchronized
    fun stop(context: Context): McpStatus {
        val app = context.applicationContext
        val srv = ensureServer(app)
        val status = srv.stop()
        prefs(app).edit().putBoolean(KEY_ENABLED, false).apply()
        saveStatus(app, status)
        return status
    }

    @Synchronized
    fun regenerateToken(context: Context): McpStatus {
        val app = context.applicationContext
        val srv = ensureServer(app)
        val status = srv.regenerateToken()
        saveStatus(app, status)
        return status
    }

    /** Keeps the backend pointed at the artwork the app has open (or none). */
    fun onSessionChanged(session: CanvasSession?) {
        val srv = synchronized(lock) { server } ?: return
        runCatching { srv.setSession(session) }.onFailure { AppLog.e("ProCraft", "pointing MCP at the artwork", it) }
    }

    /** The activity whose screen the screenshot tool captures. */
    fun attachActivity(current: Activity) {
        activity.set(WeakReference(current))
    }

    fun detachActivity(current: Activity) {
        val held = activity.get()?.get()
        if (held === current) activity.set(null)
    }

    private fun captureScreenshot(): ByteArray? {
        val current = activity.get()?.get() ?: return null
        if (Looper.myLooper() == Looper.getMainLooper()) return drawScreenshot(current)
        val latch = CountDownLatch(1)
        val result = AtomicReference<ByteArray?>(null)
        Handler(Looper.getMainLooper()).post {
            try {
                result.set(drawScreenshot(current))
            } catch (e: Throwable) {
                AppLog.e("ProCraft", "capturing a screenshot for MCP", e)
            } finally {
                latch.countDown()
            }
        }
        if (!latch.await(3, TimeUnit.SECONDS)) return null
        return result.get()
    }

    private fun drawScreenshot(current: Activity): ByteArray? {
        val view = current.window?.decorView ?: return null
        val width = view.width
        val height = view.height
        if (width <= 0 || height <= 0) return null
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        return try {
            val canvas = Canvas(bitmap)
            view.draw(canvas)
            ByteArrayOutputStream().use { out ->
                if (!bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)) return null
                out.toByteArray()
            }
        } finally {
            bitmap.recycle()
        }
    }

    private fun localLanAddresses(): List<String> {
        val found = mutableListOf<String>()
        runCatching {
            val interfaces = NetworkInterface.getNetworkInterfaces() ?: return@runCatching
            for (iface in Collections.list(interfaces)) {
                if (!iface.isUp || iface.isLoopback) continue
                for (address in Collections.list(iface.inetAddresses)) {
                    if (address is Inet4Address && !address.isLoopbackAddress && !address.isLinkLocalAddress) {
                        address.hostAddress?.let(found::add)
                    }
                }
            }
        }.onFailure { AppLog.e("ProCraft", "listing network addresses", it) }
        return found.distinct()
    }
}
