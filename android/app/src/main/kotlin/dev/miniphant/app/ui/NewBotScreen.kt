package dev.miniphant.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.NameProblem
import dev.miniphant.app.R
import dev.miniphant.app.botName
import dev.miniphant.app.describeStatus
import dev.miniphant.app.nameProblem
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.mphant_ffi.BotRole
import uniffi.mphant_ffi.ConnectorState
import uniffi.mphant_ffi.EngineChoice
import uniffi.mphant_ffi.Status

/** The role whose instructions take the user's own words: "No starting point" in the list. */
private const val OWN_WORDS_ROLE = "assistant"

/** How long the new bot may take to show in the machine's list before its chat opens anyway. */
private const val LISTED_WAIT_MILLIS = 5_000L

private enum class Step { Name, Role, Connect, ByItself }

/**
 * A new bot on [machine]: its name and, optionally, what it should be like,
 * then a role to start from if any, the role's connectors, the routines it
 * does by itself, and then its chat on the first thing it does. The hub
 * chooses what answers; only where nothing can answer yet is that asked.
 * [onBlank] leads to the form for a bot written from nothing.
 */
@Composable
fun NewBotScreen(
    hubs: HubRepository,
    machine: MachineState?,
    onConnector: (name: String) -> Unit,
    onBlank: () -> Unit,
    onCreated: (BotKey) -> Unit,
    onBack: () -> Unit,
) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    val connected = machine.status is Status.Connected
    var step by rememberSaveable { mutableStateOf(Step.Name) }
    var roleName by rememberSaveable { mutableStateOf<String?>(null) }
    var botTitle by rememberSaveable { mutableStateOf("") }
    // What the user said it should be like, in their own words.
    var about by rememberSaveable { mutableStateOf("") }
    // The role's routines switched off, comma-separated so that it saves as it is.
    var off by rememberSaveable { mutableStateOf("") }
    var engine by rememberSaveable { mutableStateOf<String?>(null) }
    var enginesShown by remember { mutableStateOf(false) }
    var created by rememberSaveable { mutableStateOf<String?>(null) }
    var notes by rememberSaveable { mutableStateOf("") }

    // Null until the hub answers; empty from a hub that has no roles to offer.
    var roles by remember { mutableStateOf<List<BotRole>?>(null) }
    LaunchedEffect(machine.id, connected) {
        if (connected && roles == null) roles = commands.ask { hubs.roles(machine.id) } ?: emptyList()
    }
    var engines by remember { mutableStateOf<List<EngineChoice>?>(null) }
    LaunchedEffect(machine.id, connected, step, enginesShown) {
        if (connected && step == Step.ByItself) commands.ask { hubs.engines(machine.id) }?.let { engines = it }
    }
    val role = roles?.find { it.name == roleName }

    fun previous() {
        step = when (step) {
            Step.Name -> return onBack()
            Step.Role -> Step.Name
            Step.Connect -> Step.Role
            Step.ByItself -> if (role?.connectors.isNullOrEmpty()) Step.Role else Step.Connect
        }
    }
    fun connectOrOn(chosen: BotRole) {
        step = if (chosen.connectors.isEmpty()) Step.ByItself else Step.Connect
    }
    BackHandler(enabled = step != Step.Name && created == null, onBack = ::previous)

    // The chat opens once the machine lists the bot, which it does right after answering.
    val current by rememberUpdatedState(machine)
    created?.let { name ->
        LaunchedEffect(name, notes) {
            if (notes.isEmpty()) {
                withTimeoutOrNull(LISTED_WAIT_MILLIS) {
                    snapshotFlow { current.bots.orEmpty().any { it.name == name } }.first { it }
                }
                onCreated(BotKey(machine.id, name))
            }
        }
    }

    val named = botTitle.trim()
    val title = when (step) {
        Step.Name -> stringResource(R.string.new_bot_name)
        Step.Role -> stringResource(R.string.new_bot_role)
        Step.Connect -> stringResource(R.string.new_bot_works_with, named)
        Step.ByItself -> stringResource(R.string.new_bot_by_itself)
    }
    Page(
        top = { DetailBar(title, ::previous, second = machine.name.takeIf { step == Step.Name }) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        val list = roles
        when {
            step == Step.Name -> Form(padding) {
                val problem = nameProblem(botTitle, machine.bots.orEmpty().map { it.name })
                Field(
                    value = botTitle,
                    onValueChange = { botTitle = it },
                    label = stringResource(R.string.new_bot_name_field),
                    placeholder = "Pal",
                )
                // Said once there is a name to say it about.
                if (problem is NameProblem.Taken) {
                    FormText(stringResource(R.string.new_bot_name_taken, problem.name), problem = true)
                }
                Field(
                    value = about,
                    onValueChange = { about = it },
                    label = stringResource(R.string.new_bot_like),
                )
                PillButton(
                    stringResource(R.string.continue_),
                    onClick = { step = Step.Role },
                    Modifier.fillMaxWidth(),
                    kind = ButtonKind.Primary,
                    enabled = problem == null,
                )
            }
            list == null && !connected -> Problem(machine.describeStatus(LocalResources.current), Modifier.padding(padding))
            list == null -> Loading(stringResource(R.string.notes_loading), Modifier.padding(padding))
            step == Step.Role -> LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
                item { Note(stringResource(R.string.new_bot_role_hint, named)) }
                if (list.isEmpty()) item { Note(stringResource(R.string.new_bot_no_roles, machine.name)) }
                items(list.filter { it.name != OWN_WORDS_ROLE }, key = { it.name }) { offered ->
                    ListRow(offered.title, offered.summary, onClick = {
                        roleName = offered.name
                        connectOrOn(offered)
                    })
                }
                list.find { it.name == OWN_WORDS_ROLE }?.let { own ->
                    item {
                        ListRow(
                            stringResource(R.string.new_bot_no_role),
                            stringResource(R.string.new_bot_no_role_second),
                            onClick = {
                                roleName = OWN_WORDS_ROLE
                                connectOrOn(own)
                            },
                        )
                    }
                }
                item { ListRow(stringResource(R.string.new_bot_blank), stringResource(R.string.new_bot_blank_second), onClick = onBlank) }
            }
            role == null -> Loading(stringResource(R.string.notes_loading), Modifier.padding(padding))
            step == Step.Connect -> Connect(hubs, machine, role, commands, onConnector, padding) { step = Step.ByItself }
            else -> Form(padding) {
                val offList = off.split(',').filter { it.isNotEmpty() }
                if (role.routines.isEmpty()) {
                    FormText(stringResource(R.string.new_bot_by_itself_none))
                } else {
                    SettingsGroup(label = null) {
                        for (routine in role.routines) {
                            val on = routine.name !in offList
                            row {
                                SettingsRow(
                                    routine.readableSchedule(),
                                    Modifier.toggleable(on, role = Role.Switch, onValueChange = {
                                        off = (if (it) offList - routine.name else offList + routine.name).joinToString(",")
                                    }),
                                    second = routine.what,
                                ) { Toggle(on) }
                            }
                        }
                    }
                }
                // Only where nothing on the machine can answer does the first run show engines.
                val noneReady = engines?.none { it.ready } == true
                if (noneReady) {
                    EngineSelect(
                        engine,
                        engines.orEmpty(),
                        machine.name,
                        label = stringResource(R.string.new_bot_choose_engine),
                        hint = stringResource(R.string.new_bot_choose_engine_hint, machine.name),
                        expanded = enginesShown,
                        onExpanded = { enginesShown = it },
                        onChoose = { engine = it },
                    )
                }
                if (machine.readOnly) FormText(stringResource(R.string.read_only))
                PillButton(
                    stringResource(R.string.start),
                    onClick = {
                        commands.send {
                            val bot = hubs.createBotFromRole(
                                machine.id,
                                role.name,
                                name = botName(named),
                                title = named,
                                engine = engine.takeIf { noneReady },
                                about = about.trim().ifEmpty { null },
                                routines = role.routines.map { it.name } - offList.toSet(),
                                start = true,
                            )
                            notes = bot.notes.joinToString(" ")
                            created = bot.bot
                        }
                    },
                    Modifier.fillMaxWidth(),
                    kind = ButtonKind.Primary,
                    enabled = machine.controllable && !commands.busy && created == null && engines != null &&
                        (!noneReady || engine != null),
                )
                if (commands.busy || created != null) Loading(stringResource(R.string.new_bot_starting), rail = Theme.space.x4)
            }
        }
    }

    created?.takeIf { notes.isNotEmpty() }?.let {
        Sheet(
            title = named,
            onDismiss = { notes = "" },
            text = notes,
            buttons = {
                PillButton(stringResource(R.string.ok), onClick = { notes = "" }, Modifier.weight(1f), kind = ButtonKind.Primary)
            },
        )
    }
}

/**
 * The role's connectors with where each stands on the machine. One not yet
 * there opens its own page, where it is added and signed in to; coming
 * back, the list is asked again.
 */
@Composable
private fun Connect(
    hubs: HubRepository,
    machine: MachineState,
    role: BotRole,
    commands: Commands,
    onConnector: (name: String) -> Unit,
    padding: PaddingValues,
    onContinue: () -> Unit,
) {
    val (connectors) = rememberConnectors(hubs, machine, commands)
    Form(padding) {
        val list = connectors
        if (list == null) {
            Loading(stringResource(R.string.notes_loading), rail = Theme.space.x4)
        } else {
            SettingsGroup(label = null) {
                for (connector in role.connectors.mapNotNull { name -> list.find { it.name == name } }) {
                    row {
                        val ready = connector.state == ConnectorState.READY || connector.custom
                        SettingsRow(
                            connector.title,
                            second = if (ready) connector.description else connector.standing(machine.name).takeIf {
                                connector.state != ConnectorState.NOT_ADDED
                            } ?: connector.description,
                        ) {
                            when {
                                connector.state == ConnectorState.NOT_ADDED -> if (machine.controllable) {
                                    PillButton(stringResource(R.string.connector_add), onClick = { onConnector(connector.name) }, small = true)
                                }
                                connector.state == ConnectorState.NEEDS_SIGN_IN || connector.state == ConnectorState.FAILING ->
                                    PillButton(stringResource(R.string.open), onClick = { onConnector(connector.name) }, small = true)
                                else -> Text(stringResource(R.string.added), style = Theme.type.second, color = Theme.colors.secondary)
                            }
                        }
                    }
                }
            }
        }
        FormText(stringResource(R.string.new_bot_connect_hint))
        Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            PillButton(stringResource(R.string.skip), onContinue, Modifier.weight(1f), kind = ButtonKind.Plain)
            PillButton(stringResource(R.string.continue_), onContinue, Modifier.weight(1f), kind = ButtonKind.Primary)
        }
    }
}
