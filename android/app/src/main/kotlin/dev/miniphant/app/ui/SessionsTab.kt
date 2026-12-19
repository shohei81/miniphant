package dev.miniphant.app.ui

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.lifecycle.compose.LifecycleResumeEffect
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.SessionStatus
import dev.miniphant.app.hasLocalNetworkAccess
import dev.miniphant.app.kind
import dev.miniphant.app.localNetworkRefused
import dev.miniphant.app.name
import dev.miniphant.app.offline
import dev.miniphant.app.usageEngineName
import dev.miniphant.app.usageLine
import java.text.DateFormat
import java.util.Date
import uniffi.mphant_ffi.EngineUsage
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

/** Every session on every paired machine. */
@Composable
fun SessionsTab(
    machines: List<MachineState>,
    usage: Map<String, List<EngineUsage>>,
    named: Boolean,
    onOpen: (SessionKey) -> Unit,
    onPair: (replaces: String?) -> Unit,
    padding: PaddingValues,
) {
    val context = LocalContext.current
    // The permission is switched in the system settings: read again on every return.
    var localNetwork by remember { mutableStateOf(true) }
    LifecycleResumeEffect(Unit) {
        localNetwork = context.hasLocalNetworkAccess()
        onPauseOrDispose {}
    }
    val openSettings = {
        context.startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)),
        )
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        for (machine in machines) {
            item(key = machine.id) {
                MachineHeader(
                    machine,
                    named,
                    herdr = true,
                    onPairAgain = { onPair(machine.id) },
                    onLocalNetworkSettings = openSettings.takeIf {
                        localNetworkRefused(machine.status is Status.Retrying, localNetwork, machine.address)
                    },
                )
            }
            usage[machine.id]?.let { engines ->
                if (engines.isNotEmpty()) item(key = "${machine.id}/usage") { UsageLines(engines) }
            }
            // While the machine cannot be asked the rows show what was last known.
            val stale = machine.status !is Status.Connected || machine.offline
            items(machine.sessions, key = { "${machine.id}/${it.id}" }) { session ->
                ItemRow(
                    title = session.name,
                    activeAt = session.activeAt,
                    onClick = { onOpen(SessionKey(machine.id, session.id)) },
                    modifier = Modifier.alpha(if (stale) Theme.DIMMED else 1f),
                    mark = session.mark,
                )
            }
            if (!stale && machine.sessions.isEmpty()) {
                item(key = "${machine.id}/empty") { Note(stringResource(R.string.no_sessions)) }
            }
        }
    }
}

/** What is left of each engine's usage windows, a line per engine, above the machine's sessions. */
@Composable
private fun UsageLines(engines: List<EngineUsage>) {
    val format = remember { DateFormat.getTimeInstance(DateFormat.SHORT) }
    val shape = RoundedCornerShape(Theme.radius.control)
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = Theme.space.x16, vertical = Theme.space.x4)
            .clip(shape)
            .background(Theme.colors.cardFill)
            .border(Theme.size.line, Theme.colors.line, shape)
            .semantics(mergeDescendants = true) {}
            .padding(horizontal = Theme.space.x12, vertical = Theme.space.x8),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x4),
    ) {
        for (engine in engines) {
            Text(
                buildAnnotatedString {
                    withStyle(SpanStyle(fontWeight = FontWeight.SemiBold, color = Theme.colors.ink)) {
                        append(usageEngineName(engine.engine))
                    }
                    append("  ")
                    append(usageLine(engine.windows) { format.format(Date(it * 1000)) })
                },
                style = Theme.type.label,
                color = Theme.colors.secondary,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** Working shows as motion, waiting in the attention colour, finished as a dot; everything else is not drawn. */
private val Session.mark: Mark
    get() = when (kind) {
        SessionStatus.Working -> Mark.Working
        SessionStatus.Blocked -> Mark.Waiting
        SessionStatus.Done -> Mark.Finished
        SessionStatus.Idle, SessionStatus.Unknown -> Mark.None
    }
