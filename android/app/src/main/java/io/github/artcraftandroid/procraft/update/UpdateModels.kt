package io.github.artcraftandroid.procraft.update

/** The two editions of the Android app (the `edition` product flavors of app/build.gradle.kts). */
enum class UpdateFlavor { FULL, POCKET }

/** One downloadable file of a GitHub release. */
data class ReleaseAsset(
    val name: String,
    val size: Long = 0L,
    val downloadUrl: String = "",
    /** GitHub's `digest` field: `sha256:<64 hex>`, when the release has one. */
    val digest: String? = null,
)

/** The parts of GitHub's `repos/{owner}/{repo}/releases/latest` answer the updater uses. */
data class ReleaseInfo(
    val tagName: String,
    val name: String = "",
    val body: String = "",
    val publishedAt: String = "",
    val htmlUrl: String = "",
    val assets: List<ReleaseAsset> = emptyList(),
    val prerelease: Boolean = false,
    val draft: Boolean = false,
)

/** A release's notes, grouped the way the update dialog shows them. */
data class ReleaseNotes(
    val newFeatures: List<String> = emptyList(),
    val fixes: List<String> = emptyList(),
    val improvements: List<String> = emptyList(),
    /** Lines that fit no category, or a plain release body. */
    val other: List<String> = emptyList(),
) {
    val isEmpty: Boolean get() = newFeatures.isEmpty() && fixes.isEmpty() && improvements.isEmpty() && other.isEmpty()

    /** Whether at least one of the three named sections has something. */
    val hasCategorized: Boolean get() = newFeatures.isNotEmpty() || fixes.isNotEmpty() || improvements.isNotEmpty()
}

/** A newer release ready to be offered, downloaded and installed. */
data class UpdateInfo(
    /** The newer version (Pocket's own version for the Pocket edition), normalized, without a leading v. */
    val version: String,
    val tagName: String,
    val releaseName: String,
    val notes: ReleaseNotes,
    val publishedAt: String,
    val publishedAtMs: Long?,
    val assetName: String,
    val assetSize: Long,
    val downloadUrl: String,
    /** Lower-case hex SHA-256 of the APK, when the release publishes one (asset digest or checksum asset). */
    val sha256: String?,
    val releaseUrl: String,
)

/** What [decideUpdate] makes of the latest release. */
sealed interface UpdateCheck {
    /**
     * [checksumAsset] is set when the APK asset has no `digest` and the release carries a checksum file
     * the caller should read to fill in [UpdateInfo.sha256].
     */
    data class Available(val update: UpdateInfo, val checksumAsset: ReleaseAsset? = null) : UpdateCheck

    data class UpToDate(val currentVersion: String, val latestVersion: String) : UpdateCheck

    /** The release is newer, but has no package built for this edition and ABI (or it cannot be downloaded). */
    data class NoAsset(val latestVersion: String, val reason: String) : UpdateCheck

    /** The release cannot be used as an update at all (a draft or pre-release, or an unreadable version). */
    data class Unusable(val reason: String) : UpdateCheck
}
