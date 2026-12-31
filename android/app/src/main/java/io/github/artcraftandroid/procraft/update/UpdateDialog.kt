package io.github.artcraftandroid.procraft.update

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.PopupProperties
import io.github.artcraftandroid.procraft.tr
import io.github.artcraftandroid.procraft.ui.MATCHED_POPUP_TEXT
import io.github.artcraftandroid.procraft.ui.Motion
import io.github.artcraftandroid.procraft.ui.Pc
import io.github.artcraftandroid.procraft.ui.PcPopup
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlin.math.cos
import kotlin.math.sin

// dark glass, or light with the light interface (as AlertUi.kt's alerts)
private const val DIALOG_DIM = 0.7f
private const val DIALOG_START_SCALE = 1.1f

/** The dialog's colours, for the light or dark interface. */
private data class UpdateDialogPalette(
    val fill: Color,
    val edge: Color,
    val titleInk: Color,
    val bodyInk: Color,
    val dimInk: Color,
    val accent: Color,
    val onAccent: Color,
    val buttonFill: Color,
    val buttonInk: Color,
    val track: Color,
)

private fun updateDialogPalette(light: Boolean): UpdateDialogPalette = if (light) {
    UpdateDialogPalette(
        fill = Color(0xF2E3E3E3),
        edge = Color(0x14000000),
        titleInk = Color(0xFF222222),
        bodyInk = Color(0xFF3A3A3A),
        dimInk = Color(0x99000000),
        accent = Pc.Accent,
        onAccent = Color.White,
        buttonFill = Color(0xFFD4D4D4),
        buttonInk = Color.Black,
        track = Color(0x33000000),
    )
} else {
    UpdateDialogPalette(
        fill = Color(0xF21E1E1E),
        edge = Color(0x24FFFFFF),
        titleInk = Color(0xFFE4E4E4),
        bodyInk = Color(0xFFC5C5C5),
        dimInk = Color(0x99FFFFFF),
        accent = Pc.Accent,
        onAccent = Color.White,
        buttonFill = Color(0xFF2D2D2D),
        buttonInk = Color.White,
        track = Color(0x33FFFFFF),
    )
}

/**
 * The update modal over the whole interface while [state] is anything but [UpdateDialogState.Hidden]:
 * checking, up to date, a new version's notes and actions, download progress, verification, the
 * install permission, or a failure with Retry. Back press and taps beside the panel go through
 * [onDismiss] (by default [UpdateManager.dismissDialog]). [light] picks the light palette in the
 * phone interface, whose own light setting does not set [Pc.light].
 */
@Composable
fun UpdateDialogHost(
    state: UpdateDialogState = UpdateManager.state,
    onDismiss: () -> Unit = { UpdateManager.dismissDialog() },
    light: Boolean = Pc.light,
) {
    val last = remember { arrayOfNulls<UpdateDialogState>(1) }
    val visible = state != UpdateDialogState.Hidden
    if (visible) last[0] = state
    val shown by animateFloatAsState(
        if (visible) 1f else 0f,
        if (visible) tween(300, easing = Motion.EaseInOut) else tween(350, easing = Motion.EaseOut),
        label = "",
    )
    val kept = last[0]
    if (kept == null || kept == UpdateDialogState.Hidden || shown <= 0f) return
    val palette = updateDialogPalette(light)
    val dismiss = rememberUpdatedState(onDismiss)
    val open = rememberUpdatedState(visible)
    PcPopup(
        textScale = MATCHED_POPUP_TEXT,
        alignment = Alignment.Center,
        onDismissRequest = { if (open.value) dismiss.value() },
        properties = PopupProperties(focusable = visible, clippingEnabled = false),
    ) {
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = DIALOG_DIM * shown))
                .pointerInput(Unit) {
                    awaitEachGesture {
                        awaitFirstDown().consume()
                        if (waitForUpOrCancellation() != null && open.value) dismiss.value()
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            Box(
                Modifier
                    .padding(horizontal = 18.dp, vertical = 24.dp)
                    .widthIn(max = 480.dp)
                    .fillMaxWidth()
                    .graphicsLayer {
                        alpha = shown
                        val k = DIALOG_START_SCALE + (1f - DIALOG_START_SCALE) * shown
                        scaleX = k
                        scaleY = k
                    }
                    .clip(RoundedCornerShape(24.dp))
                    .background(palette.fill)
                    .border(1.dp, palette.edge, RoundedCornerShape(24.dp))
                    // keep taps and drags inside the panel from reaching the dimmed backdrop or scrolling it
                    .pointerInput(Unit) {
                        awaitPointerEventScope {
                            while (true) {
                                awaitPointerEvent().changes.forEach { it.consume() }
                            }
                        }
                    },
            ) {
                Column(
                    Modifier
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 22.dp, vertical = 20.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    when (val current = kept) {
                        null, UpdateDialogState.Hidden -> Unit
                        UpdateDialogState.Checking -> CheckingContent(palette)
                        is UpdateDialogState.UpToDate -> UpToDateContent(current, palette)
                        is UpdateDialogState.Available -> AvailableContent(current, palette)
                        is UpdateDialogState.Downloading -> DownloadingContent(current, palette)
                        is UpdateDialogState.Verifying -> VerifyingContent(current, palette)
                        is UpdateDialogState.PermissionNeeded -> PermissionContent(current, palette)
                        is UpdateDialogState.Failed -> FailedContent(current, palette)
                    }
                }
            }
        }
    }
}

@Composable
private fun CheckingContent(palette: UpdateDialogPalette) {
    Spacer(Modifier.height(6.dp))
    UpdateSpinner(palette, Modifier.size(56.dp))
    Spacer(Modifier.height(18.dp))
    DialogTitle(tr("Checking for updates…"), palette)
    Spacer(Modifier.height(8.dp))
    DialogBody(tr("Looking for a newer version of ProCraft."), palette)
    Spacer(Modifier.height(20.dp))
    UpdateDialogButton(tr("Cancel"), palette.buttonFill, palette.buttonInk, Modifier.fillMaxWidth()) {
        UpdateManager.close()
    }
}

@Composable
private fun UpToDateContent(current: UpdateDialogState.UpToDate, palette: UpdateDialogPalette) {
    Spacer(Modifier.height(4.dp))
    CheckBurstBadge(palette, check = 1f, burst = 1f, modifier = Modifier.size(64.dp))
    Spacer(Modifier.height(14.dp))
    DialogTitle(tr("You're up to date"), palette)
    Spacer(Modifier.height(10.dp))
    DialogBody(tr("Installed version: {0}", versionBadge(current.currentVersion)), palette)
    Spacer(Modifier.height(2.dp))
    DialogBody(tr("Latest version: {0}", versionBadge(current.latestVersion)), palette)
    Spacer(Modifier.height(20.dp))
    UpdateDialogButton(tr("OK"), palette.accent, palette.onAccent, Modifier.fillMaxWidth()) {
        UpdateManager.close()
    }
}

@Composable
private fun AvailableContent(current: UpdateDialogState.Available, palette: UpdateDialogPalette) {
    val update = current.update
    Spacer(Modifier.height(2.dp))
    VersionPill(versionBadge(update.version), palette)
    Spacer(Modifier.height(12.dp))
    DialogTitle(tr("Update available"), palette)
    if (update.releaseName.isNotBlank()) {
        Spacer(Modifier.height(6.dp))
        Text(
            update.releaseName,
            color = palette.titleInk,
            fontSize = 17.sp,
            lineHeight = 22.sp,
            fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth(),
        )
    }
    val date = rememberPublishedDate(update)
    val meta = buildList<String> {
        if (date != null) add(date)
        if (update.assetSize > 0L) add(formatBytes(update.assetSize))
    }
    if (meta.isNotEmpty()) {
        Spacer(Modifier.height(6.dp))
        Text(
            if (meta.size >= 2) tr("{0} · {1}", meta[0], meta[1]) else meta[0],
            color = palette.dimInk,
            fontSize = 13.sp,
            lineHeight = 18.sp,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth(),
        )
    }
    if (!update.notes.isEmpty) {
        Spacer(Modifier.height(16.dp))
        Box(Modifier.fillMaxWidth().height(1.dp).background(palette.edge))
        Spacer(Modifier.height(14.dp))
        NotesSections(update.notes, palette)
    }
    Spacer(Modifier.height(20.dp))
    UpdateDialogButton(tr("Update Now"), palette.accent, palette.onAccent, Modifier.fillMaxWidth()) {
        UpdateManager.updateNow()
    }
    Spacer(Modifier.height(10.dp))
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        UpdateDialogButton(tr("Later"), palette.buttonFill, palette.buttonInk, Modifier.weight(1f), fontSize = 15.sp) {
            UpdateManager.later()
        }
        UpdateDialogButton(tr("Skip This Version"), palette.buttonFill, palette.buttonInk, Modifier.weight(1f), fontSize = 15.sp) {
            UpdateManager.skipThisVersion()
        }
    }
}

@Composable
private fun DownloadingContent(current: UpdateDialogState.Downloading, palette: UpdateDialogPalette) {
    val percent = percentOf(current.downloaded, current.total)
    val fraction = if (current.total > 0L) {
        (current.downloaded.coerceAtLeast(0L).toDouble() / current.total.toDouble()).toFloat().coerceIn(0f, 1f)
    } else {
        0f
    }
    val shownFraction by animateFloatAsState(fraction, tween(150, easing = LinearEasing), label = "")
    Spacer(Modifier.height(4.dp))
    VersionPill(versionBadge(current.update.version), palette)
    Spacer(Modifier.height(10.dp))
    DialogTitle(tr("Downloading update"), palette)
    Spacer(Modifier.height(18.dp))
    Box(Modifier.size(108.dp), contentAlignment = Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            val stroke = 7.dp.toPx()
            val r = (size.minDimension - stroke) / 2f
            val topLeft = Offset(center.x - r, center.y - r)
            val arcSize = Size(r * 2f, r * 2f)
            drawArc(
                color = palette.track,
                startAngle = 0f,
                sweepAngle = 360f,
                useCenter = false,
                topLeft = topLeft,
                size = arcSize,
                style = Stroke(width = stroke, cap = StrokeCap.Round),
            )
            if (shownFraction > 0f) {
                drawArc(
                    color = palette.accent,
                    startAngle = -90f,
                    sweepAngle = 360f * shownFraction,
                    useCenter = false,
                    topLeft = topLeft,
                    size = arcSize,
                    style = Stroke(width = stroke, cap = StrokeCap.Round),
                )
            }
        }
        Text(
            tr("{0}%", percent),
            color = palette.titleInk,
            fontSize = 24.sp,
            fontWeight = FontWeight.Bold,
        )
    }
    Spacer(Modifier.height(14.dp))
    DialogBody(tr("{0} of {1}", formatBytes(current.downloaded), formatBytes(current.total)), palette)
    if (current.speedBytesPerSecond > 0L) {
        Spacer(Modifier.height(2.dp))
        Text(
            formatSpeed(current.speedBytesPerSecond),
            color = palette.dimInk,
            fontSize = 13.sp,
        )
    }
    Spacer(Modifier.height(18.dp))
    UpdateDialogButton(tr("Cancel"), palette.buttonFill, palette.buttonInk, Modifier.fillMaxWidth()) {
        UpdateManager.cancelDownload()
    }
}

@Composable
private fun VerifyingContent(current: UpdateDialogState.Verifying, palette: UpdateDialogPalette) {
    val check = remember { Animatable(0f) }
    val burst = remember { Animatable(0f) }
    LaunchedEffect(Unit) {
        check.animateTo(1f, tween(420, easing = Motion.EaseOut))
    }
    LaunchedEffect(Unit) {
        burst.animateTo(1f, tween(620, easing = Motion.EaseOut))
    }
    Spacer(Modifier.height(4.dp))
    CheckBurstBadge(palette, check = check.value, burst = burst.value, modifier = Modifier.size(96.dp))
    Spacer(Modifier.height(14.dp))
    DialogTitle(tr("Preparing installer…"), palette)
    Spacer(Modifier.height(8.dp))
    DialogBody(tr("ProCraft {0}", versionBadge(current.update.version)), palette)
}

@Composable
private fun PermissionContent(current: UpdateDialogState.PermissionNeeded, palette: UpdateDialogPalette) {
    Spacer(Modifier.height(4.dp))
    VersionPill(versionBadge(current.update.version), palette)
    Spacer(Modifier.height(12.dp))
    DialogTitle(tr("Allow installs from this source"), palette)
    Spacer(Modifier.height(10.dp))
    DialogBody(
        tr("Android needs your permission before ProCraft can open the installer. Tap Open Settings, turn on the setting for ProCraft, then come back here."),
        palette,
    )
    Spacer(Modifier.height(20.dp))
    UpdateDialogButton(tr("Open Settings"), palette.accent, palette.onAccent, Modifier.fillMaxWidth()) {
        UpdateManager.openInstallSettings()
    }
    Spacer(Modifier.height(10.dp))
    UpdateDialogButton(tr("Later"), palette.buttonFill, palette.buttonInk, Modifier.fillMaxWidth()) {
        UpdateManager.later()
    }
}

@Composable
private fun FailedContent(current: UpdateDialogState.Failed, palette: UpdateDialogPalette) {
    val title = when (current.stage) {
        UpdateStage.CHECK -> tr("Update check failed")
        UpdateStage.DOWNLOAD -> tr("Download failed")
        UpdateStage.VERIFY -> tr("Verification failed")
        UpdateStage.INSTALL -> tr("Install failed")
    }
    Spacer(Modifier.height(4.dp))
    current.update?.let { update ->
        VersionPill(versionBadge(update.version), palette)
        Spacer(Modifier.height(12.dp))
    }
    DialogTitle(title, palette)
    Spacer(Modifier.height(10.dp))
    DialogBody(failureMessage(current.failure), palette)
    Spacer(Modifier.height(20.dp))
    UpdateDialogButton(tr("Retry"), palette.accent, palette.onAccent, Modifier.fillMaxWidth()) {
        UpdateManager.retry()
    }
    Spacer(Modifier.height(10.dp))
    UpdateDialogButton(tr("Cancel"), palette.buttonFill, palette.buttonInk, Modifier.fillMaxWidth()) {
        if (current.update != null) UpdateManager.later() else UpdateManager.close()
    }
}

private fun failureMessage(failure: UpdateFailure): String = when (failure) {
    UpdateFailure.NETWORK -> tr("Couldn't reach the update server. Check your connection and try again.")
    UpdateFailure.RATE_LIMIT -> tr("The update server is busy right now. Try again in a few minutes.")
    UpdateFailure.NO_RELEASE -> tr("No published release is available for updates yet.")
    UpdateFailure.INVALID_RESPONSE -> tr("The update server sent an answer ProCraft couldn't read. Try again later.")
    UpdateFailure.NO_ASSET -> tr("The latest release has no update package for this device.")
    UpdateFailure.UNUSABLE -> tr("The latest release can't be installed as an update.")
    UpdateFailure.DOWNLOAD -> tr("The download didn't finish. Check your connection and try again.")
    UpdateFailure.VERIFY -> tr("The downloaded file didn't pass its integrity check. Try again.")
    UpdateFailure.INSTALL -> tr("Android couldn't open the installer. Try again.")
    UpdateFailure.UNKNOWN -> tr("Something went wrong while updating. Try again.")
}

@Composable
private fun DialogTitle(text: String, palette: UpdateDialogPalette, modifier: Modifier = Modifier) {
    Text(
        text,
        color = palette.titleInk,
        fontSize = 24.sp,
        lineHeight = 28.sp,
        fontWeight = FontWeight.Bold,
        textAlign = TextAlign.Center,
        modifier = modifier.fillMaxWidth(),
    )
}

@Composable
private fun DialogBody(text: String, palette: UpdateDialogPalette, modifier: Modifier = Modifier) {
    Text(
        text,
        color = palette.bodyInk,
        fontSize = 15.sp,
        lineHeight = 21.sp,
        textAlign = TextAlign.Center,
        modifier = modifier.fillMaxWidth(),
    )
}

@Composable
private fun UpdateDialogButton(
    label: String,
    fill: Color,
    ink: Color,
    modifier: Modifier,
    fontSize: TextUnit = 16.sp,
    onClick: () -> Unit,
) {
    Box(
        modifier
            .heightIn(min = 48.dp)
            .clip(CircleShape)
            .background(fill)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 5.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = ink,
            fontSize = fontSize,
            lineHeight = 18.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 2,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun VersionPill(text: String, palette: UpdateDialogPalette) {
    Box(
        Modifier
            .clip(CircleShape)
            .background(palette.accent)
            .padding(horizontal = 12.dp, vertical = 4.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            color = palette.onAccent,
            fontSize = 14.sp,
            fontWeight = FontWeight.Bold,
            maxLines = 1,
        )
    }
}

@Composable
private fun NotesSections(notes: ReleaseNotes, palette: UpdateDialogPalette) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (notes.newFeatures.isNotEmpty()) NotesSection(tr("New Features"), notes.newFeatures, palette)
        if (notes.fixes.isNotEmpty()) NotesSection(tr("Fixes"), notes.fixes, palette)
        if (notes.improvements.isNotEmpty()) NotesSection(tr("Improvements"), notes.improvements, palette)
        if (notes.other.isNotEmpty()) NotesSection(tr("Other Changes"), notes.other, palette)
    }
}

@Composable
private fun NotesSection(heading: String, items: List<String>, palette: UpdateDialogPalette) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            heading,
            color = palette.accent,
            fontSize = 14.sp,
            fontWeight = FontWeight.Bold,
            modifier = Modifier.fillMaxWidth(),
        )
        items.forEach { item ->
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
                Box(
                    Modifier
                        .padding(top = 7.dp)
                        .size(5.dp)
                        .clip(CircleShape)
                        .background(palette.bodyInk.copy(alpha = 0.7f)),
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    item,
                    color = palette.bodyInk,
                    fontSize = 14.sp,
                    lineHeight = 19.sp,
                    modifier = Modifier.weight(1f),
                )
            }
        }
    }
}

@Composable
private fun UpdateSpinner(palette: UpdateDialogPalette, modifier: Modifier = Modifier) {
    val transition = rememberInfiniteTransition(label = "")
    val angle by transition.animateFloat(
        initialValue = 0f,
        targetValue = 360f,
        animationSpec = infiniteRepeatable(tween(950, easing = LinearEasing)),
        label = "",
    )
    Canvas(modifier.graphicsLayer { rotationZ = angle }) {
        val stroke = 4.dp.toPx()
        val r = (size.minDimension - stroke) / 2f
        val topLeft = Offset(center.x - r, center.y - r)
        val arcSize = Size(r * 2f, r * 2f)
        drawArc(
            color = palette.track,
            startAngle = 0f,
            sweepAngle = 360f,
            useCenter = false,
            topLeft = topLeft,
            size = arcSize,
            style = Stroke(width = stroke, cap = StrokeCap.Round),
        )
        drawArc(
            color = palette.accent,
            startAngle = -90f,
            sweepAngle = 250f,
            useCenter = false,
            topLeft = topLeft,
            size = arcSize,
            style = Stroke(width = stroke, cap = StrokeCap.Round),
        )
    }
}

/** A filled accent disc with a white tick, drawing on with [check] and bursting rays with [burst]. */
@Composable
private fun CheckBurstBadge(palette: UpdateDialogPalette, check: Float, burst: Float, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        val radius = size.minDimension * 0.27f
        val appear = 0.86f + 0.14f * check.coerceIn(0f, 1f)
        drawCircle(palette.accent, radius = radius * appear)
        val b = burst.coerceIn(0f, 1f)
        if (b > 0f && b < 1f) {
            val alpha = (1f - b).coerceIn(0f, 1f)
            for (i in 0 until 8) {
                val angle = Math.toRadians((i * 45).toDouble())
                val dx = cos(angle).toFloat()
                val dy = sin(angle).toFloat()
                val inner = radius * (1.35f + 0.35f * b)
                val outer = inner + radius * 0.32f * (1f - b * 0.6f)
                drawLine(
                    color = palette.accent.copy(alpha = palette.accent.alpha * alpha),
                    start = Offset(center.x + dx * inner, center.y + dy * inner),
                    end = Offset(center.x + dx * outer, center.y + dy * outer),
                    strokeWidth = radius * 0.14f,
                    cap = StrokeCap.Round,
                )
            }
        }
        val c = check.coerceIn(0f, 1f)
        if (c > 0f) {
            val path = Path().apply {
                moveTo(center.x - radius * 0.42f, center.y + radius * 0.02f)
                lineTo(center.x - radius * 0.10f, center.y + radius * 0.34f)
                lineTo(center.x + radius * 0.44f, center.y - radius * 0.30f)
            }
            val measure = PathMeasure().apply { setPath(path, false) }
            val part = Path()
            if (measure.getSegment(0f, measure.length * c, part, true)) {
                drawPath(
                    part,
                    Color.White,
                    style = Stroke(
                        width = radius * 0.19f,
                        cap = StrokeCap.Round,
                        join = StrokeJoin.Round,
                    ),
                )
            }
        }
    }
}

@Composable
private fun rememberPublishedDate(update: UpdateInfo): String? {
    val locale = LocalConfiguration.current.locales[0] ?: Locale.getDefault()
    return remember(update.publishedAtMs, update.publishedAt, locale) {
        val ms = update.publishedAtMs ?: parsePublishedAt(update.publishedAt)
        if (ms == null) {
            null
        } else {
            runCatching {
                DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM)
                    .withLocale(locale)
                    .format(Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).toLocalDate())
            }.getOrNull()
        }
    }
}
