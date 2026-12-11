package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.SessionStatus
import dev.miniphant.app.kind
import dev.miniphant.app.name
import dev.miniphant.app.offline
import dev.miniphant.app.place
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
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        for (machine in machines) {
            item(key = machine.id) {
                MachineHeader(machine, named, herdr = true, onPairAgain = { onPair(machine.id) })
            }
            usage[machine.id]?.let { engines ->
                if (engines.isNotEmpty()) item(key = "${machine.id}/usage") { UsageLines(engines) }
            }
            // While the machine cannot be asked the rows show what was last known.
            val stale = machine.status !is Status.Connected || machine.offline
            items(machine.sessions, key = { "${machine.id}/${it.id}" }) { session ->
                ListRow(
                    title = session.name,
                    second = session.place,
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
    Column(
        Modifier
            .fillMaxWidth()
            .semantics(mergeDescendants = true) {}
            .padding(horizontal = Theme.space.x20, vertical = Theme.space.x6),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x2),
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
