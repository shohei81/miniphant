package dev.miniphant.app.ui

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.stringResource
import dev.miniphant.app.BotKey
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import uniffi.mphant_ffi.Status

/** The bots of every paired machine. */
@Composable
fun BotsTab(
    machines: List<MachineState>,
    named: Boolean,
    onOpen: (BotKey) -> Unit,
    onPair: (replaces: String?) -> Unit,
    onNewBot: (machineId: String) -> Unit,
    padding: PaddingValues,
) {
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        for (machine in machines) {
            item(key = machine.id) { MachineHeader(machine, named, onPairAgain = { onPair(machine.id) }) }
            if (machine.readOnly) {
                item(key = "${machine.id}/read-only") { ReadOnlyLine() }
            }
            items(machine.bots.orEmpty(), key = { "${machine.id}/${it.name}" }) { bot ->
                val key = BotKey(machine.id, bot.name)
                ItemRow(
                    title = bot.title,
                    activeAt = bot.activeAt,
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
                            stringResource(R.string.import_bot_action),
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
