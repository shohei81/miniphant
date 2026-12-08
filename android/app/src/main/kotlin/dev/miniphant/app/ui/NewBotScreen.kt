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
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenu
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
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
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R

/** herdr agent kinds worth offering; any other can be typed. */
private val commonHarnesses = listOf("claude", "codex", "opencode", "gemini", "pi", "hermes", "omp", "cursor", "amp")

/** Identifiers and paths are typed as they are, not as prose. */
private val literal = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false)

/** Defines a bot on [machine]. The hub checks the fields; what it refuses, it explains. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewBotScreen(
    hubs: HubRepository,
    machine: MachineState?,
    onDone: () -> Unit,
    onBack: () -> Unit,
) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val commands = rememberCommands()
    var title by rememberSaveable { mutableStateOf("") }
    var name by rememberSaveable { mutableStateOf("") }
    var harness by rememberSaveable { mutableStateOf("") }
    var cwd by rememberSaveable { mutableStateOf("") }
    var instructions by rememberSaveable { mutableStateOf("") }

    Scaffold(
        modifier = Modifier.imePadding(),
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.new_bot_on, machine.name)) },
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
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.bot_name)) },
                supportingText = { Text(stringResource(R.string.identifier_hint)) },
                keyboardOptions = literal,
                singleLine = true,
            )
            HarnessField(harness, onChange = { harness = it })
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
                value = instructions,
                onValueChange = { instructions = it },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.bot_instructions)) },
                supportingText = { Text(stringResource(R.string.bot_instructions_hint)) },
                minLines = 5,
            )
            if (machine.readOnly) ReadOnlyLine()
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                Button(
                    onClick = {
                        commands.send {
                            hubs.createBot(
                                machine.id,
                                name.trim(),
                                title.trim(),
                                harness.trim(),
                                cwd.trim().ifEmpty { null },
                                instructions,
                            )
                            onDone()
                        }
                    },
                    enabled = machine.controllable && !commands.busy &&
                        title.isNotBlank() && name.isNotBlank() && harness.isNotBlank(),
                ) {
                    Text(stringResource(R.string.create))
                }
            }
        }
    }
}

/** A text field that suggests the common harnesses and takes any other. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun HarnessField(harness: String, onChange: (String) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = expanded, onExpandedChange = { expanded = it }) {
        OutlinedTextField(
            value = harness,
            onValueChange = onChange,
            modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryEditable),
            label = { Text(stringResource(R.string.bot_harness)) },
            supportingText = { Text(stringResource(R.string.bot_harness_hint)) },
            trailingIcon = {
                ExposedDropdownMenuDefaults.TrailingIcon(
                    expanded = expanded,
                    modifier = Modifier.menuAnchor(ExposedDropdownMenuAnchorType.SecondaryEditable),
                )
            },
            keyboardOptions = literal,
            singleLine = true,
        )
        ExposedDropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            for (kind in commonHarnesses) {
                DropdownMenuItem(
                    text = { Text(kind) },
                    onClick = {
                        onChange(kind)
                        expanded = false
                    },
                    contentPadding = ExposedDropdownMenuDefaults.ItemContentPadding,
                )
            }
        }
    }
}
