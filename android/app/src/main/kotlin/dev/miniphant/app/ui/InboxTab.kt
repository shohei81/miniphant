package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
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

/**
 * What waits for the user on any machine: things a bot may only do once they
 * allow it, and coding agents that stopped at a question. Each can be
 * answered where it stands; its title leads to where it came from.
 */
@Composable
fun InboxTab(
    hubs: HubRepository,
    machines: List<MachineState>,
    onOpenSession: (SessionKey) -> Unit,
    onOpenPane: (SessionKey, diff: Boolean) -> Unit,
    onOpenBot: (BotKey) -> Unit,
    onOpenBrowser: (BotKey) -> Unit,
    onBack: () -> Unit,
) {
    val commands = rememberCommands()
    Page(
        top = { DetailBar(stringResource(R.string.notifications), onBack) },
        commands = commands,
    ) { padding ->
        if (machines.waiting == 0) {
            EmptyState(stringResource(R.string.inbox_empty), Modifier.padding(padding))
        } else {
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
                            SessionCard(
                                hubs,
                                machine,
                                session,
                                key,
                                commands,
                                onOpen = { onOpenSession(key) },
                                onPane = { diff -> onOpenPane(key, diff) },
                            )
                        }
                    }
                }
            }
        }
    }
}

/**
 * A session whose agent waits: on which machine, what it asks and the
 * answers its screen offers, read again on the hub before a key is pressed,
 * and the way to its changes or its terminal.
 */
@Composable
private fun SessionCard(
    hubs: HubRepository,
    machine: MachineState,
    session: Session,
    key: SessionKey,
    commands: Commands,
    onOpen: () -> Unit,
    onPane: (diff: Boolean) -> Unit,
) {
    // The diff where the session works in a repository, else its terminal.
    val diff = session.repo != null && machine.showsFiles
    InteractiveQuestionCard(
        hubs = hubs,
        key = key,
        commands = commands,
        enabled = machine.controllable,
        header = {
            CardHeader(session.name, stringResource(R.string.session_waits, session.agent, machine.name), onOpen)
        },
        footer = {
            Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                PillButton(
                    stringResource(if (diff) R.string.open_diff else R.string.open_terminal),
                    onClick = { onPane(diff) },
                    kind = ButtonKind.Plain,
                    small = true,
                )
                if (machine.readOnly) {
                    Text(stringResource(R.string.read_only), style = Theme.type.label, color = Theme.colors.secondary)
                }
            }
        },
    )
}
