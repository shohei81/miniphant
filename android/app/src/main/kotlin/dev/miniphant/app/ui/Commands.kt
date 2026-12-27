package dev.miniphant.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.QuickPrompt
import dev.miniphant.app.R
import dev.miniphant.app.SessionKey
import dev.miniphant.app.commandsFor
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.AgentCommand
import uniffi.mphant_ffi.HubException

/** How often an agent that had no commands to read is asked again while one is being typed. */
private const val ASK_AGAIN_MILLIS = 2_000L

/** What an agent's `/` menu holds: null until it was read, which has to wait until the agent is at rest. */
@Composable
fun rememberAgentCommands(hubs: HubRepository, key: SessionKey, wanted: Boolean): List<AgentCommand>? {
    var commands by remember(key) { mutableStateOf<List<AgentCommand>?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key, wanted) {
        if (!wanted) return@LaunchedEffect
        var read = false
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            // The hub has none while the agent works or shows something else.
            while (!read) {
                try {
                    val now = hubs.agentCommands(key)
                    if (now.isNotEmpty() || commands == null) commands = now
                    read = now.isNotEmpty()
                } catch (_: HubException) {
                    // Without the list a command can still be typed.
                }
                if (!read) delay(ASK_AGAIN_MILLIS)
            }
        }
    }
    return commands
}

/**
 * The agent's own commands while [text] begins one: tapped, one runs
 * ([onRun]); held, it is written out to add words ([onWrite]). Nothing while
 * the agent has no list to read.
 */
@Composable
fun CommandOffers(
    hubs: HubRepository,
    key: SessionKey,
    text: String,
    onRun: (String) -> Unit,
    onWrite: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val begun = text.startsWith('/') && text.none { it.isWhitespace() }
    val commands = rememberAgentCommands(hubs, key, wanted = begun).orEmpty()
    if (!begun) return
    val found = remember(commands, text) { commandsFor(text, commands) }
    if (found.isEmpty()) return
    Panel(modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x8), floats = true) {
        LazyColumn(Modifier.heightIn(max = Theme.size.offers), contentPadding = PaddingValues(Theme.space.x6)) {
            itemsIndexed(found, key = { _, it -> it.name }) { at, command ->
                CommandRow(command, text, first = at == 0, onRun, onWrite)
            }
        }
    }
}

/** A command by its name, the letters looked for heavier, and what it does. */
@Composable
private fun CommandRow(command: AgentCommand, query: String, first: Boolean, onRun: (String) -> Unit, onWrite: (String) -> Unit) {
    val haptics = LocalHapticFeedback.current
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = Theme.size.row)
            .clip(FieldShape)
            .background(if (first) Theme.colors.fillPressed else Color.Transparent)
            .combinedClickable(
                role = Role.Button,
                onLongClickLabel = stringResource(R.string.commands_write, command.name),
                onLongClick = {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    onWrite(command.name)
                },
                onClick = { onRun(command.name) },
            )
            .padding(horizontal = Theme.space.x10, vertical = Theme.space.x6),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(matched(command.name, query), style = Theme.type.body, color = Theme.colors.secondary, maxLines = 1)
        Text(
            command.detail,
            Modifier.weight(1f),
            style = Theme.type.second,
            color = Theme.colors.secondary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** [name] with the letters of [query] heavier, in ink; all of it in ink while nothing is looked for. */
@Composable
private fun matched(name: String, query: String): AnnotatedString {
    val ink = Theme.colors.ink
    return remember(name, query, ink) {
        buildAnnotatedString {
            append(name)
            val heavy = SpanStyle(color = ink, fontWeight = FontWeight.SemiBold)
            if (query.length < 2) {
                addStyle(SpanStyle(color = ink), 0, name.length)
                return@buildAnnotatedString
            }
            var at = 0
            for (letter in query) {
                val found = name.indexOf(letter, at, ignoreCase = true)
                if (found < 0) break
                addStyle(heavy, found, found + 1)
                at = found + 1
            }
        }
    }
}

/**
 * What an agent says of itself, and the ways to its own dialogs: its model
 * where it has a command for it, its next mode, and all its commands.
 */
@Composable
fun AgentSheet(
    hubs: HubRepository,
    key: SessionKey,
    agent: String?,
    title: String,
    about: List<String>,
    onRun: (String) -> Unit,
    onMode: () -> Unit,
    onCommands: () -> Unit,
    onDismiss: () -> Unit,
) {
    val commands = rememberAgentCommands(hubs, key, wanted = true)
    LowerSheet(onDismiss) {
        SheetTitle(title, leading = { AgentMark(agent, size = Theme.size.rowIcon, tint = Theme.colors.ink) }) {
            IconAction(R.drawable.ic_x, stringResource(R.string.close), onDismiss, tint = Theme.colors.secondary)
        }
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x12)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(Theme.space.x12),
        ) {
            if (about.isNotEmpty()) Text(about.joinToString(" · "), style = Theme.type.step, color = Theme.colors.secondary)
            SettingsGroup(label = null) {
                if (commands.orEmpty().any { it.name == MODEL }) {
                    row {
                        SettingsRow(
                            stringResource(R.string.agent_model),
                            icon = R.drawable.ic_bot,
                            second = stringResource(R.string.agent_model_hint),
                            onClick = { onRun(MODEL) },
                        )
                    }
                }
                row {
                    SettingsRow(
                        stringResource(R.string.agent_mode),
                        icon = R.drawable.ic_sliders_horizontal,
                        second = stringResource(R.string.agent_mode_hint),
                        onClick = onMode,
                    ) { EndIcon(R.drawable.ic_refresh_cw) }
                }
                row { SettingsRow(stringResource(R.string.agent_commands), icon = R.drawable.ic_square_slash, onClick = onCommands) }
            }
        }
    }
}

private const val MODEL = "/model"

/** All commands of an agent, with a search. */
@Composable
fun CommandsSheet(hubs: HubRepository, key: SessionKey, onRun: (String) -> Unit, onWrite: (String) -> Unit, onDismiss: () -> Unit) {
    val commands = rememberAgentCommands(hubs, key, wanted = true)
    var query by rememberSaveable { mutableStateOf("") }
    LowerSheet(onDismiss) {
        SheetTitle(stringResource(R.string.agent_commands)) {
            IconAction(R.drawable.ic_x, stringResource(R.string.close), onDismiss, tint = Theme.colors.secondary)
        }
        SearchField(query, { query = it }, stringResource(R.string.search_commands), Modifier.padding(horizontal = Theme.space.x16))
        val found = remember(commands, query) { commandsFor("/" + query.trim().removePrefix("/"), commands.orEmpty()) }
        when {
            commands == null -> Loading(stringResource(R.string.reading_commands))
            commands.isEmpty() -> Loading(stringResource(R.string.no_commands))
        }
        LazyColumn(Modifier.weight(1f, fill = false).navigationBarsPadding(), contentPadding = PaddingValues(Theme.space.x6)) {
            items(found, key = { it.name }) { CommandRow(it, "/" + query.trim(), first = false, onRun, onWrite) }
        }
    }
}

/** The prompts the user keeps at hand; a tap puts one into the field. */
@Composable
fun PromptsSheet(prompts: List<QuickPrompt>, onPick: (QuickPrompt) -> Unit, onEdit: () -> Unit, onDismiss: () -> Unit) {
    LowerSheet(onDismiss) {
        SheetTitle(stringResource(R.string.quick_prompts)) {
            IconAction(R.drawable.ic_pencil, stringResource(R.string.quick_prompts_edit), onEdit, tint = Theme.colors.secondary, small = true)
            IconAction(R.drawable.ic_x, stringResource(R.string.close), onDismiss, tint = Theme.colors.secondary)
        }
        if (prompts.isEmpty()) SettingsRow(stringResource(R.string.quick_prompts_none), icon = R.drawable.ic_plus, onClick = onEdit) {}
        LazyColumn(Modifier.weight(1f, fill = false).navigationBarsPadding()) {
            items(prompts) { prompt ->
                SettingsRow(prompt.name, icon = R.drawable.ic_zap, second = prompt.text, secondLines = 2, onClick = { onPick(prompt) }) {}
            }
        }
    }
}
