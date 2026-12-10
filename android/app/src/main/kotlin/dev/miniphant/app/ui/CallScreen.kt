package dev.miniphant.app.ui

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalIconToggleButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.BotKey
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.call.CallPhase
import dev.miniphant.app.call.CallState
import dev.miniphant.app.call.Calls
import dev.miniphant.app.describeStatus
import dev.miniphant.app.hasMicrophone
import dev.miniphant.app.label
import uniffi.mphant_ffi.Status

/**
 * A voice call with a bot. Opening the screen starts the call; the first
 * time, it says what the microphone is for and asks for it. Going back
 * leaves the call running, with its notification as the way back and the
 * way to end it. Talking over the bot is how it is interrupted, so there is
 * no button for that.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CallScreen(
    hubs: HubRepository,
    calls: Calls,
    machine: MachineState?,
    name: String,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val current by calls.current.collectAsStateWithLifecycle()
    val call = current?.takeIf { machine != null && it.bot == BotKey(machine.id, name) }
    val title = machine?.bots?.find { it.name == name }?.title ?: name

    // Whether there has been a call on this screen. Once there has, its
    // ending, here or from the notification, closes the screen.
    var called by rememberSaveable { mutableStateOf(false) }
    var refused by rememberSaveable { mutableStateOf(false) }

    fun start() {
        if (machine != null && context.hasMicrophone()) {
            refused = false
            calls.start(BotKey(machine.id, name))
        }
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) start() else refused = true
    }
    LaunchedEffect(call != null) {
        when {
            call != null -> called = true
            called || machine == null -> onBack()
            else -> start()
        }
    }
    // The permission may have been granted in the system settings meanwhile.
    LifecycleResumeEffect(Unit) {
        if (!called) start()
        onPauseOrDispose {}
    }

    // A call that is over has nothing to go back to: leaving it closes it.
    val leave = { if (call?.phase == CallPhase.Ended) calls.end() else onBack() }
    BackHandler(enabled = call?.phase == CallPhase.Ended, onBack = leave)

    val commands = rememberCommands()
    Scaffold(
        topBar = { TopAppBar(title = {}, navigationIcon = { BackButton(leave) }) },
        snackbarHost = { SnackbarHost(commands.refusals) },
    ) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        if (call != null && machine != null) {
            Call(hubs, calls, machine, title, call, commands, modifier)
        } else if (machine != null) {
            val allow = { ask.launch(Manifest.permission.RECORD_AUDIO) }
            Microphone(title, machine.name, refused, onAllow = allow, modifier)
        }
    }
}

/** Why the microphone is needed, read before the system asks for it, and what a refusal means. */
@Composable
private fun Microphone(bot: String, machine: String, refused: Boolean, onAllow: () -> Unit, modifier: Modifier) {
    val context = LocalContext.current
    Column(
        modifier.padding(32.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(
            painterResource(R.drawable.ic_mic),
            contentDescription = null,
            Modifier.size(48.dp),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            stringResource(R.string.call_microphone_why, bot, machine),
            style = MaterialTheme.typography.bodyLarge,
            textAlign = TextAlign.Center,
        )
        if (refused) {
            Text(
                stringResource(R.string.call_microphone_refused),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.error,
                textAlign = TextAlign.Center,
            )
        }
        Button(onClick = onAllow) { Text(stringResource(R.string.call_allow_microphone)) }
        if (refused) {
            // Asking again shows nothing once Android has stopped asking;
            // the settings are then the only way.
            TextButton(
                onClick = {
                    context.startActivity(
                        Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.fromParts("package", context.packageName, null),
                        ),
                    )
                },
            ) {
                Text(stringResource(R.string.open_settings))
            }
        }
    }
}

@Composable
private fun Call(
    hubs: HubRepository,
    calls: Calls,
    machine: MachineState,
    title: String,
    call: CallState,
    commands: Commands,
    modifier: Modifier,
) {
    val approvals = machine.approvals.filter { it.bot == call.bot.name }
    Column(modifier, horizontalAlignment = Alignment.CenterHorizontally) {
        Text(title, style = MaterialTheme.typography.headlineMedium)
        Text(
            machine.name,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            stringResource(call.phase.label),
            Modifier.padding(top = 16.dp, start = 24.dp, end = 24.dp),
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.primary,
            textAlign = TextAlign.Center,
        )
        // Its room is kept when there is nothing to wait for, so that what is below does not jump.
        Box(Modifier.padding(top = 12.dp).size(width = 96.dp, height = 4.dp)) {
            if (call.phase == CallPhase.Working || call.phase == CallPhase.Connecting) LinearProgressIndicator()
        }
        if (machine.status !is Status.Connected) {
            Text(
                machine.describeStatus(LocalResources.current),
                Modifier.padding(top = 8.dp, start = 24.dp, end = 24.dp),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
                textAlign = TextAlign.Center,
            )
        }

        val scroll = rememberScrollState()
        // The newest words are what the user is listening to.
        LaunchedEffect(call.reply, call.heard, call.problem, approvals.size) { scroll.scrollTo(scroll.maxValue) }
        Column(
            Modifier.weight(1f).fillMaxWidth().verticalScroll(scroll).padding(horizontal = 24.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (call.heard.isNotEmpty()) Said(stringResource(R.string.call_you)) { Text(call.heard) }
            if (call.reply.isNotEmpty()) Said(title) { MarkdownText(call.reply) }
            call.problem?.let { problem ->
                Surface(
                    Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.medium,
                    color = MaterialTheme.colorScheme.errorContainer,
                ) {
                    Text(problem, Modifier.padding(12.dp), style = MaterialTheme.typography.bodyMedium)
                }
            }
            for (approval in approvals) ApprovalCard(hubs, machine, approval, commands)
        }

        if (call.phase == CallPhase.Ended) {
            Button(onClick = calls::end, Modifier.padding(bottom = 24.dp)) {
                Text(stringResource(R.string.call_close))
            }
        } else {
            Controls(calls, call, Modifier.padding(top = 8.dp))
        }
    }
}

/** One side of the conversation: who, then what. */
@Composable
private fun Said(who: String, what: @Composable () -> Unit) {
    Column {
        Text(who, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        what()
    }
}

@Composable
private fun Controls(calls: Calls, call: CallState, modifier: Modifier = Modifier) {
    Row(
        modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, bottom = 24.dp),
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.Top,
    ) {
        Control(stringResource(R.string.call_mute)) { label ->
            FilledTonalIconToggleButton(
                checked = call.muted,
                onCheckedChange = calls::setMuted,
                Modifier.size(56.dp),
            ) {
                Icon(painterResource(if (call.muted) R.drawable.ic_mic_off else R.drawable.ic_mic), label)
            }
        }
        if (call.quietChoice) {
            Control(stringResource(R.string.call_speaker)) { label ->
                FilledTonalIconToggleButton(
                    checked = call.speaker,
                    onCheckedChange = calls::setSpeaker,
                    Modifier.size(56.dp),
                ) {
                    Icon(painterResource(R.drawable.ic_volume_up), label)
                }
            }
        }
        Control(stringResource(R.string.call_end)) { label ->
            FilledIconButton(
                onClick = calls::end,
                Modifier.size(56.dp),
                colors = IconButtonDefaults.filledIconButtonColors(
                    containerColor = MaterialTheme.colorScheme.error,
                    contentColor = MaterialTheme.colorScheme.onError,
                ),
            ) {
                Icon(painterResource(R.drawable.ic_call_end), label)
            }
        }
    }
}

/** A round button with its name under it. The button carries the name for a screen reader, once. */
@Composable
private fun Control(label: String, button: @Composable (label: String) -> Unit) {
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        button(label)
        Text(label, Modifier.clearAndSetSemantics {}, style = MaterialTheme.typography.labelMedium)
    }
}
