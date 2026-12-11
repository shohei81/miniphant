package dev.miniphant.app.ui

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.BotKey
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.call.Calls
import dev.miniphant.app.call.isWith
import uniffi.mphant_ffi.Bot
import uniffi.mphant_ffi.Status

/** The bots of every paired machine. */
@Composable
fun BotsTab(
    calls: Calls,
    machines: List<MachineState>,
    named: Boolean,
    onOpen: (BotKey) -> Unit,
    onPair: (replaces: String?) -> Unit,
    onNewBot: (machineId: String) -> Unit,
    padding: PaddingValues,
) {
    val call by calls.current.collectAsStateWithLifecycle()
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        for (machine in machines) {
            item(key = machine.id) { MachineHeader(machine, named, onPairAgain = { onPair(machine.id) }) }
            if (machine.readOnly) {
                item(key = "${machine.id}/read-only") { ReadOnlyLine() }
            }
            items(machine.bots.orEmpty(), key = { "${machine.id}/${it.name}" }) { bot ->
                val key = BotKey(machine.id, bot.name)
                ListRow(
                    title = bot.title,
                    second = if (call.isWith(key)) stringResource(R.string.bot_on_call) else bot.summary(),
                    onClick = { onOpen(key) },
                    // While the connection is down the rows show what was last known.
                    modifier = Modifier.alpha(if (machine.status is Status.Connected) 1f else Theme.DIMMED),
                    mark = when {
                        machine.approvals.any { it.bot == bot.name } -> Mark.Waiting
                        bot.busy -> Mark.Working
                        else -> Mark.None
                    },
                )
            }
            if (machine.status is Status.Connected && machine.bots?.isEmpty() == true) {
                item(key = "${machine.id}/empty") {
                    Note(stringResource(R.string.no_bots))
                    if (machine.controllable) {
                        PillButton(
                            stringResource(R.string.new_bot),
                            onClick = { onNewBot(machine.id) },
                            Modifier.padding(horizontal = Theme.space.x20, vertical = Theme.space.x4),
                            small = true,
                        )
                    }
                }
            }
        }
    }
}

/** What the bot does by itself, when: its first routine's schedule, or nothing. Never what answers for it. */
@Composable
fun Bot.summary(): String = routines.firstOrNull()?.readableSchedule().orEmpty()
