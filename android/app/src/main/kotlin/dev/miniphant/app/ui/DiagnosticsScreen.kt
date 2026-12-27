package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.describeStatus
import dev.miniphant.app.state
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.diagnosisText

/** How long after an answer the machine is asked again while the page is on screen. */
private const val AGAIN_MILLIS = 5_000L

/** What this phone and the machine know of what may be wrong between them and in its sessions, as one text to send along. */
@Composable
fun DiagnosticsScreen(hubs: HubRepository, machine: MachineState?, onBack: () -> Unit) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val japanese = isJapanese()
    var text by remember(machine.id) { mutableStateOf<String?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(machine.id, machine.on, machine.status, japanese) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            do {
                text = hubs.diagnose(machine.id)?.let { diagnosisText(it, japanese) }
                delay(AGAIN_MILLIS)
            } while (text != null)
        }
    }
    val name = stringResource(R.string.diagnostics)
    val context = LocalContext.current
    val shown = text
    Page(
        top = {
            DetailBar(
                name,
                onBack,
                second = machine.name,
                actions = shown?.let { { CopyAction(stringResource(R.string.copy), large = true) { context.copy(name, it) } } },
            )
        },
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState())) {
            when {
                shown != null -> SelectionContainer { Text(shown, Modifier.padding(Theme.space.x16), style = Theme.type.code) }
                !machine.active -> Note(if (machine.on) machine.describeStatus(LocalResources.current) else machine.state(LocalResources.current))
                else -> Loading(stringResource(R.string.new_session_reading))
            }
        }
    }
}
