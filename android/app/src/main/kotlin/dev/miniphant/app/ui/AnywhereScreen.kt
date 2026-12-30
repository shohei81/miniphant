package dev.miniphant.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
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
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.miniphant.app.AnywhereStep
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.Networks
import dev.miniphant.app.R
import dev.miniphant.app.Silence
import dev.miniphant.app.getTailscale
import dev.miniphant.app.hasTailscale
import dev.miniphant.app.openAppSettings
import dev.miniphant.app.openTailscale
import dev.miniphant.app.state
import dev.miniphant.app.stepsDone
import kotlinx.coroutines.delay

/** How long the guide waits before it tries the way from anywhere again. */
private const val TRY_MILLIS = 5_000L

/** How long a machine is silent before a card says so: a phone that changes its network is back within that. */
private const val SILENT_MILLIS = 5_000L

/** The same where the way is there, and that the machine sleeps is only a guess. */
private const val GUESS_MILLIS = 20_000L

/**
 * How to reach [machine] away from home, for somebody who has never heard of
 * Tailscale. Each step is ticked once the phone sees that it is done.
 */
@Composable
fun AnywhereScreen(hubs: HubRepository, networks: Networks, machine: MachineState?, onBack: () -> Unit) {
    if (machine == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    val context = LocalContext.current
    val place by networks.place.collectAsStateWithLifecycle()
    var installed by remember { mutableStateOf(context.hasTailscale()) }
    LifecycleResumeEffect(Unit) {
        installed = context.hasTailscale()
        onPauseOrDispose {}
    }
    val done = machine.stepsDone(installed, place)
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val tries = AnywhereStep.TurnOn in done && AnywhereStep.There in done && machine.connected && !machine.proven
    LaunchedEffect(tries) {
        if (tries) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                hubs.tryAnywhere(machine.id)
                delay(TRY_MILLIS)
            }
        }
    }
    Page(top = { DetailBar(stringResource(R.string.anywhere_title, machine.name), onBack) }) { padding ->
        Form(padding) {
            Text(stringResource(R.string.anywhere_about), style = Theme.type.step, color = Theme.colors.secondary)
            CardOf {
                val next = AnywhereStep.entries.firstOrNull { it !in done }
                for (step in AnywhereStep.entries) {
                    if (step.ordinal > 0) Line(Modifier.padding(start = Theme.space.x50))
                    val button: Pair<Int, () -> Unit>? = when (step) {
                        AnywhereStep.Get -> R.string.anywhere_get_button to context::getTailscale
                        AnywhereStep.TurnOn -> (R.string.anywhere_open to context::openTailscale).takeIf { AnywhereStep.Get in done }
                        else -> null
                    }
                    Step(
                        step.ordinal + 1,
                        stringResource(step.title, machine.name),
                        step.body?.let { stringResource(it, machine.name) },
                        done = step in done,
                        busy = step == AnywhereStep.Try && tries,
                        button?.takeIf { step !in done },
                        primary = step == next,
                    )
                }
            }
            if (AnywhereStep.Try in done) FormText(stringResource(R.string.anywhere_done, machine.name))
        }
    }
}

private val AnywhereStep.title: Int
    get() = when (this) {
        AnywhereStep.Get -> R.string.anywhere_get
        AnywhereStep.TurnOn -> R.string.anywhere_on
        AnywhereStep.There -> R.string.anywhere_there
        AnywhereStep.Try -> R.string.anywhere_try
    }

private val AnywhereStep.body: Int?
    get() = when (this) {
        AnywhereStep.Get -> null
        AnywhereStep.TurnOn -> R.string.anywhere_on_body
        AnywhereStep.There -> R.string.anywhere_there_body
        AnywhereStep.Try -> R.string.anywhere_try_body
    }

/** One step: its number, or a tick once it is done, and the button that does it. */
@Composable
private fun Step(number: Int, title: String, body: String?, done: Boolean, busy: Boolean, button: Pair<Int, () -> Unit>?, primary: Boolean) {
    Row(Modifier.fillMaxWidth().padding(Theme.space.x16), horizontalArrangement = Arrangement.spacedBy(Theme.space.x14)) {
        Row(Modifier.size(Theme.size.rowIcon), horizontalArrangement = Arrangement.Center) {
            when {
                done -> Icon(painterResource(R.drawable.ic_check), stringResource(R.string.anywhere_step_done), Modifier.size(Theme.size.rowIcon), tint = Theme.colors.added)
                busy -> Spinner()
                else -> Text(number.toString(), style = Theme.type.strong, color = Theme.colors.secondary)
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            Text(title, style = Theme.type.body, color = if (done) Theme.colors.secondary else Theme.colors.ink)
            if (body != null && !done) Text(body, style = Theme.type.label, color = Theme.colors.secondary)
            if (button != null) {
                PillButton(stringResource(button.first), button.second, kind = if (primary) ButtonKind.Primary else ButtonKind.Default, small = true)
            }
        }
    }
}

/** Whether [machine] has been silent for long enough to say why. */
@Composable
fun rememberSilent(machine: MachineState): Boolean {
    val since = machine.awaySince.takeIf { machine.silence != null }
    val long = if (machine.silence == Silence.Asleep) GUESS_MILLIS else SILENT_MILLIS
    var silent by remember(since, long) { mutableStateOf(since != null && System.currentTimeMillis() - since >= long) }
    LaunchedEffect(since, long) {
        if (since == null) return@LaunchedEffect
        delay((since + long - System.currentTimeMillis()).coerceAtLeast(0))
        silent = true
    }
    return silent
}

/** What the card of [machine] says of it. */
@Composable
fun rememberState(machine: MachineState): String = machine.state(LocalResources.current, rememberSilent(machine))

/** Why nothing comes from [machine], and the button to what helps; [onSetUp] leads to the guide. */
@Composable
fun AwayCard(machine: MachineState, onSetUp: () -> Unit, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val silence = machine.silence ?: return
    val installed = context.hasTailscale()
    val (title, body) = when (silence) {
        Silence.Offline -> R.string.away_offline to R.string.away_offline_body
        Silence.NotAllowed -> R.string.away_not_allowed to R.string.away_not_allowed_body
        Silence.Asleep -> R.string.away_asleep to R.string.away_asleep_body
        Silence.TailscaleOff -> R.string.away_tailscale_off to R.string.away_tailscale_off_body
        Silence.HomeOnly -> R.string.away_home_only to R.string.away_home_only_body
    }
    val button: Pair<Int, () -> Unit>? = when (silence) {
        Silence.Offline, Silence.Asleep -> null
        Silence.NotAllowed -> R.string.open_settings to context::openAppSettings
        Silence.TailscaleOff -> if (installed) R.string.anywhere_open to context::openTailscale else R.string.anywhere_set_up to onSetUp
        Silence.HomeOnly -> R.string.anywhere_set_up to onSetUp
    }
    CardOf(modifier) {
        Column(Modifier.padding(Theme.space.x16), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            Text(stringResource(title, machine.name), Modifier.semantics { heading() }, style = Theme.type.strong)
            Text(stringResource(body, machine.name), style = Theme.type.label, color = Theme.colors.secondary)
            if (button != null) PillButton(stringResource(button.first), button.second, kind = ButtonKind.Primary, small = true)
        }
    }
}
