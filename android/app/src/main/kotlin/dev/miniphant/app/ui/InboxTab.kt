package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.blocked
import dev.miniphant.app.waiting

/**
 * What waits for the user on any machine: things a bot may only do once they
 * allow it, and coding agents that stopped at a question.
 */
@Composable
fun InboxTab(
    hubs: HubRepository,
    machines: List<MachineState>,
    commands: Commands,
    onOpenSession: (SessionKey) -> Unit,
    padding: PaddingValues,
) {
    if (machines.waiting == 0) {
        Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.Center) {
            Text(
                stringResource(R.string.inbox_empty),
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        return
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        for (machine in machines) {
            for (approval in machine.approvals) {
                item(key = "approval/${machine.id}/${approval.id}") {
                    val spacing = Modifier.padding(horizontal = 12.dp, vertical = 6.dp)
                    ApprovalCard(hubs, machine, approval, commands, spacing)
                }
            }
        }
        for (machine in machines) {
            for (session in machine.blocked) {
                item(key = "session/${machine.id}/${session.id}") {
                    SessionRow(
                        session,
                        onClick = { onOpenSession(SessionKey(machine.id, session.id)) },
                        overline = "${machine.name} · ${session.workspace}",
                    )
                }
            }
        }
    }
}
