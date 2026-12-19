package dev.miniphant.app.ui

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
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
import uniffi.mphant_ffi.EngineChoice
import uniffi.mphant_ffi.Status

/** How long the imported bot may take to show in the machine's list before its chat opens anyway. */
private const val LISTED_WAIT_MILLIS = 5_000L

private val ARCHIVE_TYPES = arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")

private val botNamePattern = Regex("^[a-z0-9][a-z0-9-]{0,31}$")

private enum class ImportTab { Connect, Archive }

/** What people call each engine the hub lists. */
private fun engineTitle(name: String): String = when (name) {
    "claude" -> "Claude Code"
    "codex" -> "Codex"
    "opencode" -> "OpenCode"
    "grok" -> "Grok Build"
    "gemini" -> "Gemini CLI"
    "hermes" -> "Hermes"
    "kimi" -> "Kimi"
    "omp" -> "omp"
    "openai-agents" -> "OpenAI Agents"
    "openai" -> "OpenAI"
    "anthropic" -> "Anthropic"
    "google" -> "Google Gemini"
    "xai" -> "xAI"
    "openrouter" -> "OpenRouter"
    "groq" -> "Groq"
    "deepseek" -> "DeepSeek"
    "zhipu" -> "GLM"
    "zhipu-cn" -> "GLM (CN)"
    "moonshot" -> "Kimi (Moonshot)"
    "moonshot-cn" -> "Kimi (Moonshot CN)"
    "meta" -> "Meta"
    "ollama" -> "Ollama"
    else -> name.replaceFirstChar { it.uppercase() }
}

/** The first model to offer for a provider, if any. */
private fun defaultModel(name: String): String = when (name) {
    "openai" -> "gpt-5"
    "anthropic" -> "claude-sonnet-4-5"
    "google" -> "gemini-2.5-pro"
    "xai" -> "grok-4"
    "deepseek" -> "deepseek-chat"
    "zhipu", "zhipu-cn" -> "glm-4.6"
    "moonshot", "moonshot-cn" -> "kimi-k2"
    else -> ""
}

/**
 * Imports a bot on [machine]: either wrapping an external harness, remote
 * agent or model provider the hub offers, or from a `.zip` archive the user
 * picks. A created bot's chat opens once the machine lists it.
 */
@Composable
fun NewBotScreen(
    hubs: HubRepository,
    machine: MachineState?,
    onImport: (machineId: String, archive: Uri) -> Unit,
    onCreated: (BotKey) -> Unit,
    onBack: () -> Unit,
) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    val connected = machine.status is Status.Connected
    var tab by rememberSaveable { mutableStateOf(ImportTab.Connect) }
    var engines by remember { mutableStateOf<List<EngineChoice>?>(null) }
    var engine by rememberSaveable { mutableStateOf<String?>(null) }
    var botTitle by rememberSaveable { mutableStateOf("") }
    var botNameText by rememberSaveable { mutableStateOf("") }
    var nameEdited by rememberSaveable { mutableStateOf(false) }
    var cwd by rememberSaveable { mutableStateOf("") }
    var instructions by rememberSaveable { mutableStateOf("") }
    var model by rememberSaveable { mutableStateOf("") }
    var opening by remember { mutableStateOf<BotKey?>(null) }
    val apiKey = remember(engine) { TextFieldState() }

    LaunchedEffect(machine.id, connected, tab) {
        if (connected && tab == ImportTab.Connect && engines == null) {
            engines = commands.ask { hubs.engines(machine.id) } ?: emptyList()
        }
    }

    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { archive ->
        if (archive != null) onImport(machine.id, archive)
    }

    fun choose(chosen: EngineChoice) {
        engine = chosen.name
        val title = engineTitle(chosen.name)
        botTitle = title
        botNameText = botName(title).orEmpty()
        nameEdited = false
        cwd = ""
        instructions = ""
        model = if (chosen.provider) defaultModel(chosen.name) else ""
    }

    fun goBack() {
        if (tab == ImportTab.Connect && engine != null) {
            engine = null
        } else {
            onBack()
        }
    }
    BackHandler(enabled = tab == ImportTab.Archive || engine != null, onBack = ::goBack)

    val current by rememberUpdatedState(machine)
    opening?.let { bot ->
        LaunchedEffect(bot) {
            withTimeoutOrNull(LISTED_WAIT_MILLIS) {
                snapshotFlow { current.bots.orEmpty().any { it.name == bot.name } }.first { it }
            }
            onCreated(bot)
        }
    }

    Page(
        top = { DetailBar(stringResource(R.string.import_bot_action), ::goBack, second = machine.name) },
        commands = commands,
        keyboard = true,
    ) { padding ->
        Form(padding) {
            Tabs(
                entries = ImportTab.entries.toList(),
                selected = tab,
                onSelect = { tab = it },
                label = {
                    stringResource(
                        if (it == ImportTab.Connect) R.string.import_connect_external else R.string.import_from_archive,
                    )
                },
            )
            if (tab == ImportTab.Archive) {
                Note(stringResource(R.string.import_archive_hint))
                PillButton(
                    stringResource(R.string.import_choose_archive),
                    onClick = { pick.launch(ARCHIVE_TYPES) },
                    Modifier.fillMaxWidth(),
                    kind = ButtonKind.Primary,
                    enabled = machine.controllable,
                )
                return@Form
            }
            val list = engines
            if (list == null) {
                if (!connected) {
                    Problem(machine.describeStatus(LocalResources.current))
                } else {
                    Loading(stringResource(R.string.notes_loading))
                }
                return@Form
            }
            val chosen = list.find { it.name == engine }
            if (chosen == null) {
                val harnesses = list.filter { !it.provider }
                val providers = list.filter { it.provider }
                if (harnesses.isNotEmpty()) {
                    SectionHeader(stringResource(R.string.import_harnesses))
                    for (offered in harnesses) {
                        ListRow(
                            engineTitle(offered.name),
                            stringResource(if (offered.ready) R.string.import_ready else R.string.import_not_installed),
                            onClick = { choose(offered) },
                        )
                    }
                }
                if (providers.isNotEmpty()) {
                    SectionHeader(stringResource(R.string.import_providers))
                    for (offered in providers) {
                        ListRow(
                            engineTitle(offered.name),
                            stringResource(if (offered.ready) R.string.import_ready else R.string.import_needs_key),
                            onClick = { choose(offered) },
                        )
                    }
                }
                return@Form
            }
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    stringResource(R.string.import_engine, engineTitle(chosen.name)),
                    Modifier.weight(1f),
                    style = Theme.type.second,
                    color = Theme.colors.secondary,
                )
                PillButton(
                    stringResource(R.string.import_change_engine),
                    onClick = { engine = null },
                    kind = ButtonKind.Plain,
                    small = true,
                )
            }
            val taken = machine.bots.orEmpty().map { it.name }
            val nameIssue = when {
                botNamePattern.matches(botNameText) -> null
                botNameText.isBlank() -> stringResource(R.string.new_bot_name)
                else -> stringResource(R.string.import_name_invalid)
            }
            val titleIssue = nameProblem(botTitle, taken)
            Field(
                value = botTitle,
                onValueChange = {
                    botTitle = it
                    if (!nameEdited) botNameText = botName(it).orEmpty()
                },
                label = stringResource(R.string.import_title),
                placeholder = engineTitle(chosen.name),
            )
            if (titleIssue is NameProblem.Taken) {
                FormText(stringResource(R.string.new_bot_name_taken, titleIssue.name), problem = true)
            }
            Field(
                value = botNameText,
                onValueChange = {
                    nameEdited = true
                    botNameText = it.trim()
                },
                label = stringResource(R.string.import_name),
                hint = stringResource(R.string.import_name_hint),
            )
            nameIssue?.let { FormText(it, problem = true) }
            if (chosen.provider) {
                Field(
                    value = model,
                    onValueChange = { model = it },
                    label = stringResource(R.string.import_model),
                    placeholder = stringResource(R.string.import_model),
                )
                if (!chosen.ready) {
                    SecretField(
                        state = apiKey,
                        label = stringResource(R.string.import_api_key),
                        hint = stringResource(R.string.import_api_key_hint),
                    )
                } else {
                    FormText(stringResource(R.string.import_key_stored))
                }
            }
            Field(
                value = cwd,
                onValueChange = { cwd = it },
                label = stringResource(R.string.import_working_dir),
                hint = stringResource(R.string.import_working_dir_hint),
            )
            Field(
                value = instructions,
                onValueChange = { instructions = it },
                label = stringResource(R.string.import_instructions),
                singleLine = false,
                minLines = 3,
            )
            if (machine.readOnly) FormText(stringResource(R.string.read_only))
            val needsKey = chosen.provider && !chosen.ready && apiKey.text.toString().isBlank()
            val ready = machine.controllable && !commands.busy && opening == null &&
                titleIssue == null && nameIssue == null &&
                (!chosen.provider || model.isNotBlank()) && !needsKey
            PillButton(
                stringResource(R.string.import_bot_action),
                onClick = {
                    commands.send {
                        if (chosen.provider && !chosen.ready) {
                            hubs.setSecret(machine.id, chosen.name, apiKey.text.toString().trim())
                        }
                        val bot = hubs.createBot(
                            machineId = machine.id,
                            name = botNameText.trim().ifEmpty { botName(botTitle.trim()).orEmpty() },
                            title = botTitle.trim(),
                            engine = chosen.name,
                            model = if (chosen.provider) model.trim().ifEmpty { null } else null,
                            cwd = cwd.trim().ifEmpty { null },
                            instructions = instructions.trim(),
                        )
                        opening = bot
                    }
                },
                Modifier.fillMaxWidth(),
                kind = ButtonKind.Primary,
                enabled = ready,
            )
            if (commands.busy || opening != null) {
                Loading(stringResource(R.string.new_bot_starting), rail = Theme.space.x4)
            }
        }
    }
}
