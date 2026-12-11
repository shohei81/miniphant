package dev.miniphant.app.ui

import androidx.annotation.StringRes
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.BotKey
import dev.miniphant.app.CHAT_LIMIT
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
@Composable
fun BotScreen(
    hubs: HubRepository,
    machine: MachineState?,
    name: String,
    onAddRoutine: () -> Unit,
    onEdit: () -> Unit,
    onCall: () -> Unit,
    onVoice: () -> Unit,
    onMemory: () -> Unit,
    onExport: (title: String) -> Unit,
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
    val title = bot?.title ?: name
    var tab by rememberSaveable { mutableStateOf(BotTab.Chat) }
    var menuOpen by remember { mutableStateOf(false) }
    var startingOver by rememberSaveable { mutableStateOf(false) }
    var removing by rememberSaveable { mutableStateOf(false) }
    val search = rememberSearch()
    BackHandler(enabled = search.open, onBack = search::close)
    // Up to the newest messages are loaded; whether that is all of the conversation is said in the field.
    val loaded = hubs.chats.collectAsStateWithLifecycle().value[key].orEmpty().size

    Page(
        top = {
            Column {
                if (search.open) {
                    SearchBar(
                        search,
                        if (loaded < CHAT_LIMIT) {
                            stringResource(R.string.search_conversation)
                        } else {
                            pluralStringResource(R.plurals.search_messages, CHAT_LIMIT, CHAT_LIMIT)
                        },
                    )
                } else DetailBar(title, onBack, second = listOfNotNull(bot?.engine, bot?.model).joinToString(" · ")) {
                    CallButton(
                        machine,
                        commands,
                        onCall = {
                            // A call needs a voice model on the machine; without one, this is where to choose it.
                            commands.send { if (hubs.voice(machine.id) == null) onVoice() else onCall() }
                        },
                    )
                    Box {
                        IconAction(
                            R.drawable.ic_more,
                            stringResource(R.string.actions_for, title),
                            onClick = { menuOpen = true },
                        )
                        Menu(menuOpen, onDismiss = { menuOpen = false }) {
                            MenuItem(
                                stringResource(R.string.search),
                                onClick = {
                                    menuOpen = false
                                    tab = BotTab.Chat
                                    search.show()
                                },
                            )
                            MenuItem(
                                stringResource(R.string.new_conversation),
                                onClick = {
                                    menuOpen = false
                                    startingOver = true
                                },
                                enabled = machine.controllable,
                            )
                            MenuItem(
                                stringResource(R.string.memory),
                                onClick = {
                                    menuOpen = false
                                    onMemory()
                                },
                            )
                            // A read-only phone may take a copy; the archive leaves through the share sheet.
                            MenuItem(
                                stringResource(R.string.export),
                                onClick = {
                                    menuOpen = false
                                    onExport(title)
                                },
                                enabled = machine.status is Status.Connected,
                            )
                            MenuItem(
                                stringResource(R.string.edit),
                                onClick = {
                                    menuOpen = false
                                    onEdit()
                                },
                                enabled = machine.controllable,
                            )
                            MenuItem(
                                stringResource(R.string.remove),
                                onClick = {
                                    menuOpen = false
                                    removing = true
                                },
                                enabled = machine.controllable,
                            )
                        }
                    }
                }
                Tabs(
                    BotTab.entries,
                    selected = tab,
                    onSelect = {
                        tab = it
                        // Only the chat is searched.
                        if (it != BotTab.Chat) search.close()
                    },
                    Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x8),
                ) { stringResource(it.label) }
            }
        },
        commands = commands,
        // As on the session screen: keeps a refusal above the keyboard.
        keyboard = true,
    ) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        when {
            // The hub has not listed its bots yet, e.g. right after the app was restored.
            bot == null -> Column(modifier) { MachineHeader(machine, named = false) }
            tab == BotTab.Routines -> Routines(hubs, machine, bot, commands, onAddRoutine, modifier)
            else -> ChatPane(
                hubs,
                machine,
                bot,
                commands,
                onEdit = onEdit,
                onVoice = onVoice,
                search = search,
                modifier = modifier,
            )
        }
    }

    if (startingOver) {
        ConfirmDialog(
            title = stringResource(R.string.new_conversation),
            text = stringResource(R.string.new_conversation_body, title),
            confirm = stringResource(R.string.start_over),
            onConfirm = {
                commands.send { hubs.newChat(key) }
                startingOver = false
            },
            onDismiss = { startingOver = false },
        )
    }
    if (removing) {
        ConfirmDialog(
            title = stringResource(R.string.remove_title, title),
            text = stringResource(R.string.remove_bot_body),
            confirm = stringResource(R.string.remove),
            onConfirm = {
                // The screen closes by itself once the bot is gone.
                commands.send { hubs.removeBot(key) }
                removing = false
            },
            onDismiss = { removing = false },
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
    // By name, so the dialogs close by themselves if the routine goes away.
    var showing by rememberSaveable { mutableStateOf<String?>(null) }
    var removing by rememberSaveable { mutableStateOf<String?>(null) }

    LazyColumn(modifier) {
        if (machine.readOnly) {
            item(key = "read-only") { ReadOnlyLine() }
        }
        if (bot.routines.isEmpty()) {
            item(key = "none") { Note(stringResource(R.string.no_routines)) }
        }
        items(bot.routines, key = { "routine/${it.name}" }) { routine ->
            ListRow(routine.name, routine.summary(), onClick = { showing = routine.name })
        }
        item(key = "add") {
            PillButton(
                stringResource(R.string.add_routine),
                onAdd,
                Modifier.padding(horizontal = Theme.space.x20, vertical = Theme.space.x8),
                enabled = machine.controllable,
            )
        }
    }

    bot.routines.find { it.name == showing }?.let { routine ->
        Sheet(
            title = routine.name,
            onDismiss = { showing = null },
            text = routine.summary(),
            buttons = {
                // Removing is asked about once more; only there is it red.
                PillButton(
                    stringResource(R.string.remove),
                    onClick = {
                        showing = null
                        removing = routine.name
                    },
                    Modifier.weight(1f),
                    enabled = machine.controllable,
                )
                PillButton(stringResource(R.string.close), onClick = { showing = null }, Modifier.weight(1f))
            },
        ) {
            Text(routine.what, style = Theme.type.body)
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

/** When the routine runs, until when, and whether it only reports. That it acts is the default and not said. */
@Composable
private fun Routine.summary(): String =
    listOfNotNull(
        until?.let { stringResource(R.string.routine_until, schedule, it) } ?: schedule,
        stringResource(R.string.routine_reports).takeIf { report },
    ).joinToString(" · ")

/**
 * Starts a call. A read-only phone may not place one; there the button
 * looks switched off and says why when tapped, which a disabled button
 * could not.
 */
@Composable
private fun CallButton(machine: MachineState, commands: Commands, onCall: () -> Unit) {
    val reason = stringResource(R.string.read_only)
    IconAction(
        R.drawable.ic_wave,
        stringResource(R.string.call),
        onClick = { if (machine.readOnly) commands.report(reason) else onCall() },
        enabled = machine.status is Status.Connected && !commands.busy,
        dimmed = machine.readOnly,
    )
}
