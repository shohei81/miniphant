package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.SessionStatus
import dev.miniphant.app.kind
import uniffi.mphant_ffi.Bot
import uniffi.mphant_ffi.Status

/** The bots of every paired machine: start one, remove one, or define a new one. */
@Composable
fun BotsTab(
    hubs: HubRepository,
    machines: List<MachineState>,
    commands: Commands,
    onOpen: (machineId: String, bot: String) -> Unit,
    onNew: (machineId: String) -> Unit,
    padding: PaddingValues,
) {
    // Machine id and bot name, so the dialog survives a rotation and closes
    // by itself if the bot goes away.
    var removing by rememberSaveable { mutableStateOf<Pair<String, String>?>(null) }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        for (machine in machines) {
            item(key = machine.id) {
                MachineHeader(machine) {
                    TextButton(onClick = { onNew(machine.id) }, enabled = machine.controllable) {
                        Text(stringResource(R.string.new_bot))
                    }
                }
            }
            if (machine.readOnly) {
                item(key = "${machine.id}/read-only") { ReadOnlyLine() }
            }
            items(machine.bots.orEmpty(), key = { "${machine.id}/${it.name}" }) { bot ->
                BotRow(
                    machine,
                    bot,
                    onOpen = { onOpen(machine.id, bot.name) },
                    onStart = { commands.send { hubs.startBot(machine.id, bot.name) } },
                    onRemove = { removing = machine.id to bot.name },
                    // While the connection is down the rows show what was last known.
                    Modifier.alpha(if (machine.status is Status.Connected) 1f else 0.5f),
                )
            }
            if (machine.status is Status.Connected && machine.bots?.isEmpty() == true) {
                item(key = "${machine.id}/empty") {
                    Text(
                        stringResource(R.string.no_bots),
                        Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }

    removing?.let { (machineId, name) ->
        val bot = machines.find { it.id == machineId }?.bots?.find { it.name == name } ?: return@let
        ConfirmDialog(
            title = stringResource(R.string.remove_title, bot.title),
            text = stringResource(R.string.remove_bot_body),
            confirm = stringResource(R.string.remove),
            onConfirm = {
                commands.send { hubs.removeBot(machineId, name) }
                removing = null
            },
            onDismiss = { removing = null },
        )
    }
}

@Composable
private fun BotRow(
    machine: MachineState,
    bot: Bot,
    onOpen: () -> Unit,
    onStart: () -> Unit,
    onRemove: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var menuOpen by remember { mutableStateOf(false) }
    val session = machine.sessions.find { it.id == bot.session }
    val routines = bot.routines.size
    ListItem(
        onClick = onOpen,
        modifier = modifier,
        // A stopped bot gets the hollow dot of a session in no known state.
        leadingContent = { StatusDot(session?.kind ?: SessionStatus.Unknown) },
        supportingContent = {
            Text("${bot.harness} · ${pluralStringResource(R.plurals.routines, routines, routines)}")
        },
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(if (bot.session != null) R.string.bot_running else R.string.bot_stopped))
                Box {
                    IconButton(onClick = { menuOpen = true }) {
                        Icon(
                            painterResource(R.drawable.ic_more_vert),
                            stringResource(R.string.actions_for, bot.title),
                        )
                    }
                    DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.start)) },
                            onClick = {
                                menuOpen = false
                                onStart()
                            },
                            enabled = machine.controllable && bot.session == null,
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.remove)) },
                            onClick = {
                                menuOpen = false
                                onRemove()
                            },
                            enabled = machine.controllable,
                        )
                    }
                }
            }
        },
    ) {
        Text(bot.title)
    }
}
