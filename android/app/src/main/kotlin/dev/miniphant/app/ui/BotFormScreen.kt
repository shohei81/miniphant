package dev.miniphant.app.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardCapitalization
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import uniffi.mphant_ffi.Connector
import uniffi.mphant_ffi.ConnectorState
import uniffi.mphant_ffi.EngineChoice
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Status

/** Identifiers, model names and paths are typed as they are, not as prose. */
private val literal = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false)

/**
 * Defines a bot on [machine], or changes the one called [editing]. The hub
 * checks the fields; what it refuses, it explains.
 */
@Composable
fun BotFormScreen(
    hubs: HubRepository,
    machine: MachineState?,
    editing: String?,
    onDone: () -> Unit,
    onBack: () -> Unit,
) {
    val bot = machine?.bots?.find { it.name == editing }
    if (machine == null || (editing != null && bot == null && machine.bots != null)) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    val connected = machine.status is Status.Connected

    // Seeded from the bot once the hub has listed it; typing must not be
    // overwritten when the list arrives again.
    var title by rememberSaveable(bot != null) { mutableStateOf(bot?.title.orEmpty()) }
    var name by rememberSaveable { mutableStateOf("") }
    var engine by rememberSaveable(bot != null) { mutableStateOf(bot?.engine.orEmpty()) }
    var model by rememberSaveable(bot != null) { mutableStateOf(bot?.model.orEmpty()) }
    var cwd by rememberSaveable(bot != null) { mutableStateOf(bot?.cwd.orEmpty()) }
    // Null until the bot's own are fetched: saving before that would replace them with nothing.
    var instructions by rememberSaveable { mutableStateOf(if (editing == null) "" else null) }
    // A key goes to the hub's vault and nowhere else, so it is not saved with the activity either.
    val apiKey = remember { TextFieldState() }

    // What the bot may use: every connector, or those named, comma-separated so it saves as it is.
    var everyConnector by rememberSaveable(bot != null) { mutableStateOf(bot?.connectors == null) }
    var chosen by rememberSaveable(bot != null) { mutableStateOf(bot?.connectors.orEmpty().joinToString(",")) }
    val chosenConnectors = chosen.split(',').filter { it.isNotEmpty() }
    // Null where the hub has no connectors to offer, e.g. one before protocol 3.
    var connectors by remember { mutableStateOf<List<Connector>?>(null) }
    LaunchedEffect(machine.id, connected) {
        if (connected) {
            connectors = try {
                hubs.connectors(machine.id).filter { it.custom || it.state != ConnectorState.NOT_ADDED }
            } catch (_: HubException) {
                null
            }
        }
    }

    var engines by remember { mutableStateOf<List<EngineChoice>?>(null) }
    var enginesShown by remember { mutableStateOf(false) }
    // Asked again whenever the list opens: installing a harness or storing a
    // key on the machine changes which engines are ready.
    LaunchedEffect(machine.id, connected, enginesShown) {
        if (connected) commands.ask { hubs.engines(machine.id) }?.let { engines = it }
    }
    LaunchedEffect(machine.id, editing, connected) {
        if (editing != null && instructions == null && connected) {
            instructions = commands.ask { hubs.instructions(BotKey(machine.id, editing)) }
        }
    }

    val choice = engines?.find { it.name == engine }
    // An engine the hub does not list was set up by hand in bot.toml; it has a model if it is a provider.
    val provider = choice?.provider ?: model.isNotEmpty()
    val needsKey = choice?.provider == true && !choice.ready

    Page(
        top = {
            DetailBar(
                if (editing == null) {
                    stringResource(R.string.new_bot_on, machine.name)
                } else {
                    stringResource(R.string.edit_bot, bot?.title ?: editing)
                },
                onBack,
            )
        },
        commands = commands,
        keyboard = true,
    ) { padding ->
        Form(padding) {
            Field(
                value = title,
                onValueChange = { title = it },
                label = stringResource(R.string.bot_title),
                hint = stringResource(R.string.bot_title_hint),
            )
            if (editing == null) {
                Field(
                    value = name,
                    onValueChange = { name = it },
                    label = stringResource(R.string.bot_name),
                    hint = stringResource(R.string.identifier_hint),
                    keyboardOptions = literal,
                )
            }
            EngineSelect(
                engine,
                engines.orEmpty(),
                machine.name,
                label = stringResource(R.string.bot_engine),
                hint = null,
                expanded = enginesShown,
                onExpanded = { enginesShown = it },
                onChoose = { engine = it },
            )
            if (provider) {
                Field(
                    value = model,
                    onValueChange = { model = it },
                    label = stringResource(R.string.bot_model),
                    hint = stringResource(R.string.bot_model_hint),
                    keyboardOptions = literal,
                )
            }
            if (needsKey) {
                SecretField(
                    state = apiKey,
                    label = stringResource(R.string.bot_api_key),
                    hint = stringResource(R.string.bot_api_key_hint, machine.name),
                )
            }
            Field(
                value = cwd,
                onValueChange = { cwd = it },
                label = stringResource(R.string.bot_cwd),
                hint = stringResource(R.string.bot_cwd_hint),
                keyboardOptions = literal,
            )
            Field(
                value = instructions.orEmpty(),
                onValueChange = { instructions = it },
                label = stringResource(R.string.bot_instructions),
                hint = stringResource(R.string.bot_instructions_hint),
                enabled = instructions != null,
                singleLine = false,
                minLines = 5,
            )
            connectors?.let { offered ->
                ConnectorsField(
                    offered,
                    machine.name,
                    every = everyConnector,
                    chosen = chosenConnectors,
                    onEvery = { everyConnector = it },
                    onChoose = { name, on -> chosen = (if (on) chosenConnectors + name else chosenConnectors - name).joinToString(",") },
                )
            }
            if (machine.readOnly) FormText(stringResource(R.string.read_only))
            val text = instructions
            PillButton(
                stringResource(if (editing == null) R.string.create else R.string.save),
                onClick = {
                    commands.send {
                        val secret = apiKey.text.toString().trim()
                        if (needsKey && secret.isNotEmpty()) {
                            hubs.setSecret(machine.id, engine, secret)
                            apiKey.clearText()
                        }
                        val chosenModel = model.trim().takeIf { provider && it.isNotEmpty() }
                        val chosenCwd = cwd.trim().ifEmpty { null }
                        val key = if (editing == null) {
                            hubs.createBot(machine.id, name.trim(), title.trim(), engine, chosenModel, chosenCwd, text.orEmpty())
                        } else {
                            BotKey(machine.id, editing).also {
                                hubs.editBot(it, title.trim(), engine, chosenModel, chosenCwd, text.orEmpty())
                            }
                        }
                        // Only where the hub offers the choice, and only a change.
                        val choice = if (everyConnector) null else chosenConnectors
                        if (connectors != null && choice != (if (editing == null) null else bot?.connectors)) {
                            hubs.setBotConnectors(key, choice)
                        }
                        onDone()
                    }
                },
                Modifier.fillMaxWidth(),
                kind = ButtonKind.Primary,
                enabled = machine.controllable && !commands.busy && text != null &&
                    title.isNotBlank() && engine.isNotEmpty() && (editing != null || name.isNotBlank()) &&
                    (!provider || model.isNotBlank()),
            )
        }
    }
}

/**
 * Picks what answers for the bot from what the hub offers. An engine that
 * cannot answer yet may still be chosen; the field says what it lacks.
 */
@Composable
internal fun EngineSelect(
    engine: String?,
    engines: List<EngineChoice>,
    machine: String,
    label: String,
    hint: String?,
    expanded: Boolean,
    onExpanded: (Boolean) -> Unit,
    onChoose: (String) -> Unit,
) {
    @Composable
    fun lacking(choice: EngineChoice): String? =
        when {
            choice.ready -> null
            choice.provider -> stringResource(R.string.engine_needs_key)
            else -> stringResource(R.string.engine_not_installed, machine)
        }

    val chosen = engines.find { it.name == engine }
    Labelled(
        label,
        hint = chosen?.let { lacking(it) } ?: hint ?: stringResource(R.string.bot_engine_hint),
    ) {
        Select(engine.orEmpty(), expanded = expanded, onExpanded = onExpanded, wide = true) {
            for ((group, provider) in listOf(R.string.engines_harnesses to false, R.string.engines_providers to true)) {
                MenuLabel(stringResource(group))
                for (choice in engines.filter { it.provider == provider }) {
                    MenuItem(
                        choice.name,
                        onClick = {
                            onChoose(choice.name)
                            onExpanded(false)
                        },
                        second = lacking(choice),
                    )
                }
            }
        }
    }
}

/**
 * What the bot may use of the connectors the machine has: every one, also
 * those added later, or the ones switched on.
 */
@Composable
private fun ConnectorsField(
    offered: List<Connector>,
    machine: String,
    every: Boolean,
    chosen: List<String>,
    onEvery: (Boolean) -> Unit,
    onChoose: (name: String, on: Boolean) -> Unit,
) {
    Labelled(stringResource(R.string.bot_connectors), hint = stringResource(R.string.bot_connectors_hint, machine)) {
        if (offered.isEmpty()) {
            FormText(stringResource(R.string.bot_connectors_none, machine))
            return@Labelled
        }
        SettingsGroup(label = null) {
            row {
                SettingsRow(
                    stringResource(R.string.bot_connectors_all),
                    Modifier.toggleable(every, role = Role.Switch, onValueChange = onEvery),
                    second = stringResource(R.string.bot_connectors_all_hint),
                ) { Toggle(every) }
            }
            if (!every) {
                for (connector in offered) {
                    val on = connector.name in chosen
                    row {
                        SettingsRow(
                            connector.title,
                            Modifier.toggleable(on, role = Role.Switch, onValueChange = { onChoose(connector.name, it) }),
                        ) { Toggle(on) }
                    }
                }
            }
        }
    }
}
