package dev.miniphant.app.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import dev.miniphant.app.BotKey
import dev.miniphant.app.Days
import dev.miniphant.app.Flipped
import dev.miniphant.app.HubChoice
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.Switches
import dev.miniphant.app.choiceRows
import dev.miniphant.app.daysOf
import dev.miniphant.app.inWeekOrder
import java.time.DayOfWeek
import java.time.format.TextStyle
import java.util.Locale
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.mphant_ffi.Bot
import uniffi.mphant_ffi.Connector
import uniffi.mphant_ffi.ConnectorState
import uniffi.mphant_ffi.EngineChoice
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Routine
import uniffi.mphant_ffi.SkillInfo
import uniffi.mphant_ffi.Status

/** When a routine runs, as people say it: "Weekdays at 08:00", "Every 30m". */
@Composable
fun Routine.readableSchedule(): String {
    val time = at
    return when {
        every != null -> stringResource(R.string.schedule_every, every.orEmpty())
        time == null -> schedule
        else -> when (daysOf(days)) {
            Days.Every -> stringResource(R.string.schedule_daily, time)
            Days.Weekdays -> stringResource(R.string.schedule_weekdays, time)
            Days.Weekends -> stringResource(R.string.schedule_weekends, time)
            Days.Some -> stringResource(
                R.string.schedule_days,
                inWeekOrder(days).joinToString(", ") { day ->
                    DayOfWeek.entries.find { it.name.startsWith(day.uppercase()) }
                        ?.getDisplayName(TextStyle.SHORT, Locale.getDefault()) ?: day
                },
                time,
            )
        }
    }
}

/**
 * Everything about one bot that is not its conversation: what it knows
 * about the user, what it does by itself, what it may touch, its
 * instructions, and under More what answers for it. A read-only phone
 * reads the same page without its controls.
 */
@Composable
fun BotPageScreen(
    hubs: HubRepository,
    machine: MachineState?,
    name: String,
    onAboutYou: () -> Unit,
    onMemory: () -> Unit,
    onAddRoutine: () -> Unit,
    onConnector: (name: String) -> Unit,
    onConnectors: () -> Unit,
    onEdit: () -> Unit,
    onExport: (title: String) -> Unit,
    onBrowser: (takeOver: Boolean) -> Unit,
    onBack: () -> Unit,
) {
    val bot = machine?.bots?.find { it.name == name }
    if (machine == null || (bot == null && machine.bots != null)) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    val key = BotKey(machine.id, name)
    val connected = machine.status is Status.Connected
    val able = machine.controllable
    var instructions by remember { mutableStateOf<String?>(null) }
    var roleTitle by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(connected, bot?.title, bot?.engine) {
        if (connected) commands.ask { hubs.instructions(key) }?.let { instructions = it }
    }
    LaunchedEffect(connected, bot?.role) {
        val role = bot?.role
        if (connected && role != null && roleTitle == null) {
            // An older hub has no roles to name; the row then says Instructions.
            roleTitle = try {
                hubs.roles(machine.id).find { it.name == role }?.title
            } catch (_: HubException) {
                null
            }
        }
    }
    val (connectors, askAgain) = rememberConnectors(hubs, machine, commands)
    var engines by remember { mutableStateOf<List<EngineChoice>?>(null) }
    var enginesShown by remember { mutableStateOf(false) }
    LaunchedEffect(connected, enginesShown) {
        if (connected && enginesShown) commands.ask { hubs.engines(machine.id) }?.let { engines = it }
    }
    var showing by rememberSaveable { mutableStateOf<String?>(null) }
    var removingRoutine by rememberSaveable { mutableStateOf<String?>(null) }
    var removing by rememberSaveable { mutableStateOf(false) }
    var forgetting by rememberSaveable { mutableStateOf(false) }
    val title = bot?.title ?: name

    Page(top = { DetailBar(title, onBack, second = stringResource(R.string.bot_page)) }, commands = commands) { padding ->
        if (bot == null) {
            Column(Modifier.padding(padding)) { MachineHeader(machine, named = false) }
            return@Page
        }
        Form(padding) {
            if (machine.readOnly) FormText(stringResource(R.string.read_only))
            SettingsGroup(stringResource(R.string.bot_knows)) {
                row {
                    SettingsRow(
                        stringResource(R.string.about_you),
                        Modifier.clickable(onClick = onAboutYou),
                        second = stringResource(R.string.bot_about_you_second, machine.name),
                    )
                }
                row {
                    SettingsRow(
                        stringResource(R.string.bot_remembers),
                        Modifier.clickable(onClick = onMemory),
                        second = stringResource(R.string.bot_remembers_second),
                    )
                }
            }
            SettingsGroup(stringResource(R.string.bot_by_itself)) {
                if (bot.routines.isEmpty()) {
                    row { SettingsRow(stringResource(R.string.nothing_yet)) }
                }
                for (routine in bot.routines) {
                    row {
                        SettingsRow(
                            routine.readableSchedule(),
                            Modifier.clickable { showing = routine.name },
                            second = routine.what,
                            secondLines = 2,
                        )
                    }
                }
                if (able) {
                    row {
                        SettingsRow(stringResource(R.string.add_routine)) {
                            PillButton(stringResource(R.string.add), onAddRoutine, small = true)
                        }
                    }
                }
            }
            connectors?.let { list -> MayTouch(hubs, machine, bot, list, commands, askAgain, onConnector) }
            if (machine.choosesSkills) MayFollow(hubs, machine, bot, commands)
            // Every bot on the machine shares its connectors; what is added
            // or removed there shows above on the way back.
            SettingsGroup(null) {
                row {
                    SettingsRow(
                        stringResource(R.string.connectors_on, machine.name),
                        second = stringResource(R.string.connectors_row),
                    ) {
                        PillButton(
                            stringResource(if (machine.readOnly) R.string.open else R.string.connectors_manage),
                            onClick = onConnectors,
                            small = true,
                        )
                    }
                }
            }
            SettingsGroup(stringResource(R.string.browser)) {
                row {
                    SettingsRow(
                        stringResource(R.string.browser_watch),
                        Modifier.clickable { onBrowser(false) },
                        second = stringResource(if (bot.browser) R.string.browser_open else R.string.browser_closed),
                    )
                }
                // Taking over and forgetting are this machine's control devices' to do.
                if (able) {
                    row {
                        SettingsRow(
                            stringResource(R.string.browser_sign_in),
                            second = stringResource(R.string.browser_sign_in_second),
                        ) {
                            PillButton(stringResource(R.string.browser_take_over), { onBrowser(true) }, small = true)
                        }
                    }
                    row {
                        SettingsRow(
                            stringResource(R.string.browser_forget),
                            second = stringResource(R.string.browser_forget_second),
                        ) {
                            PillButton(stringResource(R.string.forget), { forgetting = true }, small = true)
                        }
                    }
                }
            }
            SettingsGroup(stringResource(R.string.bot_instructions)) {
                row {
                    SettingsRow(
                        roleTitle ?: stringResource(R.string.bot_instructions),
                        second = instructions?.trim().orEmpty(),
                        secondLines = 3,
                    ) {
                        if (able) PillButton(stringResource(R.string.edit), onEdit, small = true)
                    }
                }
            }
            SettingsGroup(stringResource(R.string.bot_more)) {
                row {
                    SettingsRow(
                        stringResource(R.string.bot_answered_by),
                        second = bot.model,
                    ) {
                        // A harness is changed here; a provider also needs a model, and perhaps a key, on the form.
                        EngineChoiceSelect(bot, engines, machine, enabled = able && connected, enginesShown, { enginesShown = it }) { choice ->
                            val text = instructions
                            if (choice.provider || text == null) {
                                onEdit()
                            } else {
                                commands.send { hubs.editBot(key, bot.title, choice.name, null, bot.cwd, text) }
                            }
                        }
                    }
                }
                row {
                    SettingsRow(
                        stringResource(R.string.bot_working_folder),
                        second = bot.cwd ?: stringResource(R.string.bot_working_folder_own),
                    ) {
                        if (able) PillButton(stringResource(R.string.edit), onEdit, small = true)
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                // A read-only phone may take a copy; the archive leaves through the share sheet.
                PillButton(
                    stringResource(R.string.export),
                    onClick = { onExport(title) },
                    Modifier.weight(1f),
                    enabled = connected,
                )
                PillButton(
                    stringResource(R.string.remove),
                    onClick = { removing = true },
                    Modifier.weight(1f),
                    enabled = able,
                )
            }
        }
    }

    bot?.routines?.find { it.name == showing }?.let { routine ->
        Sheet(
            title = routine.readableSchedule(),
            onDismiss = { showing = null },
            text = listOfNotNull(
                routine.until?.let { stringResource(R.string.routine_until, routine.readableSchedule(), it) },
                stringResource(R.string.routine_reports).takeIf { routine.report },
            ).joinToString(" · ").ifEmpty { null },
            buttons = {
                // Removing is asked about once more; only there is it red.
                PillButton(
                    stringResource(R.string.remove),
                    onClick = {
                        showing = null
                        removingRoutine = routine.name
                    },
                    Modifier.weight(1f),
                    enabled = able,
                )
                PillButton(stringResource(R.string.close), onClick = { showing = null }, Modifier.weight(1f))
            },
        ) {
            Text(routine.what, style = Theme.type.body)
        }
    }
    bot?.routines?.find { it.name == removingRoutine }?.let { routine ->
        ConfirmDialog(
            title = stringResource(R.string.remove_title, routine.readableSchedule()),
            text = stringResource(R.string.remove_routine_body, title),
            confirm = stringResource(R.string.remove),
            onConfirm = {
                commands.send { hubs.removeRoutine(key, routine.name) }
                removingRoutine = null
            },
            onDismiss = { removingRoutine = null },
        )
    }
    if (forgetting) {
        ConfirmDialog(
            title = stringResource(R.string.browser_forget_title, title),
            text = stringResource(R.string.browser_forget_body),
            confirm = stringResource(R.string.forget),
            onConfirm = {
                commands.send { hubs.forgetBrowser(key) }
                forgetting = false
            },
            onDismiss = { forgetting = false },
        )
    }
    if (removing) {
        ConfirmDialog(
            title = stringResource(R.string.remove_title, title),
            text = stringResource(R.string.remove_bot_body),
            confirm = stringResource(R.string.remove),
            onConfirm = {
                // The page closes by itself once the bot is gone.
                commands.send { hubs.removeBot(key) }
                removing = false
            },
            onDismiss = { removing = false },
        )
    }
}

/** The engine's name in a select; choosing another changes what answers for the bot. */
@Composable
private fun EngineChoiceSelect(
    bot: Bot,
    engines: List<EngineChoice>?,
    machine: MachineState,
    enabled: Boolean,
    expanded: Boolean,
    onExpanded: (Boolean) -> Unit,
    onChoose: (EngineChoice) -> Unit,
) {
    Select(bot.engine, expanded = expanded, onExpanded = onExpanded, enabled = enabled) {
        if (engines == null) {
            Loading(stringResource(R.string.notes_loading))
            return@Select
        }
        for ((group, provider) in listOf(R.string.engines_harnesses to false, R.string.engines_providers to true)) {
            MenuLabel(stringResource(group))
            for (choice in engines.filter { it.provider == provider }) {
                MenuItem(
                    choice.name,
                    onClick = {
                        onExpanded(false)
                        if (choice.name != bot.engine) onChoose(choice)
                    },
                    second = when {
                        choice.ready -> null
                        choice.provider -> stringResource(R.string.engine_needs_key)
                        else -> stringResource(R.string.engine_not_installed, machine.name)
                    },
                )
            }
        }
    }
}

/**
 * The switches of one choice on a bot's page, its skills or its connectors,
 * while the hub's list of bots says what [hub] reads. Each flip is sent with
 * [set] in the order made, so the last one decides; a refusal is shown and
 * puts the switches back.
 */
private class PageSwitches(
    private val commands: Commands,
    private val hub: () -> HubChoice,
    private val set: State<suspend (List<String>?) -> Unit>,
) {
    private var switches by mutableStateOf(Switches())
    private val order = Mutex()

    /** What the switches show: null for every one. */
    val shown: List<String>? get() = switches.shown(hub())

    /** The switch for every one set to [on], with [all] the machine has. */
    fun every(on: Boolean, all: List<String>) = choose(switches.every(on, hub(), all))

    /** The switch of [name] set to [on]. */
    fun one(name: String, on: Boolean, all: List<String>) = choose(switches.one(name, on, hub(), all))

    private fun choose(flipped: Flipped) {
        switches = flipped.switches
        val flip = flipped.flip ?: return
        commands.send {
            try {
                order.withLock { set.value(flip.names) }
            } catch (refusal: HubException) {
                switches = switches.refused(flip.number, hub())
                throw refusal
            }
            switches = switches.answered(hub())
        }
    }
}

/**
 * The switches for what [choice] picks out of a bot, [bot] as the page draws
 * it. They read the hub's list as it last came, which the page may not have
 * drawn yet: a flip answered between the two would otherwise be weighed
 * against an older list than the hub has sent.
 */
@Composable
private fun rememberPageSwitches(
    hubs: HubRepository,
    key: BotKey,
    bot: Bot,
    choice: (Bot) -> List<String>?,
    commands: Commands,
    set: suspend (List<String>?) -> Unit,
): PageSwitches {
    val drawn = rememberUpdatedState(choice(bot))
    val sending = rememberUpdatedState(set)
    return remember(key) {
        val hub = {
            val machine = hubs.machines.value.find { it.id == key.machineId }
            val now = machine?.bots?.find { it.name == key.name }
            // Once the hub has dropped the bot, the page is about to go too.
            HubChoice(if (now == null) drawn.value else choice(now), machine?.botLists ?: 0)
        }
        PageSwitches(commands, hub, sending)
    }
}

/** A row's switch, or nothing to touch on a read-only phone. */
private fun Modifier.switchable(able: Boolean, on: Boolean, flip: (Boolean) -> Unit): Modifier =
    if (able) toggleable(on, role = Role.Switch, onValueChange = flip) else this

/** The label above what the bot may not use. */
@Composable
private fun OthersLabel() {
    Text(
        stringResource(R.string.bot_others),
        Modifier.padding(horizontal = Theme.space.x14, vertical = Theme.space.x8),
        style = Theme.type.label,
        color = Theme.colors.secondary,
    )
}

/**
 * The skills the bot may follow: one switch for every skill on the machine,
 * now and later; turned off, a switch for each one there is, those chosen
 * first, then any chosen that the machine no longer has, then the rest. A
 * switch moves when flipped and goes back if the hub refuses. A read-only
 * phone sees what is chosen without switches.
 */
@Composable
private fun MayFollow(hubs: HubRepository, machine: MachineState, bot: Bot, commands: Commands) {
    val key = BotKey(machine.id, bot.name)
    val able = machine.controllable
    val connected = machine.status is Status.Connected
    var all by remember { mutableStateOf<List<SkillInfo>?>(null) }
    LaunchedEffect(connected) {
        if (connected) commands.ask { hubs.skills(machine.id) }?.let { all = it }
    }
    val switches = rememberPageSwitches(hubs, key, bot, Bot::skills, commands) { hubs.setBotSkills(key, it) }

    SettingsGroup(stringResource(R.string.bot_skills)) {
        val skills = all
        if (skills == null) {
            row { Loading(stringResource(R.string.notes_loading)) }
            return@SettingsGroup
        }
        val chosen = switches.shown
        if (skills.isEmpty() && chosen.isNullOrEmpty()) {
            row { SettingsRow(stringResource(R.string.bot_skills_none, machine.name)) }
            return@SettingsGroup
        }
        val names = skills.map { it.name }
        row {
            SettingsRow(
                stringResource(R.string.bot_skills_every),
                Modifier.switchable(able, chosen == null) { switches.every(it, names) },
                second = stringResource(R.string.bot_skills_every_second),
            ) { if (able) Toggle(chosen == null) }
        }
        if (chosen == null) return@SettingsGroup
        val rows = choiceRows(chosen, names)
        val described = skills.associate { it.name to it.description }
        fun skillRow(name: String, on: Boolean, second: String?) = row {
            SettingsRow(
                name,
                Modifier.switchable(able, on) { switches.one(name, it, names) },
                second = second ?: stringResource(R.string.bot_not_on, machine.name),
                secondLines = 2,
            ) { if (able) Toggle(on) }
        }
        for (name in rows.chosen) skillRow(name, on = true, described[name])
        for (name in rows.missing) skillRow(name, on = true, null)
        // Without switches, only what it may follow is listed.
        if (!able || rows.others.isEmpty()) return@SettingsGroup
        row { OthersLabel() }
        for (name in rows.others) skillRow(name, on = false, described[name])
    }
}

/**
 * The connectors the bot may use, each with a switch, then any chosen that
 * the machine no longer has, and the rest of the catalogue under Others.
 * One not added on the machine offers Add, which also lets the bot use it.
 * With every connector allowed there is one switch; turned off, the bot
 * keeps those the machine has now, listed. A switch moves when flipped and
 * goes back if the hub refuses.
 */
@Composable
private fun MayTouch(
    hubs: HubRepository,
    machine: MachineState,
    bot: Bot,
    list: List<Connector>,
    commands: Commands,
    askAgain: () -> Unit,
    onConnector: (name: String) -> Unit,
) {
    val key = BotKey(machine.id, bot.name)
    val able = machine.controllable
    val present = list.filter { it.custom || it.state != ConnectorState.NOT_ADDED }
    val names = present.map { it.name }
    val switches = rememberPageSwitches(hubs, key, bot, Bot::connectors, commands) {
        hubs.setBotConnectors(key, it)
        askAgain()
    }

    SettingsGroup(stringResource(R.string.bot_may_touch)) {
        val allowed = switches.shown
        if (allowed == null) {
            row {
                SettingsRow(
                    stringResource(R.string.bot_touch_everything),
                    Modifier.switchable(able, true) { switches.every(it, names) },
                    second = present.joinToString(", ") { it.title }.ifEmpty { stringResource(R.string.bot_touch_none, machine.name) },
                ) { if (able) Toggle(true) }
            }
            return@SettingsGroup
        }
        @Composable
        fun ConnectorRow(connector: Connector, on: Boolean) {
            val added = connector.custom || connector.state != ConnectorState.NOT_ADDED
            SettingsRow(
                connector.title,
                if (added) Modifier.switchable(able, on) { switches.one(connector.name, it, names) } else Modifier,
                second = if (added) connector.standing(machine.name) else connector.description,
                secondLines = 1,
            ) {
                when {
                    !able -> {}
                    added -> Toggle(on)
                    else -> PillButton(
                        stringResource(R.string.connector_add),
                        onClick = {
                            switches.one(connector.name, true, names)
                            onConnector(connector.name)
                        },
                        small = true,
                    )
                }
            }
        }
        val catalogue = list.associateBy { it.name }
        val rows = choiceRows(allowed, list.map { it.name })
        for (name in rows.chosen) row { ConnectorRow(catalogue.getValue(name), on = true) }
        for (name in rows.missing) {
            row {
                SettingsRow(
                    name,
                    Modifier.switchable(able, true) { switches.one(name, it, names) },
                    second = stringResource(R.string.bot_not_on, machine.name),
                    secondLines = 1,
                ) { if (able) Toggle(true) }
            }
        }
        row {
            SettingsRow(
                stringResource(R.string.bot_touch_everything),
                Modifier.switchable(able, false) { switches.every(it, names) },
            ) { if (able) Toggle(false) }
        }
        if (rows.others.isNotEmpty()) {
            row { OthersLabel() }
            for (name in rows.others) row { ConnectorRow(catalogue.getValue(name), on = false) }
        }
    }
}
