package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenu
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import uniffi.mphant_ffi.EngineChoice
import uniffi.mphant_ffi.Status

/** Identifiers, model names and paths are typed as they are, not as prose. */
private val literal = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false)

/**
 * Defines a bot on [machine], or changes the one called [editing]. The hub
 * checks the fields; what it refuses, it explains.
 */
@OptIn(ExperimentalMaterial3Api::class)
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

    Scaffold(
        modifier = Modifier.imePadding(),
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        if (editing == null) {
                            stringResource(R.string.new_bot_on, machine.name)
                        } else {
                            stringResource(R.string.edit_bot, bot?.title ?: editing)
                        },
                    )
                },
                navigationIcon = { BackButton(onBack) },
            )
        },
        snackbarHost = { SnackbarHost(commands.refusals) },
    ) { padding ->
        Column(
            Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            OutlinedTextField(
                value = title,
                onValueChange = { title = it },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.bot_title)) },
                supportingText = { Text(stringResource(R.string.bot_title_hint)) },
                singleLine = true,
            )
            if (editing == null) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(stringResource(R.string.bot_name)) },
                    supportingText = { Text(stringResource(R.string.identifier_hint)) },
                    keyboardOptions = literal,
                    singleLine = true,
                )
            }
            EngineField(
                engine,
                engines.orEmpty(),
                machine.name,
                expanded = enginesShown,
                onExpanded = { enginesShown = it },
                onChoose = { engine = it },
            )
            if (provider) {
                OutlinedTextField(
                    value = model,
                    onValueChange = { model = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(stringResource(R.string.bot_model)) },
                    supportingText = { Text(stringResource(R.string.bot_model_hint)) },
                    keyboardOptions = literal,
                    singleLine = true,
                )
            }
            if (needsKey) {
                OutlinedSecureTextField(
                    state = apiKey,
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(stringResource(R.string.bot_api_key)) },
                    supportingText = { Text(stringResource(R.string.bot_api_key_hint, machine.name)) },
                )
            }
            OutlinedTextField(
                value = cwd,
                onValueChange = { cwd = it },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.bot_cwd)) },
                supportingText = { Text(stringResource(R.string.bot_cwd_hint)) },
                keyboardOptions = literal,
                singleLine = true,
            )
            OutlinedTextField(
                value = instructions.orEmpty(),
                onValueChange = { instructions = it },
                modifier = Modifier.fillMaxWidth(),
                enabled = instructions != null,
                label = { Text(stringResource(R.string.bot_instructions)) },
                supportingText = { Text(stringResource(R.string.bot_instructions_hint)) },
                minLines = 5,
            )
            if (machine.readOnly) ReadOnlyLine()
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                val text = instructions
                Button(
                    onClick = {
                        commands.send {
                            val secret = apiKey.text.toString().trim()
                            if (needsKey && secret.isNotEmpty()) {
                                hubs.setSecret(machine.id, engine, secret)
                                apiKey.clearText()
                            }
                            val key = BotKey(machine.id, editing ?: name.trim())
                            val chosenModel = model.trim().takeIf { provider && it.isNotEmpty() }
                            val chosenCwd = cwd.trim().ifEmpty { null }
                            if (editing == null) {
                                hubs.createBot(key, title.trim(), engine, chosenModel, chosenCwd, text.orEmpty())
                            } else {
                                hubs.editBot(key, title.trim(), engine, chosenModel, chosenCwd, text.orEmpty())
                            }
                            onDone()
                        }
                    },
                    enabled = machine.controllable && !commands.busy && text != null &&
                        title.isNotBlank() && engine.isNotEmpty() && (editing != null || name.isNotBlank()) &&
                        (!provider || model.isNotBlank()),
                ) {
                    Text(stringResource(if (editing == null) R.string.create else R.string.save))
                }
            }
        }
    }
}

/**
 * Picks what answers for the bot from what the hub offers. An engine that
 * cannot answer yet may still be chosen; the field says what it lacks.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun EngineField(
    engine: String,
    engines: List<EngineChoice>,
    machine: String,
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
    ExposedDropdownMenuBox(expanded = expanded, onExpandedChange = onExpanded) {
        OutlinedTextField(
            value = engine,
            onValueChange = {},
            modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
            readOnly = true,
            label = { Text(stringResource(R.string.bot_engine)) },
            supportingText = { Text(chosen?.let { lacking(it) } ?: stringResource(R.string.bot_engine_hint)) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded) },
            singleLine = true,
        )
        ExposedDropdownMenu(expanded = expanded, onDismissRequest = { onExpanded(false) }) {
            for ((group, provider) in listOf(R.string.engines_harnesses to false, R.string.engines_providers to true)) {
                Text(
                    stringResource(group),
                    Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                for (choice in engines.filter { it.provider == provider }) {
                    val lacking = lacking(choice)
                    DropdownMenuItem(
                        text = {
                            Column {
                                Text(choice.name)
                                if (lacking != null) {
                                    Text(
                                        lacking,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                            }
                        },
                        onClick = {
                            onChoose(choice.name)
                            onExpanded(false)
                        },
                        contentPadding = ExposedDropdownMenuDefaults.ItemContentPadding,
                    )
                }
            }
        }
    }
}
