package dev.miniphant.app.ui

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.stringResource
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.SessionStatus
import dev.miniphant.app.kind
import dev.miniphant.app.name
import dev.miniphant.app.offline
import dev.miniphant.app.place
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.Status

/** Every session on every paired machine. */
@Composable
fun SessionsTab(
    machines: List<MachineState>,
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

/** Working shows as motion, waiting in the attention colour, finished as a dot; everything else is not drawn. */
private val Session.mark: Mark
    get() = when (kind) {
        SessionStatus.Working -> Mark.Working
        SessionStatus.Blocked -> Mark.Waiting
        SessionStatus.Done -> Mark.Finished
        SessionStatus.Idle, SessionStatus.Unknown -> Mark.None
    }
