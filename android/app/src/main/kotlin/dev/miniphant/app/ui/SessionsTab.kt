package dev.miniphant.app.ui

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.kind
import dev.miniphant.app.offline
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

/** Every session on every paired machine, grouped by machine and workspace. */
@Composable
fun SessionsTab(
    machines: List<MachineState>,
    onOpen: (SessionKey) -> Unit,
    onPair: (replaces: String?) -> Unit,
    padding: PaddingValues,
) {
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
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

/** A session by its harness and terminal title. [overline] says where it is when the list does not. */
@Composable
fun SessionRow(
    session: Session,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    overline: String? = null,
) {
    val status = session.kind
    ListItem(
        onClick = onClick,
        modifier = modifier,
        leadingContent = { StatusDot(status) },
        trailingContent = { Text(stringResource(status.label)) },
        overlineContent = overline?.let { { Text(it) } },
        supportingContent = (session.title ?: session.cwd)?.let {
            { Text(it, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        },
    ) {
        Text(session.agent)
    }
}
