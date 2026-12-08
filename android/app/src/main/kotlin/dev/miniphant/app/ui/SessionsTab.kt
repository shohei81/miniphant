package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Badge
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemColors
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.SessionStatus
import dev.miniphant.app.kind
import dev.miniphant.app.offline
import dev.miniphant.app.owner
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

/** Every session on every paired machine, with the ones waiting for the user on top. */
@Composable
fun SessionsTab(
    machines: List<MachineState>,
    onOpen: (SessionKey) -> Unit,
    onPair: (replaces: String?) -> Unit,
    padding: PaddingValues,
) {
    val waiting = remember(machines) {
        machines.flatMap { machine ->
            machine.sessions.filter { it.kind == SessionStatus.Blocked }.map { machine to it }
        }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        if (waiting.isNotEmpty()) {
            item(key = "inbox") { Inbox(waiting, onOpen) }
        }
        for (machine in machines) {
            item(key = machine.id) {
                MachineHeader(machine) {
                    // Only where pairing again is the cure. A certificate
                    // that changed needs a look at the machine first.
                    if (machine.status is Status.Rejected) {
                        TextButton(onClick = { onPair(machine.id) }) { Text(stringResource(R.string.pair_again)) }
                    }
                }
            }
            // While the connection is down the rows show what was last known.
            val stale = machine.status !is Status.Connected
            for ((workspace, sessions) in machine.sessions.groupBy { it.workspace }) {
                item(key = "${machine.id}/$workspace") {
                    Text(
                        workspace,
                        Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                items(sessions, key = { "${machine.id}/${it.id}" }) { session ->
                    SessionRow(
                        machine,
                        session,
                        onClick = { onOpen(SessionKey(machine.id, session.id)) },
                        Modifier.alpha(if (stale) 0.5f else 1f),
                    )
                }
            }
            if (machine.status is Status.Connected && !machine.offline && machine.sessions.isEmpty()) {
                item(key = "${machine.id}/empty") {
                    Text(
                        stringResource(R.string.no_sessions),
                        Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
private fun Inbox(waiting: List<Pair<MachineState, Session>>, onOpen: (SessionKey) -> Unit) {
    Card(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.tertiaryContainer),
    ) {
        Row(
            Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(stringResource(R.string.inbox), style = MaterialTheme.typography.titleMedium)
            Badge { Text(waiting.size.toString()) }
        }
        // The rows sit on the card, so they take its colors instead of the list's.
        val content = LocalContentColor.current
        val colors = ListItemDefaults.colors(
            containerColor = Color.Transparent,
            contentColor = content,
            trailingContentColor = content,
            overlineContentColor = content,
            supportingContentColor = content,
        )
        for ((machine, session) in waiting) {
            SessionRow(
                machine,
                session,
                onClick = { onOpen(SessionKey(machine.id, session.id)) },
                overline = "${machine.name} · ${session.workspace}",
                colors = colors,
            )
        }
    }
}

/** A session is known by its bot's title when a bot runs it, and by its harness otherwise. */
@Composable
private fun SessionRow(
    machine: MachineState,
    session: Session,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    overline: String? = null,
    colors: ListItemColors = ListItemDefaults.colors(),
) {
    val status = session.kind
    val bot = machine.owner(session)
    val details = listOfNotNull(session.agent.takeIf { bot != null }, session.title ?: session.cwd)
    ListItem(
        onClick = onClick,
        modifier = modifier,
        leadingContent = { StatusDot(status) },
        trailingContent = { Text(stringResource(status.label)) },
        overlineContent = overline?.let { { Text(it) } },
        supportingContent = if (details.isNotEmpty()) {
            { Text(details.joinToString(" · "), maxLines = 1, overflow = TextOverflow.Ellipsis) }
        } else {
            null
        },
        colors = colors,
    ) {
        Text(bot?.title ?: session.agent)
    }
}
