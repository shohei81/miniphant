package dev.miniphant.app.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import uniffi.mphant_ffi.Bot
import uniffi.mphant_ffi.Routine
import uniffi.mphant_ffi.Status

private enum class BotTab(@param:StringRes val label: Int) {
    Chat(R.string.bot_chat),
    Routines(R.string.bot_routines),
}

/** One bot: the conversation with it, and the routines it starts by itself. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BotScreen(
    hubs: HubRepository,
    machine: MachineState?,
    name: String,
    onAddRoutine: () -> Unit,
    onEdit: () -> Unit,
    onCall: () -> Unit,
    onVoice: () -> Unit,
    onBack: () -> Unit,
) {
    val bot = machine?.bots?.find { it.name == name }
    if (machine == null || (bot == null && machine.bots != null)) {
        // Removed, here or from another device.
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    val key = BotKey(machine.id, name)
    var tab by rememberSaveable { mutableStateOf(BotTab.Chat) }
    var menuOpen by remember { mutableStateOf(false) }
    var startingOver by rememberSaveable { mutableStateOf(false) }

    Scaffold(
        // As on the session screen: keeps the snackbar above the keyboard.
        modifier = Modifier.imePadding(),
        topBar = {
            Column {
                TopAppBar(
                    title = {
                        Column {
                            Text(bot?.title ?: name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(
                                listOfNotNull(bot?.engine, bot?.model, machine.name).joinToString(" · "),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    },
                    navigationIcon = { BackButton(onBack) },
                    actions = {
                        CallButton(
                            machine,
                            commands,
                            onCall = {
                                // A call needs a voice model on the machine; without one, this is where to choose it.
                                commands.send { if (hubs.voice(machine.id) == null) onVoice() else onCall() }
                            },
                        )
                        IconButton(onClick = { menuOpen = true }) {
                            Icon(
                                painterResource(R.drawable.ic_more_vert),
                                stringResource(R.string.actions_for, bot?.title ?: name),
                            )
                        }
                        DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                            DropdownMenuItem(
                                text = { Text(stringResource(R.string.new_conversation)) },
                                onClick = {
                                    menuOpen = false
                                    startingOver = true
                                },
                                enabled = machine.controllable,
                            )
                            DropdownMenuItem(
                                text = { Text(stringResource(R.string.edit)) },
                                onClick = {
                                    menuOpen = false
                                    onEdit()
                                },
                                enabled = machine.controllable,
                            )
                        }
                    },
                )
                SecondaryTabRow(selectedTabIndex = tab.ordinal) {
                    for (entry in BotTab.entries) {
                        Tab(
                            selected = entry == tab,
                            onClick = { tab = entry },
                            text = { Text(stringResource(entry.label)) },
                        )
                    }
                }
            }
        },
        snackbarHost = { SnackbarHost(commands.refusals) },
    ) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        when {
            // The hub has not listed its bots yet, e.g. right after the app was restored.
            bot == null -> Column(modifier) { MachineHeader(machine) }
            tab == BotTab.Routines -> Routines(hubs, machine, bot, commands, onAddRoutine, modifier)
            else -> ChatPane(hubs, machine, bot, commands, modifier)
        }
    }

    if (startingOver) {
        ConfirmDialog(
            title = stringResource(R.string.new_conversation),
            text = stringResource(R.string.new_conversation_body, bot?.title ?: name),
            confirm = stringResource(R.string.start_over),
            onConfirm = {
                commands.send { hubs.newChat(key) }
                startingOver = false
            },
            onDismiss = { startingOver = false },
        )
    }
}

@Composable
private fun Routines(
    hubs: HubRepository,
    machine: MachineState,
    bot: Bot,
    commands: Commands,
    onAdd: () -> Unit,
    modifier: Modifier = Modifier,
) {
    // By name, so the dialog closes by itself if the routine goes away.
    var removing by rememberSaveable { mutableStateOf<String?>(null) }

    LazyColumn(modifier) {
        if (machine.readOnly) {
            item(key = "read-only") { ReadOnlyLine() }
        }
        if (bot.routines.isEmpty()) {
            item(key = "none") {
                Text(
                    stringResource(R.string.no_routines),
                    Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        items(bot.routines, key = { "routine/${it.name}" }) { routine ->
            RoutineRow(routine, removable = machine.controllable, onRemove = { removing = routine.name })
        }
        item(key = "add") {
            FilledTonalButton(
                onClick = onAdd,
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                enabled = machine.controllable,
            ) {
                Text(stringResource(R.string.add_routine))
            }
        }
    }

    bot.routines.find { it.name == removing }?.let { routine ->
        ConfirmDialog(
            title = stringResource(R.string.remove_title, routine.name),
            text = stringResource(R.string.remove_routine_body, bot.title),
            confirm = stringResource(R.string.remove),
            onConfirm = {
                commands.send { hubs.removeRoutine(BotKey(machine.id, bot.name), routine.name) }
                removing = null
            },
            onDismiss = { removing = null },
        )
    }
}

@Composable
private fun RoutineRow(routine: Routine, removable: Boolean, onRemove: () -> Unit) {
    val until = routine.until
    val schedule =
        if (until != null) stringResource(R.string.routine_until, routine.schedule, until) else routine.schedule
    ListItem(
        overlineContent = { Text(schedule) },
        supportingContent = { Text(routine.what) },
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(if (routine.report) R.string.routine_reports else R.string.routine_acts))
                IconButton(onClick = onRemove, enabled = removable) {
                    Icon(
                        painterResource(R.drawable.ic_delete),
                        stringResource(R.string.remove_named, routine.name),
                    )
                }
            }
        },
    ) {
        Text(routine.name)
    }
}

/**
 * Starts a call. A read-only phone may not place one; there the button
 * looks switched off and says why when tapped, which a disabled button
 * could not.
 */
@Composable
private fun CallButton(machine: MachineState, commands: Commands, onCall: () -> Unit) {
    val reason = stringResource(R.string.read_only)
    val colors =
        if (machine.readOnly) {
            IconButtonDefaults.iconButtonColors(
                contentColor = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f),
            )
        } else {
            IconButtonDefaults.iconButtonColors()
        }
    IconButton(
        onClick = { if (machine.readOnly) commands.report(reason) else onCall() },
        enabled = machine.status is Status.Connected && !commands.busy,
        colors = colors,
    ) {
        Icon(painterResource(R.drawable.ic_call), stringResource(R.string.call))
    }
}
