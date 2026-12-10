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
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import uniffi.mphant_ffi.EngineChoice
import uniffi.mphant_ffi.Status
import uniffi.mphant_ffi.VoiceSettings

/** A provider with a speech-to-speech model the hub knows by name, and what to start its fields with. */
private class VoiceProvider(val engine: String, val model: String, val voice: String)

private val voiceProviders = listOf(
    VoiceProvider("xai", model = "grok-voice-latest", voice = "eve"),
    VoiceProvider("openai", model = "gpt-realtime-2.1", voice = "marin"),
)

/** Model and voice names are typed as they are, not as prose. */
private val literal = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false)

/**
 * Which speech-to-speech model [machine]'s bots are called with. A provider
 * set up by hand on the machine is shown but not edited here: it has
 * settings this screen does not know, and saving would lose them.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun VoiceScreen(hubs: HubRepository, machine: MachineState?, onBack: () -> Unit) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    val connected = machine.status is Status.Connected

    var engines by remember { mutableStateOf(emptyList<EngineChoice>()) }
    // What the machine has now. The form starts from it once and is the user's from then on.
    var saved by remember { mutableStateOf<VoiceSettings?>(null) }
    var loaded by remember { mutableStateOf(false) }
    var seeded by rememberSaveable { mutableStateOf(false) }
    var engine by rememberSaveable { mutableStateOf("") }
    var model by rememberSaveable { mutableStateOf("") }
    var voice by rememberSaveable { mutableStateOf("") }
    // A key goes to the machine's vault and nowhere else, so it is not saved with the activity either.
    val apiKey = remember { TextFieldState() }
    var turningOff by rememberSaveable { mutableStateOf(false) }

    LaunchedEffect(machine.id, connected) {
        if (!connected) return@LaunchedEffect
        commands.ask { hubs.engines(machine.id) }?.let { engines = it }
        commands.ask { Loaded(hubs.voice(machine.id)) }?.let { now ->
            saved = now.voice
            loaded = true
            if (!seeded) {
                engine = now.voice?.engine.orEmpty()
                model = now.voice?.model.orEmpty()
                voice = now.voice?.voice.orEmpty()
                seeded = true
            }
        }
    }

    val known = voiceProviders.find { it.engine == engine }
    // Neither of the providers offered here: somebody wrote it into the machine's voice.toml.
    val custom = engine.isNotEmpty() && known == null
    val needsKey = engines.find { it.name == engine }?.ready == false
    val form = VoiceSettings(engine, model.trim(), voice.trim())
    val changed = form != saved || apiKey.text.isNotEmpty()

    Scaffold(
        modifier = Modifier.imePadding(),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.voice_on, machine.name)) },
                navigationIcon = { BackButton(onBack) },
            )
        },
        snackbarHost = { SnackbarHost(commands.refusals) },
    ) { padding ->
        Column(
            Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                stringResource(R.string.voice_intro),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (loaded && saved == null) {
                Text(
                    stringResource(R.string.voice_none),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.error,
                )
            }
            ProviderField(
                engine,
                custom,
                enabled = loaded,
                onChoose = { chosen ->
                    // The fields follow the provider while they hold nothing of the user's own.
                    val defaults = voiceProviders.map { it.model }
                    if (model.isBlank() || custom || model in defaults) model = chosen.model
                    if (voice.isBlank() || custom || voiceProviders.any { it.voice == voice }) voice = chosen.voice
                    engine = chosen.engine
                    apiKey.clearText()
                },
            )
            if (engine.isNotEmpty()) {
                OutlinedTextField(
                    value = model,
                    onValueChange = { model = it },
                    modifier = Modifier.fillMaxWidth(),
                    readOnly = custom,
                    label = { Text(stringResource(R.string.bot_model)) },
                    supportingText = known?.let { { Text(stringResource(R.string.voice_model_hint, it.model)) } },
                    keyboardOptions = literal,
                    singleLine = true,
                )
                OutlinedTextField(
                    value = voice,
                    onValueChange = { voice = it },
                    modifier = Modifier.fillMaxWidth(),
                    readOnly = custom,
                    label = { Text(stringResource(R.string.voice_voice)) },
                    supportingText = known?.let { { Text(stringResource(R.string.voice_voice_hint, it.voice)) } },
                    keyboardOptions = literal,
                    singleLine = true,
                )
            }
            if (known != null && needsKey) {
                OutlinedSecureTextField(
                    state = apiKey,
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(stringResource(R.string.bot_api_key)) },
                    supportingText = { Text(stringResource(R.string.bot_api_key_hint, machine.name)) },
                )
            }

            if (machine.readOnly) ReadOnlyLine()
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(
                    onClick = { turningOff = true },
                    enabled = machine.controllable && saved != null && !commands.busy,
                ) {
                    Text(stringResource(R.string.voice_turn_off))
                }
                Button(
                    onClick = {
                        commands.send {
                            val secret = apiKey.text.toString().trim()
                            if (needsKey && secret.isNotEmpty()) {
                                hubs.setSecret(machine.id, engine, secret)
                                apiKey.clearText()
                            }
                            hubs.setVoice(machine.id, form)
                            saved = form
                            // A key just stored makes its provider ready.
                            engines = hubs.engines(machine.id)
                        }
                    },
                    // Without its key a provider only makes calls that are refused.
                    enabled = machine.controllable && loaded && known != null && changed &&
                        form.model.isNotEmpty() && form.voice.isNotEmpty() &&
                        (!needsKey || apiKey.text.isNotBlank()) && !commands.busy,
                ) {
                    Text(stringResource(R.string.save))
                }
            }
        }
    }

    if (turningOff) {
        val body = stringResource(R.string.voice_turn_off_body, machine.name)
        val lost = stringResource(R.string.voice_turn_off_custom)
        val byHand = saved?.let { now -> voiceProviders.none { it.engine == now.engine } } == true
        ConfirmDialog(
            title = stringResource(R.string.voice_turn_off_title),
            text = if (byHand) "$body $lost" else body,
            confirm = stringResource(R.string.voice_turn_off),
            onConfirm = {
                turningOff = false
                commands.send {
                    hubs.setVoice(machine.id, null)
                    saved = null
                    engine = ""
                    model = ""
                    voice = ""
                    apiKey.clearText()
                }
            },
            onDismiss = { turningOff = false },
        )
    }
}

/** The machine's answer about its voice, where "none" is an answer and not the lack of one. */
private class Loaded(val voice: VoiceSettings?)

/** Chooses one of the providers known by name. One set up by hand shows as chosen until another is picked. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ProviderField(engine: String, custom: Boolean, enabled: Boolean, onChoose: (VoiceProvider) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = expanded, onExpandedChange = { if (enabled) expanded = it }) {
        OutlinedTextField(
            value = when {
                engine.isEmpty() -> stringResource(R.string.voice_provider_none)
                custom -> stringResource(R.string.voice_custom, engine)
                else -> engine
            },
            onValueChange = {},
            modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
            enabled = enabled,
            readOnly = true,
            label = { Text(stringResource(R.string.voice_provider)) },
            supportingText = if (custom) {
                { Text(stringResource(R.string.voice_custom_hint)) }
            } else {
                null
            },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded) },
            singleLine = true,
        )
        ExposedDropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            for (provider in voiceProviders) {
                DropdownMenuItem(
                    text = { Text(provider.engine) },
                    onClick = {
                        onChoose(provider)
                        expanded = false
                    },
                    contentPadding = ExposedDropdownMenuDefaults.ItemContentPadding,
                )
            }
        }
    }
}
