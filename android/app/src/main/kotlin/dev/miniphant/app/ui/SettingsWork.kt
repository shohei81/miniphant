package dev.miniphant.app.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.TextUnitType
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Habits
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.QuickPrompt
import dev.miniphant.app.R
import dev.miniphant.app.agentName
import dev.miniphant.app.defaultQuickPrompts
import dev.miniphant.app.terminal.RowKey
import dev.miniphant.app.terminalPoints
import dev.miniphant.app.typedPath
import uniffi.mphant_ffi.HubException

/** The agents to choose the default from before any machine said which it has. */
private val knownAgents = listOf("claude", "codex", "omp", "opencode", "gemini", "grok")

/** What a new session begins with, Vim mode, and the prompts at hand. */
@Composable
fun AgentsPage(habits: Habits, hubs: HubRepository, machines: List<MachineState>, onPage: (SettingsPage) -> Unit, onBack: () -> Unit) {
    val agent by habits.agent.flow.collectAsStateWithLifecycle()
    val folder by habits.folder.flow.collectAsStateWithLifecycle()
    val vim by habits.vim.flow.collectAsStateWithLifecycle()
    val prompts by habits.quickPrompts.flow.collectAsStateWithLifecycle()
    val connected = machines.filter { it.controllable }.map { it.id }
    val installed by produceState(emptyList<String>(), connected) {
        value = connected.flatMap { id ->
            try {
                hubs.startOptions(id).harnesses.filter { it.installed }.map { it.name }
            } catch (_: HubException) {
                emptyList()
            }
        }.distinct()
    }
    Page(top = { DetailBar(stringResource(R.string.settings_agents), onBack) }) { padding ->
        Form(padding) {
            SettingsGroup(stringResource(R.string.new_begins)) {
                row {
                    val chosen = agent
                    val last = stringResource(R.string.default_last)
                    val shell = stringResource(R.string.shell)
                    fun name(of: String) = if (of.isEmpty()) shell else agentName(of)
                    SelectRow(
                        stringResource(R.string.default_agent),
                        chosen?.let(::name) ?: last,
                        R.drawable.ic_bot,
                        mark = chosen?.let { { AgentMark(it.ifEmpty { null }) } },
                    ) { close ->
                        val pick = { of: String? ->
                            close()
                            habits.agent.value = of
                        }
                        MenuItem(last, onClick = { pick(null) }, chosen = chosen == null)
                        for (of in (installed.ifEmpty { knownAgents } + listOfNotNull(chosen) + "").distinct().sortedBy { it.isEmpty() }) {
                            MenuItem(name(of), onClick = { pick(of) }, chosen = of == chosen)
                        }
                    }
                }
                row {
                    SettingsRow(
                        stringResource(R.string.default_folder),
                        icon = R.drawable.ic_folder,
                        value = folder ?: stringResource(R.string.default_last),
                        onClick = { onPage(SettingsPage.Folder) },
                    )
                }
            }
            SettingsGroup(stringResource(R.string.in_agents)) {
                row {
                    SwitchRow(
                        stringResource(R.string.vim_mode),
                        vim,
                        { habits.vim.value = it },
                        icon = R.drawable.ic_text_cursor_input,
                        second = stringResource(R.string.vim_mode_hint),
                    )
                }
            }
            SettingsGroup(stringResource(R.string.writing)) {
                row {
                    SettingsRow(
                        stringResource(R.string.quick_prompts),
                        icon = R.drawable.ic_zap,
                        second = stringResource(R.string.quick_prompts_hint),
                        value = (prompts ?: defaultQuickPrompts(LocalResources.current)).size.toString(),
                        onClick = { onPage(SettingsPage.QuickPrompts) },
                    )
                }
            }
        }
    }
}

/** Where a new session begins: where the last one did, or in one folder of every machine. */
@Composable
fun FolderPage(habits: Habits, onBack: () -> Unit) {
    val folder by habits.folder.flow.collectAsStateWithLifecycle()
    var path by rememberSaveable { mutableStateOf(folder.orEmpty()) }
    // What is no path yet is not kept.
    LaunchedEffect(path) { if (path.isNotBlank()) typedPath(path)?.let { habits.folder.value = it } }
    Page(top = { DetailBar(stringResource(R.string.default_folder), onBack) }, keyboard = true) { padding ->
        Form(padding) {
            SettingsGroup(label = null, inset = Theme.space.x16) {
                row {
                    ChoiceRow(
                        stringResource(R.string.default_last),
                        chosen = folder == null,
                        onChoose = {
                            habits.folder.value = null
                            path = ""
                        },
                        second = stringResource(R.string.folder_last_hint),
                    )
                }
            }
            Column {
                PlainField(
                    path,
                    { path = it },
                    stringResource(R.string.folder_path_hint),
                    keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false),
                )
            }
        }
    }
}

/** The prompts the user keeps at hand: a tap changes one, pulled aside it can be deleted, held it is put elsewhere. */
@Composable
fun QuickPromptsPage(habits: Habits, onBack: () -> Unit) {
    val own by habits.quickPrompts.flow.collectAsStateWithLifecycle()
    val prompts = own ?: defaultQuickPrompts(LocalResources.current)
    // The place of the one being changed; one past the end adds.
    var editing by rememberSaveable { mutableStateOf<Int?>(null) }
    Page(
        top = {
            DetailBar(stringResource(R.string.quick_prompts), onBack) {
                IconAction(R.drawable.ic_plus, stringResource(R.string.quick_prompts_new), onClick = { editing = prompts.size })
            }
        },
    ) { padding ->
        Form(padding) {
            if (prompts.isEmpty()) {
                FormText(stringResource(R.string.quick_prompts_none))
            } else {
                Column {
                    CardOf {
                        Reorderable(prompts, id = { it }, held = true, onOrder = { habits.quickPrompts.value = it }) { index, prompt, drag ->
                            val delete = SwipeAction(R.drawable.ic_trash_2, stringResource(R.string.delete), danger = true) {
                                habits.quickPrompts.value = prompts - prompt
                            }
                            SwipeRow(emptyList(), listOf(delete), ground = Theme.colors.card) {
                                Column {
                                    if (index > 0) Line(Modifier.padding(start = Theme.space.x50))
                                    SettingsRow(
                                        prompt.name,
                                        drag.clickable(role = Role.Button) { editing = prompts.indexOf(prompt) },
                                        icon = R.drawable.ic_zap,
                                        second = prompt.text,
                                        secondLines = 1,
                                    ) { EndIcon(R.drawable.ic_grip_vertical) }
                                }
                            }
                        }
                    }
                    FormText(stringResource(R.string.quick_prompts_note), Modifier.padding(top = Theme.space.x8))
                }
            }
        }
    }
    val at = editing ?: return
    val before = prompts.getOrNull(at)
    var name by rememberSaveable(at) { mutableStateOf(before?.name.orEmpty()) }
    var text by rememberSaveable(at) { mutableStateOf(before?.text.orEmpty()) }
    Sheet(
        title = stringResource(if (before != null) R.string.quick_prompts_one else R.string.quick_prompts_new),
        onDismiss = { editing = null },
        buttons = {
            PillButton(stringResource(R.string.cancel), onClick = { editing = null }, Modifier.weight(1f))
            PillButton(
                stringResource(R.string.save),
                onClick = {
                    val said = text.trim()
                    val made = QuickPrompt(name.trim().ifEmpty { said.lineSequence().first().take(24) }, said)
                    // One kept twice would be two entries that do the same.
                    habits.quickPrompts.value = (if (before != null) prompts.toMutableList().also { it[at] = made } else prompts + made).distinct()
                    editing = null
                },
                Modifier.weight(1f),
                kind = ButtonKind.Primary,
                enabled = text.isNotBlank(),
            )
        },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x14)) {
            Field(name, { name = it }, stringResource(R.string.quick_prompt_name))
            Field(text, { text = it }, stringResource(R.string.quick_prompt_text), singleLine = false, minLines = 3)
        }
    }
}

/** How a conversation shows what the agent does, and what Return does. */
@Composable
fun ConversationPage(habits: Habits, onBack: () -> Unit) {
    val open by habits.stepsOpen.flow.collectAsStateWithLifecycle()
    val live by habits.liveOutput.flow.collectAsStateWithLifecycle()
    val sends by habits.returnSends.flow.collectAsStateWithLifecycle()
    Page(top = { DetailBar(stringResource(R.string.settings_conversation), onBack) }) { padding ->
        Form(padding) {
            Column {
                SectionHeader(stringResource(R.string.steps_setting))
                Segments(listOf(false, true), open, { habits.stepsOpen.value = it }) { stringResource(if (it) R.string.steps_unfolded else R.string.steps_folded) }
                FormText(stringResource(R.string.steps_setting_note), Modifier.padding(top = Theme.space.x8))
            }
            SettingsGroup(stringResource(R.string.while_works)) {
                row {
                    SwitchRow(stringResource(R.string.live_output), live, { habits.liveOutput.value = it }, icon = R.drawable.ic_scroll_text, second = stringResource(R.string.live_output_hint))
                }
            }
            SettingsGroup(stringResource(R.string.keyboard)) {
                row {
                    SwitchRow(stringResource(R.string.return_sends), sends, { habits.returnSends.value = it }, icon = R.drawable.ic_corner_down_left, second = stringResource(R.string.return_sends_hint))
                }
            }
        }
    }
}

/** How terminals look and what is over their keyboard. */
@Composable
fun TerminalPage(habits: Habits, onPage: (SettingsPage) -> Unit, onBack: () -> Unit) {
    val points by habits.terminalText.flow.collectAsStateWithLifecycle()
    val keys by habits.rowKeys.flow.collectAsStateWithLifecycle()
    val keepsOn by habits.keepsScreenOn.flow.collectAsStateWithLifecycle()
    Page(top = { DetailBar(stringResource(R.string.settings_terminal), onBack) }) { padding ->
        Form(padding) {
            Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x12)) {
                Panel(color = Theme.colors.background) {
                    val style = Theme.type.terminal.copy(fontSize = TextUnit(points, TextUnitType.Sp), lineHeight = TextUnit(points * 1.45f, TextUnitType.Sp))
                    val blue = Theme.colors.accent
                    val quiet = Theme.colors.tertiary
                    val ink = Theme.colors.ink
                    Text(
                        buildAnnotatedString {
                            withStyle(SpanStyle(color = blue)) { append("~/src/miniphant") }
                            withStyle(SpanStyle(color = quiet)) { append(" main*") }
                            append("\n❯ cargo test")
                            withStyle(SpanStyle(background = ink)) { append(" ") }
                        },
                        Modifier.padding(Theme.space.x12),
                        style = style,
                    )
                }
                SettingsGroup(label = null) { row { SizeRow(points, terminalPoints) { habits.terminalText.value = it } } }
            }
            SettingsGroup(stringResource(R.string.typing)) {
                row {
                    val named = keys.filter { it.label == null }.take(KEYS_NAMED)
                    val more = keys.sumOf { it.caps.size } - named.size
                    val names = named.joinToString(stringResource(R.string.list_comma)) { it.caps.first().text }
                    SettingsRow(
                        stringResource(R.string.terminal_keys),
                        icon = R.drawable.ic_keyboard,
                        second = if (more > 0) stringResource(R.string.keys_sum, names, more) else names,
                        onClick = { onPage(SettingsPage.Keys) },
                    )
                }
                row {
                    SwitchRow(stringResource(R.string.screen_on), keepsOn, { habits.keepsScreenOn.value = it }, icon = R.drawable.ic_sun, second = stringResource(R.string.screen_on_hint))
                }
            }
        }
    }
}

/** How many keys of the row are named where it is summed up. */
private const val KEYS_NAMED = 4

/** Which keys are over the keyboard, and in what order. */
@Composable
fun KeysPage(habits: Habits, onBack: () -> Unit) {
    val keys by habits.rowKeys.flow.collectAsStateWithLifecycle()
    Page(
        top = {
            DetailBar(stringResource(R.string.terminal_keys), onBack) {
                IconAction(R.drawable.ic_rotate_ccw, stringResource(R.string.keys_reset), onClick = { habits.rowKeys.value = RowKey.usual }, enabled = keys != RowKey.usual)
            }
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            CapStrip(keys.flatMap { it.caps }) { cap, modifier -> CapKey(cap, modifier) {} }
            Column(
                Modifier.verticalScroll(rememberScrollState()).padding(horizontal = Theme.space.x16, vertical = Theme.space.x12),
                verticalArrangement = Arrangement.spacedBy(Theme.space.x20),
            ) {
                if (keys.isNotEmpty()) {
                    Column {
                        SectionHeader(stringResource(R.string.keys_shown))
                        CardOf {
                            Reorderable(keys, id = { it.id }, held = false, onOrder = { habits.rowKeys.value = it }) { index, key, drag ->
                                Column {
                                    if (index > 0) Line(Modifier.padding(start = Theme.space.x50))
                                    KeyRow(key, shown = true, onSwitch = { habits.rowKeys.value = keys - key }) {
                                        Box(drag.size(Theme.size.key), contentAlignment = Alignment.CenterEnd) { EndIcon(R.drawable.ic_grip_vertical) }
                                    }
                                }
                            }
                        }
                    }
                }
                val rest = RowKey.all - keys.toSet()
                if (rest.isNotEmpty()) {
                    SettingsGroup(stringResource(R.string.keys_more)) {
                        for (key in rest) row { KeyRow(key, shown = false, onSwitch = { habits.rowKeys.value = keys + key }) }
                    }
                }
            }
        }
    }
}

/** A key by its name, with the button that takes it out of the row or puts it in. */
@Composable
private fun KeyRow(key: RowKey, shown: Boolean, onSwitch: () -> Unit, end: @Composable () -> Unit = {}) {
    val name = key.label?.let { stringResource(it) } ?: key.caps.first().text
    val action = stringResource(if (shown) R.string.attach_remove else R.string.keys_add, name)
    SettingsRow(
        name,
        if (shown) Modifier else Modifier.clickable(onClickLabel = action, role = Role.Button, onClick = onSwitch),
        second = if (key.holds) stringResource(R.string.key_holds) else null,
        leading = {
            Icon(
                painterResource(if (shown) R.drawable.ic_circle_minus else R.drawable.ic_circle_plus),
                action,
                Modifier.then(if (shown) Modifier.clickable(role = Role.Button, onClick = onSwitch) else Modifier).size(Theme.size.rowIcon),
                tint = if (shown) Theme.colors.secondary else Theme.colors.accent,
            )
        },
        control = end,
    )
}
