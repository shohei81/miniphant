package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.blocked
import dev.miniphant.app.name
import dev.miniphant.app.waiting
import uniffi.mphant_ffi.Session

/** How much of a waiting session's terminal its card reads, and how much of that it shows. */
private const val EXCERPT_READ = 40u
private const val EXCERPT_LINES = 8

/**
 * What waits for the user on any machine: things a bot may only do once they
 * allow it, and coding agents that stopped at a question. Each can be
 * answered where it stands; its title leads to where it came from.
 */
@Composable
fun InboxTab(
    hubs: HubRepository,
    machines: List<MachineState>,
    commands: Commands,
    onOpenSession: (SessionKey) -> Unit,
    onOpenBot: (BotKey) -> Unit,
    onOpenBrowser: (BotKey) -> Unit,
    padding: PaddingValues,
) {
    if (machines.waiting == 0) {
        EmptyState(stringResource(R.string.inbox_empty), Modifier.padding(padding))
        return
    }
    LazyColumn(
        Modifier.fillMaxSize().padding(padding),
        contentPadding = PaddingValues(
            start = Theme.space.x16,
            end = Theme.space.x16,
            top = Theme.space.x4,
            bottom = Theme.space.x16,
        ),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
    ) {
        for (machine in machines) {
            for (approval in machine.approvals) {
                item(key = "approval/${machine.id}/${approval.id}") {
                    val bot = approval.bot?.takeIf { name -> machine.bots?.any { it.name == name } == true }
                    ApprovalCard(
                        hubs,
                        machine,
                        approval,
                        commands,
                        onOpen = bot?.let { { onOpenBot(BotKey(machine.id, it)) } },
                        onBrowser = bot?.let { { onOpenBrowser(BotKey(machine.id, it)) } },
                    )
                }
            }
        }
        for (machine in machines) {
            for (session in machine.blocked) {
                item(key = "session/${machine.id}/${session.id}") {
                    val key = SessionKey(machine.id, session.id)
                    SessionCard(hubs, machine, session, key, commands, onOpen = { onOpenSession(key) })
                }
            }
        }
    }
}

/** A session whose agent waits: the end of its terminal, and the keys that answer it. */
@Composable
private fun SessionCard(
    hubs: HubRepository,
    machine: MachineState,
    session: Session,
    key: SessionKey,
    commands: Commands,
    onOpen: () -> Unit,
) {
    val terminal = rememberTerminal(hubs, key, live = true, EXCERPT_READ)
    val excerpt = terminal.text.lines().takeLast(EXCERPT_LINES).dropWhile { it.isBlank() }.joinToString("\n")
    Card {
        CardHeader(session.name, stringResource(R.string.session_waits, session.agent, machine.name), onOpen)
        if (excerpt.isNotEmpty()) Well(excerpt)
        if (machine.readOnly) {
            Text(stringResource(R.string.read_only), style = Theme.type.label, color = Theme.colors.secondary)
        } else {
            AnswerKeys(hubs, key, commands, enabled = machine.controllable && !commands.busy)
        }
    }
}
