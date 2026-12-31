package io.github.artcraftandroid.procraft.update

import java.io.File

/** Which step of the update flow a failure came from. */
enum class UpdateStage { CHECK, DOWNLOAD, VERIFY, INSTALL }

/** Why an update check, download, verification or installation did not go through. */
enum class UpdateFailure {
    NETWORK,
    RATE_LIMIT,
    NO_RELEASE,
    INVALID_RESPONSE,
    NO_ASSET,
    UNUSABLE,
    DOWNLOAD,
    VERIFY,
    INSTALL,
    UNKNOWN,
}

/** What the update modal shows; [Hidden] means no modal. */
sealed interface UpdateDialogState {
    data object Hidden : UpdateDialogState

    /** A manual check or a tap on the update notification is asking GitHub. */
    data object Checking : UpdateDialogState

    /** The installed build is the newest (or newer); shown only for a manual check. */
    data class UpToDate(val currentVersion: String, val latestVersion: String) : UpdateDialogState

    /** A newer release with a matching APK is ready to be downloaded. */
    data class Available(val update: UpdateInfo) : UpdateDialogState

    data class Downloading(
        val update: UpdateInfo,
        val downloaded: Long,
        val total: Long,
        val speedBytesPerSecond: Long = 0L,
    ) : UpdateDialogState

    /** The APK is on disk and being checked; the dialog shows the checkmark burst and "Preparing installer…". */
    data class Verifying(val update: UpdateInfo, val apk: File) : UpdateDialogState

    /** Android needs the user to allow installs from this app before the installer can open. */
    data class PermissionNeeded(val update: UpdateInfo, val apk: File) : UpdateDialogState

    /** Something failed; [update] is null when the check itself failed. */
    data class Failed(val update: UpdateInfo?, val stage: UpdateStage, val failure: UpdateFailure) : UpdateDialogState
}
