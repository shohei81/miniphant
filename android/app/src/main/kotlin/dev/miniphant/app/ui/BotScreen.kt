package dev.miniphant.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.BotKey
import dev.miniphant.app.CHAT_LIMIT
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import uniffi.mphant_ffi.Status

/** One bot: the conversation with it. Everything else about it is on its page, opened from the header. */
@Composable
fun BotScreen(
    hubs: HubRepository,
    machine: MachineState?,
    name: String,
    onPage: () -> Unit,
    onEdit: () -> Unit,
    onCall: () -> Unit,
    onBrowser: () -> Unit,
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
    val title = bot?.title ?: name
    var menuOpen by remember { mutableStateOf(false) }
    var startingOver by rememberSaveable { mutableStateOf(false) }
    val search = rememberSearch()
    BackHandler(enabled = search.open, onBack = search::close)
    // Up to the newest messages are loaded; whether that is all of the conversation is said in the field.
    val loaded = hubs.chats.collectAsStateWithLifecycle().value[key].orEmpty().size
    val warning = hubs.botWarnings.collectAsStateWithLifecycle().value[key]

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
                } else DetailBar(
                    title,
                    onBack,
                    second = bot?.let { listOfNotNull(it.engine, it.model, machine.name).joinToString(" · ") },
                    onTitle = stringResource(R.string.bot_page_open) to onPage) {
                    if (bot?.browser == true) {
                        IconAction(R.drawable.ic_browser, stringResource(R.string.browser_watch), onBrowser)
                    }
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
                                stringResource(R.string.bot_page),
                                onClick = {
                                    menuOpen = false
                                    onPage()
                                },
                            )
                        }
                    }
                }
                if (warning != null) {
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        FormText(warning, Modifier.weight(1f))
                        PillButton(stringResource(R.string.close), { hubs.dismissBotWarning(key) }, small = true)
                    }
                }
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
            else -> ChatPane(
                hubs,
                machine,
                bot,
                commands,
                onEdit = onEdit,
                onVoice = onVoice,
                onBrowser = onBrowser,
                onCall = { commands.send { if (hubs.voice(machine.id) == null) onVoice() else onCall() } },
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
}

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
