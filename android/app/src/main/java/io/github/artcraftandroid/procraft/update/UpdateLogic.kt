// i18n: literal file (pure update logic: version parsing, asset matching, checksum parsing and
// size/speed units; no UI prose. The dialog and manager wrap their words in tr()).
package io.github.artcraftandroid.procraft.update

import java.time.Instant
import java.time.OffsetDateTime
import java.util.Locale

/**
 * A semantic version: major.minor.patch and an optional pre-release (`beta`, `rc.1`, ...).
 * Ordering follows semver 2.0.0: numeric fields first, then pre-release identifiers (numeric
 * ones by value and below alphanumeric ones), a plain release ranking above any pre-release of
 * the same version, and build metadata ignored.
 */
data class SemVer(
    val major: Int,
    val minor: Int,
    val patch: Int,
    val preRelease: List<String> = emptyList(),
) : Comparable<SemVer> {
    val isPreRelease: Boolean get() = preRelease.isNotEmpty()

    override fun compareTo(other: SemVer): Int {
        if (major != other.major) return major.compareTo(other.major)
        if (minor != other.minor) return minor.compareTo(other.minor)
        if (patch != other.patch) return patch.compareTo(other.patch)
        // a release ranks above any pre-release of the same version
        if (preRelease.isEmpty() || other.preRelease.isEmpty()) return other.preRelease.size.compareTo(preRelease.size)
        val shared = minOf(preRelease.size, other.preRelease.size)
        for (i in 0 until shared) {
            val a = preRelease[i]
            val b = other.preRelease[i]
            val an = a.toLongOrNull()
            val bn = b.toLongOrNull()
            val order = when {
                an != null && bn != null -> an.compareTo(bn)
                an != null -> -1
                bn != null -> 1
                else -> a.compareTo(b)
            }
            if (order != 0) return order
        }
        return preRelease.size.compareTo(other.preRelease.size)
    }

    override fun toString(): String =
        "$major.$minor.$patch" + if (preRelease.isEmpty()) "" else "-" + preRelease.joinToString(".")
}

private val SEMVER = Regex("""^[vV]?(\d+)\.(\d+)(?:\.(\d+))?(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z.-]+)?$""")
private val NIGHTLY_SUFFIX = Regex("""-nightly\.\d{8}\.\d+$""", RegexOption.IGNORE_CASE)

/**
 * Parses a version (optionally prefixed with `v`, with build metadata ignored). A nightly suffix
 * (`-nightly.YYYYMMDD.N`, as app/build.gradle.kts names them) is dropped first: a nightly compares
 * as the version it was built from, so the release it came from is not offered as a newer one.
 */
fun parseVersion(text: String?): SemVer? {
    val raw = text?.trim()?.takeIf { it.isNotEmpty() } ?: return null
    val cleaned = NIGHTLY_SUFFIX.replace(raw, "")
    val m = SEMVER.matchEntire(cleaned) ?: return null
    val major = m.groupValues[1].toIntOrNull() ?: return null
    val minor = m.groupValues[2].toIntOrNull() ?: return null
    val patchText = m.groupValues[3]
    val patch = if (patchText.isEmpty()) 0 else patchText.toIntOrNull() ?: return null
    val pre = m.groupValues[4].takeIf { it.isNotEmpty() }?.split('.') ?: emptyList()
    return SemVer(major, minor, patch, pre)
}

/** A tag without its leading `v` (`v0.2.0` → `0.2.0`). */
fun stripTagPrefix(tag: String?): String {
    val t = tag?.trim().orEmpty()
    return if (t.startsWith("v") || t.startsWith("V")) t.substring(1) else t
}

/** How [a] ranks against [b], or null when either is not a semantic version. */
fun compareVersions(a: String?, b: String?): Int? {
    val va = parseVersion(a) ?: return null
    val vb = parseVersion(b) ?: return null
    return va.compareTo(vb)
}

/**
 * Whether [candidate] is newer than [current]. A build whose version cannot be read counts as older
 * than any valid release, so a development build is still offered the published one.
 */
fun isNewerVersion(candidate: String?, current: String?): Boolean {
    val c = parseVersion(candidate) ?: return false
    val cur = parseVersion(current) ?: return true
    return c > cur
}

/** The key a version is remembered by (skipped or dismissed): normalized, without `v` or nightly suffix. */
fun versionKey(text: String?): String? = parseVersion(text)?.toString()

/** The version badge's text: `v1.2.3`. */
fun versionBadge(version: String): String = if (version.startsWith("v", ignoreCase = true)) version else "v$version"

/** GitHub's `published_at` (ISO-8601) in epoch milliseconds, or null when absent or unreadable. */
fun parsePublishedAt(text: String?): Long? {
    val raw = text?.trim()?.takeIf { it.isNotEmpty() } ?: return null
    return runCatching { Instant.parse(raw).toEpochMilli() }.getOrNull()
        ?: runCatching { OffsetDateTime.parse(raw).toInstant().toEpochMilli() }.getOrNull()
}

private val ARM64_TOKEN = Regex("""(^|[^a-z0-9])arm64(-v8a)?([^a-z0-9]|$)""")

/** Whether a release asset's name is built for [abi] (`arm64-v8a` matches both `arm64-v8a` and `arm64` names). */
fun matchesAbi(assetName: String, abi: String = "arm64-v8a"): Boolean {
    val name = assetName.lowercase(Locale.ROOT)
    val wanted = abi.lowercase(Locale.ROOT)
    return when (wanted) {
        "arm64-v8a", "arm64" -> ("arm64-v8a" in name || ARM64_TOKEN.containsMatchIn(name) || "aarch64" in name) && "armeabi" !in name
        "armeabi-v7a", "armeabi" -> "armeabi" in name
        "x86_64", "x86-64" -> "x86_64" in name || "x86-64" in name
        else -> wanted in name
    }
}

/** Whether an asset belongs to [flavor]: Pocket's carry `pocket` in their name, the full app's do not. */
fun matchesFlavor(assetName: String, flavor: UpdateFlavor): Boolean {
    val pocket = assetName.contains("pocket", ignoreCase = true)
    return when (flavor) {
        UpdateFlavor.POCKET -> pocket
        UpdateFlavor.FULL -> !pocket
    }
}

/**
 * The APK of [assets] for [flavor] and [abi]. Release workflow names look like
 * `procraft-0.2.0-android-arm64.apk` (Full) and `procraft-pocket-0.1.0-android-arm64.apk` (Pocket);
 * names with `arm64-v8a` or `full` are matched too. Legacy (armeabi-v7a) and x86_64 builds are never picked.
 */
fun selectApkAsset(assets: List<ReleaseAsset>, flavor: UpdateFlavor, abi: String = "arm64-v8a"): ReleaseAsset? {
    val matching = assets.filter { asset ->
        asset.name.endsWith(".apk", ignoreCase = true) && matchesFlavor(asset.name, flavor) && matchesAbi(asset.name, abi)
    }
    if (matching.isEmpty()) return null
    return matching.maxByOrNull { assetScore(it.name, flavor, abi) }
}

private fun assetScore(name: String, flavor: UpdateFlavor, abi: String): Int {
    val lower = name.lowercase(Locale.ROOT)
    var score = 0
    if (flavor == UpdateFlavor.FULL && "full" in lower) score += 4
    if (abi.lowercase(Locale.ROOT) in lower) score += 2
    return score
}

/** The version an asset's name carries (`procraft-pocket-0.1.0-alpha-android-arm64.apk` → `0.1.0-alpha`), if readable. */
fun versionFromAssetName(assetName: String, flavor: UpdateFlavor): String? {
    val lower = assetName.lowercase(Locale.ROOT)
    val marker = "-android-"
    val at = lower.lastIndexOf(marker)
    if (at <= 0) return null
    var head = assetName.substring(0, at)
    val prefix = if (flavor == UpdateFlavor.POCKET) "procraft-pocket-" else "procraft-"
    if (head.startsWith(prefix, ignoreCase = true)) head = head.substring(prefix.length)
    return parseVersion(head)?.toString()
}

/**
 * The version an update is compared and offered as. Full releases use the tag (`v0.2.0` → `0.2.0`).
 * Pocket releases share the Full tag while their APK carries Pocket's own version, so for Pocket
 * the version is read from the selected asset's name, falling back to the tag.
 */
fun candidateVersion(tagName: String, flavor: UpdateFlavor, assetName: String?): String {
    val tagged = stripTagPrefix(tagName)
    if (flavor == UpdateFlavor.POCKET && assetName != null) {
        versionFromAssetName(assetName, flavor)?.let { return it }
    }
    return parseVersion(tagged)?.toString() ?: tagged
}

private val SHA256_HEX = Regex("""^[0-9a-f]{64}$""")

/** A SHA-256 as 64 lower-case hex digits, from `sha256:<hex>`, `<hex>`, or anything else (null). */
fun normalizeSha256(value: String?): String? {
    val raw = value?.trim()?.lowercase(Locale.ROOT) ?: return null
    val hex = raw.removePrefix("sha256:").trim()
    return hex.takeIf { SHA256_HEX.matches(it) }
}

/**
 * The hash [text] lists for [assetName]: `sha256sum` format (`<hash>  <file>` or `<hash> *<file>`,
 * as in the release's `SHA256SUMS.txt`), or a file holding just one hash.
 */
fun checksumFor(text: String?, assetName: String): String? {
    if (text.isNullOrBlank()) return null
    var single: String? = null
    for (raw in text.lineSequence()) {
        val line = raw.trim()
        if (line.isEmpty()) continue
        val tokens = line.split(Regex("""\s+"""), limit = 2)
        val hash = normalizeSha256(tokens[0]) ?: continue
        if (tokens.size == 1) {
            if (single == null) single = hash
            continue
        }
        val listed = tokens[1].trim().removePrefix("*").replace('\\', '/').substringAfterLast('/')
        if (listed == assetName) return hash
    }
    return single
}

/** The release's checksum file for [apkAssetName], if it publishes one alongside the APKs. */
fun findChecksumAsset(assets: List<ReleaseAsset>, apkAssetName: String): ReleaseAsset? {
    val candidates = assets.filter { asset ->
        asset.downloadUrl.isNotBlank() &&
            !asset.name.equals(apkAssetName, ignoreCase = true) &&
            !asset.name.endsWith(".apk", ignoreCase = true)
    }
    return candidates.firstOrNull { it.name.equals("SHA256SUMS.txt", ignoreCase = true) }
        ?: candidates.firstOrNull {
            it.name.equals("$apkAssetName.sha256", ignoreCase = true) || it.name.equals("$apkAssetName.sha256sum", ignoreCase = true)
        }
        ?: candidates.firstOrNull {
            val n = it.name.lowercase(Locale.ROOT)
            ("sha256" in n || "checksum" in n) && (n.endsWith(".txt") || n.endsWith(".sha256") || n.endsWith(".sha256sum") || n.endsWith(".sums"))
        }
}

/**
 * What to do with [release] for a build at [currentVersion]: offer its matching APK when that is
 * newer, say it is not newer, or say why it cannot be used. [checksumText] is the content of the
 * release's checksum file when the caller has already read it (otherwise [UpdateCheck.Available]
 * names the asset to read when the APK lacks a `digest`).
 */
fun decideUpdate(
    release: ReleaseInfo,
    currentVersion: String,
    flavor: UpdateFlavor,
    abi: String = "arm64-v8a",
    checksumText: String? = null,
): UpdateCheck {
    if (release.draft || release.prerelease) return UpdateCheck.Unusable("release ${release.tagName} is a draft or pre-release")
    val asset = selectApkAsset(release.assets, flavor, abi)
    val latestLabel = candidateVersion(release.tagName, flavor, asset?.name)
    val parsed = parseVersion(latestLabel) ?: return UpdateCheck.Unusable("version \"${stripTagPrefix(release.tagName)}\" is not a semantic version")
    val version = parsed.toString()
    if (!isNewerVersion(version, currentVersion)) return UpdateCheck.UpToDate(currentVersion, version)
    if (asset == null) return UpdateCheck.NoAsset(version, "no ${flavor.name.lowercase(Locale.ROOT)} $abi APK in ${release.tagName}")
    if (asset.downloadUrl.isBlank()) return UpdateCheck.NoAsset(version, "asset ${asset.name} has no download URL")
    val digest = normalizeSha256(asset.digest)
    val checksumAsset = if (digest == null) findChecksumAsset(release.assets, asset.name) else null
    val checksum = digest ?: checksumText?.let { checksumFor(it, asset.name) }
    val update = UpdateInfo(
        version = version,
        tagName = release.tagName,
        releaseName = release.name.ifBlank { release.tagName },
        notes = ChangelogParser.parse(release.body),
        publishedAt = release.publishedAt,
        publishedAtMs = parsePublishedAt(release.publishedAt),
        assetName = asset.name,
        assetSize = asset.size,
        downloadUrl = asset.downloadUrl,
        sha256 = checksum,
        releaseUrl = release.htmlUrl,
    )
    return UpdateCheck.Available(update, if (checksum == null) checksumAsset else null)
}

/** The APK's file name in the app's cache: `ProCraft-<version>.apk`, with unsafe characters replaced. */
fun apkFileName(version: String): String {
    val safe = buildString {
        for (c in version) append(if (c.isLetterOrDigit() || c == '.' || c == '-' || c == '_') c else '_')
    }
    return "ProCraft-${safe.ifEmpty { "update" }}.apk"
}

/** [bytes] in B, KB, MB or GB (binary units, one decimal from MB up). */
fun formatBytes(bytes: Long): String {
    val b = bytes.coerceAtLeast(0L)
    return when {
        b >= (1L shl 30) -> String.format(Locale.US, "%.2f GB", b / (1024.0 * 1024.0 * 1024.0))
        b >= (1L shl 20) -> String.format(Locale.US, "%.1f MB", b / (1024.0 * 1024.0))
        b >= (1L shl 10) -> String.format(Locale.US, "%.0f KB", b / 1024.0)
        else -> "$b B"
    }
}

/** A download speed: KB/s under 1 MB/s, MB/s from there up. */
fun formatSpeed(bytesPerSecond: Long): String {
    val b = bytesPerSecond.coerceAtLeast(0L)
    return when {
        b >= (1L shl 20) -> String.format(Locale.US, "%.2f MB/s", b / (1024.0 * 1024.0))
        b >= (1L shl 10) -> String.format(Locale.US, "%.0f KB/s", b / 1024.0)
        else -> "$b B/s"
    }
}

/** How far a download has got, 0 to 100 (0 when the total is unknown). */
fun percentOf(downloaded: Long, total: Long): Int =
    if (total <= 0L) 0 else ((downloaded.coerceAtLeast(0L).toDouble() / total.toDouble()) * 100.0).toInt().coerceIn(0, 100)
