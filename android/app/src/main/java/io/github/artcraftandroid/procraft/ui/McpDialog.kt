package io.github.artcraftandroid.procraft.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.artcraftandroid.procraft.core.McpStatus
import io.github.artcraftandroid.procraft.mcp.McpController
import io.github.artcraftandroid.procraft.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private val McpText = Color.Unspecified
private val McpDim = Color(0xFF8A8A8A)
private val McpRow = Color(0xFF808080).copy(alpha = 0.22f)
private val McpAccent = Color(0xFF0076FD)

@Composable
private fun McpSwitch(checked: Boolean, enabled: Boolean) {
    val track = when {
        !enabled -> McpRow
        checked -> McpAccent
        else -> McpRow
    }
    Box(
        Modifier.width(52.dp).height(28.dp).clip(RoundedCornerShape(14.dp)).background(track).padding(3.dp),
        contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        Box(Modifier.size(22.dp).clip(CircleShape).background(Color.White))
    }
}

/** Actions › Prefs › MCP Server: opt-in toggle, status, port, LAN reach, token. */
@Composable
internal fun McpDialog(onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var status by remember { mutableStateOf(McpController.currentStatus(context)) }
    var enabled by remember { mutableStateOf(McpController.isEnabled(context)) }
    var portText by remember { mutableStateOf(status.port.toInt().toString()) }
    var allowLan by remember { mutableStateOf(status.allowLan) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    fun applyPort(restart: Boolean) {
        val port = portText.toIntOrNull()?.coerceIn(1024, 65535) ?: McpController.savedPort(context)
        portText = port.toString()
        if (!enabled) return
        if (restart) {
            busy = true
            error = null
            scope.launch {
                val result = withContext(Dispatchers.IO) { runCatching { McpController.start(context, port, allowLan, null) } }
                result.onSuccess { status = it }.onFailure { error = it.message ?: it.toString() }
                busy = false
            }
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(tr("MCP Server")) },
        text = {
            Column(Modifier.heightIn(max = 460.dp).verticalScroll(rememberScrollState())) {
                Row(
                    Modifier.fillMaxWidth().clickable(enabled = !busy) {
                        busy = true
                        error = null
                        scope.launch {
                            val result = withContext(Dispatchers.IO) {
                                runCatching {
                                    if (enabled) {
                                        McpController.stop(context)
                                    } else {
                                        val port = portText.toIntOrNull()?.coerceIn(1024, 65535) ?: McpController.DEFAULT_PORT
                                        portText = port.toString()
                                        McpController.start(context, port, allowLan, null)
                                    }
                                }
                            }
                            result.onSuccess {
                                status = it
                                enabled = it.running
                                portText = it.port.toInt().toString()
                                allowLan = it.allowLan
                            }.onFailure {
                                error = it.message ?: it.toString()
                                enabled = McpController.isEnabled(context)
                                status = McpController.currentStatus(context)
                            }
                            busy = false
                        }
                    },
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(tr("Enable MCP Server"), color = McpText, fontSize = 16.sp, fontWeight = FontWeight.Medium)
                        Text(
                            if (status.running) tr("Running on port {0}", status.port.toString()) else tr("Stopped"),
                            color = if (status.running) McpAccent else McpDim,
                            fontSize = 13.sp,
                        )
                    }
                    McpSwitch(checked = enabled, enabled = !busy)
                }

                if (status.running) {
                    Spacer(Modifier.height(10.dp))
                    Text(tr("Connect an MCP client to one of these URLs:"), color = McpDim, fontSize = 13.sp)
                    status.urls.forEach { url ->
                        Text(url, color = McpText, fontSize = 13.sp, fontFamily = FontFamily.Monospace, modifier = Modifier.padding(top = 3.dp))
                    }
                    Text(
                        tr("Send the token below as an Authorization: Bearer header."),
                        color = McpDim,
                        fontSize = 12.sp,
                        modifier = Modifier.padding(top = 6.dp),
                    )
                }

                Spacer(Modifier.height(14.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(tr("Port"), color = McpText, fontSize = 15.sp, modifier = Modifier.weight(1f))
                    BasicTextField(
                        value = portText,
                        onValueChange = { value -> portText = value.filter { it.isDigit() }.take(5) },
                        singleLine = true,
                        textStyle = TextStyle(color = McpText, fontSize = 15.sp),
                        cursorBrush = SolidColor(McpAccent),
                        modifier = Modifier.width(78.dp).background(McpRow, RoundedCornerShape(8.dp)).padding(horizontal = 10.dp, vertical = 7.dp),
                    )
                    Spacer(Modifier.width(8.dp))
                    TextButton(onClick = { applyPort(restart = true) }, enabled = !busy) { Text(tr("Apply")) }
                }

                Row(
                    Modifier.fillMaxWidth().clickable(enabled = !busy) {
                        allowLan = !allowLan
                        if (enabled && allowLan != status.allowLan) {
                            busy = true
                            error = null
                            val lan = allowLan
                            scope.launch {
                                val port = portText.toIntOrNull()?.coerceIn(1024, 65535) ?: McpController.savedPort(context)
                                val result = withContext(Dispatchers.IO) { runCatching { McpController.start(context, port, lan, null) } }
                                result.onSuccess {
                                    status = it
                                    enabled = it.running
                                    allowLan = it.allowLan
                                }.onFailure { error = it.message ?: it.toString() }
                                busy = false
                            }
                        }
                    },
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(tr("Allow LAN connections"), color = McpText, fontSize = 15.sp)
                        Text(tr("Reachable from other devices on this network; keep the token private."), color = McpDim, fontSize = 12.sp)
                    }
                    McpSwitch(checked = allowLan, enabled = !busy)
                }

                Spacer(Modifier.height(14.dp))
                Text(tr("Access token"), color = McpText, fontSize = 15.sp)
                Text(
                    status.token.ifEmpty { tr("Generated when the server is enabled") },
                    color = if (status.token.isEmpty()) McpDim else McpText,
                    fontSize = 13.sp,
                    fontFamily = FontFamily.Monospace,
                    modifier = Modifier.fillMaxWidth().padding(top = 4.dp).background(McpRow, RoundedCornerShape(8.dp)).padding(10.dp),
                )
                Row(horizontalArrangement = Arrangement.End, modifier = Modifier.fillMaxWidth().padding(top = 4.dp)) {
                    TextButton(
                        enabled = status.token.isNotEmpty(),
                        onClick = {
                            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                            clipboard?.setPrimaryClip(ClipData.newPlainText(tr("ProCraft MCP token"), status.token))
                        },
                    ) { Text(tr("Copy")) }
                    TextButton(
                        enabled = !busy,
                        onClick = {
                            busy = true
                            error = null
                            scope.launch {
                                val result = withContext(Dispatchers.IO) { runCatching { McpController.regenerateToken(context) } }
                                result.onSuccess {
                                    status = it
                                    enabled = McpController.isEnabled(context)
                                }.onFailure { error = it.message ?: it.toString() }
                                busy = false
                            }
                        },
                    ) { Text(tr("Regenerate token")) }
                }

                error?.let { message ->
                    Text(message, color = McpAccent, fontSize = 12.sp, modifier = Modifier.padding(top = 8.dp))
                }
                if (!enabled) {
                    Text(
                        tr("The server is off by default and listens only on this device unless LAN access is on."),
                        color = McpDim,
                        fontSize = 12.sp,
                        modifier = Modifier.padding(top = 10.dp),
                    )
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(tr("Done")) } },
    )
}
