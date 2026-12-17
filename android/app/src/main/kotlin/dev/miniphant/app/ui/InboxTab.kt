package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.answerKeys
import dev.miniphant.app.blocked
import dev.miniphant.app.name
import dev.miniphant.app.shown
import dev.miniphant.app.waiting
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.Answered
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.Session

/** How often a waiting session's card reads what it asks. */
private const val QUESTION_MILLIS = 2_000L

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
    onOpenPane: (SessionKey, diff: Boolean) -> Unit,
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
    var question by remember(key) { mutableStateOf<Question?>(null) }
    // Why the last answer was not pressed; it goes when the question changes.
    var note by remember(key) { mutableStateOf<Int?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                try {
                    val now = hubs.question(key)
                    if (now != question) {
                        question = now
                        note = null
                    }
                } catch (_: HubException) {
                    // Read again shortly; an answer is checked on the hub anyway.
                }
                delay(QUESTION_MILLIS)
            }
        }
    }
    // The diff where the session works in a repository, else its terminal.
    val diff = session.repo != null && machine.showsFiles
    Card {
        CardHeader(session.name, stringResource(R.string.session_waits, session.agent, machine.name), onOpen)
        question?.let { Well(it.shown, maxHeight = Theme.size.wellMax) }
        PillButton(
            stringResource(if (diff) R.string.open_diff else R.string.open_terminal),
            onClick = { onPane(diff) },
            kind = ButtonKind.Plain,
            small = true,
        )
        val asked = question
        if (machine.readOnly) {
            Text(stringResource(R.string.read_only), style = Theme.type.label, color = Theme.colors.secondary)
        } else {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                for (answer in asked?.answerKeys ?: listOf("esc")) {
                    PillButton(
                        when (answer) {
                            "esc" -> "Esc"
                            "enter" -> "Enter"
                            else -> answer
                        },
                        onClick = {
                            if (asked != null) {
                                commands.send {
                                    when (val answered = hubs.answer(key, asked.seen, listOf(answer))) {
                                        is Answered.Pressed -> note = null
                                        is Answered.Changed -> {
                                            question = answered.question
                                            note = if (answered.question == null) {
                                                R.string.question_gone
                                            } else {
                                                R.string.question_changed
                                            }
                                        }
                                    }
                                }
                            }
                        },
                        Modifier.weight(1f),
                        // Keys go only to a question read on the hub.
                        enabled = asked != null && machine.controllable && !commands.busy,
                        spoken = asked?.choices?.find { it.key == answer }?.label,
                    )
                }
            }
        }
        note?.let { Text(stringResource(it), style = Theme.type.label, color = Theme.colors.secondary) }
    }
}
