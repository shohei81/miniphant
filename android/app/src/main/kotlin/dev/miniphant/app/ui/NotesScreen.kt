package dev.miniphant.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.describeStatus
import uniffi.mphant_ffi.Status
import uniffi.mphant_ffi.maxNotesBytes

/**
 * Notes the machine keeps in plain text: with a [bot], what that bot
 * remembers (its `MEMORY.md`, which it writes itself); without one, what
 * every bot on the machine is told about the user (`USER.md`). A phone
 * paired read-only reads them.
 */
@Composable
fun NotesScreen(hubs: HubRepository, machine: MachineState?, bot: String?, onBack: () -> Unit) {
    if (machine == null || (bot != null && machine.bots?.none { it.name == bot } == true)) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val key = bot?.let { BotKey(machine.id, it) }
    val title = machine.bots?.find { it.name == bot }?.title ?: bot
    val commands = rememberCommands()
    val connected = machine.status is Status.Connected

    // What the machine had when it was last read, and what is in the field; null until read.
    var loaded by rememberSaveable { mutableStateOf<String?>(null) }
    var text by rememberSaveable { mutableStateOf("") }
    var changedThere by rememberSaveable { mutableStateOf<String?>(null) }
    var leaving by rememberSaveable { mutableStateOf(false) }
    val edited = loaded != null && text != loaded

    suspend fun read(): String? = commands.ask { if (key != null) hubs.memory(key) else hubs.userNotes(machine.id) }

    LaunchedEffect(connected) {
        if (connected && !edited) {
            read()?.let {
                loaded = it
                text = it
            }
        }
    }

    fun save(value: String) = commands.send {
        if (key != null) hubs.setMemory(key, value) else hubs.setUserNotes(machine.id, value)
        loaded = value
        if (text == value) onBack()
    }

    val tooLong = text.encodeToByteArray().size.toULong() > maxNotesBytes()
    val canSave = edited && machine.controllable && !commands.busy && !tooLong
    BackHandler(enabled = edited) { leaving = true }

    Page(
        top = {
            DetailBar(
                title = stringResource(if (bot != null) R.string.memory else R.string.about_you),
                onBack = { if (edited) leaving = true else onBack() },
                second = listOfNotNull(title, machine.name).joinToString(" · "),
            ) {
                if (!machine.readOnly) {
                    PillButton(
                        stringResource(R.string.save),
                        onClick = {
                            // The bot may have written to it since it was read: say so rather than overwrite it.
                            commands.send {
                                val there = read() ?: return@send
                                if (there != loaded) changedThere = there else save(text)
                            }
                        },
                        kind = ButtonKind.Primary,
                        small = true,
                        enabled = canSave,
                    )
                }
            }
        },
        commands = commands,
        keyboard = true,
    ) { padding ->
        Form(padding) {
            FormText(
                if (key != null) stringResource(R.string.memory_intro, title.orEmpty()) else stringResource(R.string.about_you_intro, machine.name),
            )
            when {
                !connected && loaded == null -> FormText(machine.describeStatus(LocalResources.current), problem = true)
                loaded == null -> Loading(stringResource(R.string.notes_loading), rail = Theme.space.x4)
                else -> {
                    Field(
                        value = text,
                        onValueChange = { text = it },
                        label = stringResource(if (key != null) R.string.memory else R.string.about_you),
                        readOnly = machine.readOnly,
                        singleLine = false,
                        minLines = NOTES_LINES,
                        placeholder = stringResource(R.string.notes_empty),
                    )
                    if (tooLong) {
                        FormText(stringResource(R.string.notes_too_long, (maxNotesBytes() / 1024u).toInt()), problem = true)
                    }
                    if (machine.readOnly) FormText(stringResource(R.string.read_only))
                }
            }
        }
    }

    changedThere?.let { there ->
        Sheet(
            title = stringResource(R.string.notes_changed_title),
            onDismiss = { changedThere = null },
            text = stringResource(if (key != null) R.string.memory_changed_body else R.string.about_you_changed_body, title.orEmpty()),
            buttons = {
                PillButton(
                    stringResource(R.string.notes_take_theirs),
                    onClick = {
                        loaded = there
                        text = there
                        changedThere = null
                    },
                    Modifier.weight(1f),
                )
                PillButton(
                    stringResource(R.string.notes_keep_mine),
                    onClick = {
                        changedThere = null
                        save(text)
                    },
                    Modifier.weight(1f),
                    kind = ButtonKind.Primary,
                )
            },
        )
    }
    if (leaving) {
        ConfirmDialog(
            title = stringResource(R.string.notes_discard_title),
            text = stringResource(R.string.notes_discard_body),
            confirm = stringResource(R.string.discard),
            onConfirm = {
                leaving = false
                onBack()
            },
            onDismiss = { leaving = false },
        )
    }
}

private const val NOTES_LINES = 10
