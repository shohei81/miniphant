package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import uniffi.mphant_ffi.Bot
import uniffi.mphant_ffi.Status

/** The bots of every paired machine: talk to one, change one, remove one, or define a new one. */
@Composable
fun BotsTab(
    hubs: HubRepository,
    machines: List<MachineState>,
    commands: Commands,
    onOpen: (BotKey) -> Unit,
    onNew: (machineId: String) -> Unit,
    onEdit: (BotKey) -> Unit,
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
                val key = BotKey(machine.id, bot.name)
                BotRow(
                    bot,
                    editable = machine.controllable,
                    onOpen = { onOpen(key) },
                    onEdit = { onEdit(key) },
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
                commands.send { hubs.removeBot(BotKey(machineId, name)) }
                removing = null
            },
            onDismiss = { removing = null },
        )
    }
}

@Composable
private fun BotRow(
    bot: Bot,
    editable: Boolean,
    onOpen: () -> Unit,
    onEdit: () -> Unit,
    onRemove: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var menuOpen by remember { mutableStateOf(false) }
    val routines = pluralStringResource(R.plurals.routines, bot.routines.size, bot.routines.size)
    ListItem(
        onClick = onOpen,
        modifier = modifier,
        // The space is kept while the bot rests, so titles stay aligned.
        leadingContent = {
            Box(Modifier.size(20.dp)) {
                if (bot.busy) {
                    val working = stringResource(R.string.bot_working)
                    CircularProgressIndicator(Modifier.semantics { contentDescription = working }, strokeWidth = 2.dp)
                }
            }
        },
        supportingContent = { Text(listOfNotNull(bot.engine, bot.model, routines).joinToString(" · ")) },
        trailingContent = {
            Box {
                IconButton(onClick = { menuOpen = true }) {
                    Icon(painterResource(R.drawable.ic_more_vert), stringResource(R.string.actions_for, bot.title))
                }
                DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.edit)) },
                        onClick = {
                            menuOpen = false
                            onEdit()
                        },
                        enabled = editable,
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.remove)) },
                        onClick = {
                            menuOpen = false
                            onRemove()
                        },
                        enabled = editable,
                    )
                }
            }
        },
    ) {
        Text(bot.title)
    }
}
