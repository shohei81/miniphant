package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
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
import androidx.compose.ui.text.input.KeyboardCapitalization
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

    Page(
        top = { DetailBar(stringResource(R.string.voice_on, machine.name), onBack) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        Form(padding) {
            FormText(stringResource(R.string.voice_intro))
            if (loaded && saved == null) FormText(stringResource(R.string.voice_none))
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
                Field(
                    value = model,
                    onValueChange = { model = it },
                    label = stringResource(R.string.bot_model),
                    hint = known?.let { stringResource(R.string.voice_model_hint, it.model) },
                    readOnly = custom,
                    keyboardOptions = literal,
                )
                Field(
                    value = voice,
                    onValueChange = { voice = it },
                    label = stringResource(R.string.voice_voice),
                    hint = known?.let { stringResource(R.string.voice_voice_hint, it.voice) },
                    readOnly = custom,
                    keyboardOptions = literal,
                )
            }
            if (known != null && needsKey) {
                SecretField(
                    state = apiKey,
                    label = stringResource(R.string.bot_api_key),
                    hint = stringResource(R.string.bot_api_key_hint, machine.name),
                )
            }

            if (machine.readOnly) FormText(stringResource(R.string.read_only))
            Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                // Turning off is asked about once more; only there is it red.
                PillButton(
                    stringResource(R.string.voice_turn_off),
                    onClick = { turningOff = true },
                    Modifier.weight(1f),
                    enabled = machine.controllable && saved != null && !commands.busy,
                )
                PillButton(
                    stringResource(R.string.save),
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
                    Modifier.weight(1f),
                    kind = ButtonKind.Primary,
                    // Without its key a provider only makes calls that are refused.
                    enabled = machine.controllable && loaded && known != null && changed &&
                        form.model.isNotEmpty() && form.voice.isNotEmpty() &&
                        (!needsKey || apiKey.text.isNotBlank()) && !commands.busy,
                )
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
@Composable
private fun ProviderField(engine: String, custom: Boolean, enabled: Boolean, onChoose: (VoiceProvider) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Labelled(
        stringResource(R.string.voice_provider),
        hint = if (custom) stringResource(R.string.voice_custom_hint) else null,
    ) {
        Select(
            text = when {
                engine.isEmpty() -> stringResource(R.string.voice_provider_none)
                custom -> stringResource(R.string.voice_custom, engine)
                else -> engine
            },
            expanded = expanded,
            onExpanded = { expanded = it },
            wide = true,
            enabled = enabled,
        ) {
            for (provider in voiceProviders) {
                MenuItem(
                    provider.engine,
                    onClick = {
                        onChoose(provider)
                        expanded = false
                    },
                )
            }
        }
    }
}
