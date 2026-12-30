package dev.miniphant.app.ui

import android.content.res.Resources
import android.text.format.DateUtils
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
import dev.miniphant.app.HubService
import dev.miniphant.app.MachineState
import dev.miniphant.app.NotificationKind
import dev.miniphant.app.Notifier
import dev.miniphant.app.Outage
import dev.miniphant.app.Outages
import dev.miniphant.app.R
import dev.miniphant.app.describeStatus
import dev.miniphant.app.language
import dev.miniphant.app.state
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.diagnosisText

/** How long after an answer the machine is asked again while the page is on screen. */
private const val AGAIN_MILLIS = 5_000L

/** What this phone and the machine know of what may be wrong between them and in its sessions, as one text to send along. */
@Composable
fun DiagnosticsScreen(hubs: HubRepository, notifier: Notifier, outages: Outages, machine: MachineState?, onBack: () -> Unit) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val japanese = isJapanese()
    var text by remember(machine.id) { mutableStateOf<String?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val resources = LocalResources.current
    LaunchedEffect(machine.id, machine.on, machine.status, japanese) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            do {
                text = hubs.diagnose(machine.id)?.let { diagnosisText(it, japanese).trimEnd() + "\n\n" + resources.background(notifier, outages.of(machine.id)) }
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
                !machine.active -> Note(machine.describeStatus(LocalResources.current))
                else -> Loading(stringResource(R.string.new_session_reading))
            }
        }
    }
}

/** What keeps the app connected while nobody looks at it, and when the machine was not connected in the last day. */
private fun Resources.background(notifier: Notifier, outages: List<Outage>): String {
    val held = when {
        !HubService.runs.value -> R.string.held_by_job
        notifier.allowed(NotificationKind.Connection) -> R.string.held_shown
        else -> R.string.held_hidden
    }
    val format = DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.MEDIUM, language)
    val times = outages.map { outage ->
        val lasted = DateUtils.formatElapsedTime(((outage.to ?: System.currentTimeMillis()) - outage.from) / 1000)
        val to = outage.to?.let { format.format(Date(it)) } ?: getString(R.string.outage_now)
        listOfNotNull("    ${format.format(Date(outage.from))} – $to", lasted, outage.why).joinToString("  ")
    }
    val away = "  " + getString(if (times.isEmpty()) R.string.outages_none else R.string.outages)
    return (listOf(getString(R.string.background), "  " + getString(held), away) + times).joinToString("\n")
}
