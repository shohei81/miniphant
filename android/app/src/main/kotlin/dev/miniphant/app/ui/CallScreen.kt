package dev.miniphant.app.ui

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import android.provider.Settings
import android.text.format.DateUtils
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.DrawableRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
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
import kotlinx.coroutines.delay
import uniffi.mphant_ffi.Status

/** How many bars show how loud the call is, and how often a new one comes in at the right. */
private const val BARS = 20
private const val BAR_MILLIS = 80L

/** How much of the call's past the bars show at full height; older sound fades towards the floor. */
private const val SECOND_MILLIS = 1000L

/**
 * A voice call with a bot. Opening the screen starts the call; the first
 * time, it says what the microphone is for and asks for it. Going back
 * leaves the call running, with its notification as the way back and the
 * way to end it. Talking over the bot is how it is interrupted, so there is
 * no button for that.
 */
@Composable
fun CallScreen(
    hubs: HubRepository,
    calls: Calls,
    machine: MachineState?,
    name: String,
    onEdit: () -> Unit,
    onVoice: () -> Unit,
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
    Page(top = { DetailBar(title = "", onBack = leave) }, commands = commands) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        if (call != null && machine != null) {
            Call(hubs, calls, machine, title, call, commands, onEdit, onVoice, modifier)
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
        modifier.padding(horizontal = Theme.space.x24, vertical = Theme.space.x16),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x16),
    ) {
        Text(bot, Modifier.semantics { heading() }, style = Theme.type.callName)
        Text(stringResource(R.string.call_microphone_why, bot, machine), style = Theme.type.body)
        if (refused) {
            Text(
                stringResource(R.string.call_microphone_refused),
                style = Theme.type.second,
                color = Theme.colors.danger,
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
            if (refused) {
                // Asking again shows nothing once Android has stopped asking;
                // the settings are then the only way.
                PillButton(
                    stringResource(R.string.open_settings),
                    onClick = {
                        context.startActivity(
                            Intent(
                                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                Uri.fromParts("package", context.packageName, null),
                            ),
                        )
                    },
                    Modifier.weight(1f),
                )
            }
            PillButton(
                stringResource(R.string.call_allow_microphone),
                onAllow,
                Modifier.weight(1f),
                kind = ButtonKind.Primary,
            )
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
    onEdit: () -> Unit,
    onVoice: () -> Unit,
    modifier: Modifier,
) {
    // The key a call lacked was stored from here; the call can be placed again.
    var keyed by rememberSaveable { mutableStateOf(false) }
    val approvals = machine.approvals.filter { it.bot == call.bot.name }
    val sides = Modifier.padding(horizontal = Theme.space.x24)
    Column(modifier) {
        Column(sides.padding(top = Theme.space.x16), verticalArrangement = Arrangement.spacedBy(Theme.space.x2)) {
            Text(
                title,
                Modifier.semantics { heading() },
                style = Theme.type.callName,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(standing(call), style = Theme.type.callSecond, color = Theme.colors.secondary)
            if (machine.status !is Status.Connected) {
                Text(
                    machine.describeStatus(LocalResources.current),
                    style = Theme.type.second,
                    color = Theme.colors.danger,
                )
            }
        }

        // The bars stand in what the words leave free, and the words may take all but the bars' own room.
        BoxWithConstraints(Modifier.weight(1f)) {
            val words = (maxHeight - Theme.size.bars - Theme.space.x32).coerceAtLeast(Theme.size.none)
            Column(Modifier.fillMaxSize()) {
                Box(sides.weight(1f), Alignment.CenterStart) {
                    if (call.phase != CallPhase.Ended) LevelBars(calls)
                }

                val scroll = rememberScrollState()
                // The newest words are what the user is listening to.
                LaunchedEffect(call.reply, call.heard, call.problem, approvals.size) {
                    scroll.scrollTo(scroll.maxValue)
                }
                Column(
                    sides.heightIn(max = words).verticalScroll(scroll).padding(bottom = Theme.space.x32),
                    verticalArrangement = Arrangement.spacedBy(Theme.space.x10),
                ) {
                    if (call.heard.isNotEmpty()) {
                        Text(call.heard, style = Theme.type.callSecond, color = Theme.colors.secondary)
                    }
                    if (call.reply.isNotEmpty()) MarkdownText(call.reply, style = Theme.type.callReply)
                    val trouble = call.trouble
                    if (trouble != null) {
                        // Why the machine refused the call or gave it up, with what helps.
                        BotProblem(
                            hubs,
                            machine,
                            call.bot,
                            trouble,
                            commands,
                            onChangeEngine = onEdit,
                            onVoice = onVoice,
                            style = Theme.type.callSecond,
                            fixed = keyed,
                            onKeyStored = { keyed = true },
                        )
                    } else {
                        call.problem?.let { Text(it, style = Theme.type.callSecond, color = Theme.colors.danger) }
                    }
                    for (approval in approvals) ApprovalCard(hubs, machine, approval, commands)
                }
            }
        }

        if (call.phase == CallPhase.Ended) {
            PillButton(
                stringResource(R.string.close),
                calls::end,
                sides.padding(bottom = Theme.space.x24).fillMaxWidth(),
            )
        } else {
            Controls(calls, call)
        }
    }
}

/** How the call stands and, once it is connected, for how long: `Speaking · 2:14`. */
@Composable
private fun standing(call: CallState): String {
    val phase = stringResource(call.phase.label)
    val since = call.since
    if (since == null || call.phase == CallPhase.Ended) return phase
    var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    LaunchedEffect(since) {
        while (true) {
            now = SystemClock.elapsedRealtime()
            delay(SECOND_MILLIS - (now - since) % SECOND_MILLIS)
        }
    }
    val length = DateUtils.formatElapsedTime(((now - since) / SECOND_MILLIS).coerceAtLeast(0)).removePrefix("0")
    return stringResource(R.string.call_standing, phase, length)
}

/**
 * How loud the call has been over the last moments, newest at the right:
 * the bot's voice while it speaks, otherwise what the microphone passes on.
 * In silence every bar is a dot.
 */
@Composable
private fun LevelBars(calls: Calls, modifier: Modifier = Modifier) {
    val ink = Theme.colors.ink
    var levels by remember { mutableStateOf(FloatArray(BARS)) }
    LaunchedEffect(calls) {
        while (true) {
            delay(BAR_MILLIS)
            levels = FloatArray(BARS) { if (it < BARS - 1) levels[it + 1] else calls.level.value }
        }
    }
    // Decorative for a screen reader: the line above says who speaks.
    Canvas(modifier.size(Theme.size.bar * (2 * BARS - 1), Theme.size.bars).clearAndSetSemantics {}) {
        val width = Theme.size.bar.toPx()
        for ((index, level) in levels.withIndex()) {
            val height = width + (size.height - width) * level
            drawRoundRect(
                ink,
                topLeft = Offset(index * 2 * width, (size.height - height) / 2),
                size = Size(width, height),
                cornerRadius = CornerRadius(width / 2),
            )
        }
    }
}

@Composable
private fun Controls(calls: Calls, call: CallState, modifier: Modifier = Modifier) {
    Row(
        modifier.fillMaxWidth().padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x24),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x24, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.Top,
    ) {
        Control(
            if (call.muted) R.drawable.ic_mic_off else R.drawable.ic_mic,
            stringResource(R.string.call_mute),
            on = call.muted,
            onClick = { calls.setMuted(!call.muted) },
        )
        Control(R.drawable.ic_hangup, stringResource(R.string.call_end), on = null, onClick = calls::end)
        if (call.quietChoice) {
            Control(
                R.drawable.ic_speaker,
                stringResource(R.string.call_speaker),
                on = call.speaker,
                onClick = { calls.setSpeaker(!call.speaker) },
            )
        }
    }
}

/**
 * A round button with its name under it; the button carries the name for a
 * screen reader, once. A switch that is [on] is in ink; null is the button
 * that ends the call, the one thing here that is red.
 */
@Composable
private fun Control(@DrawableRes icon: Int, label: String, on: Boolean?, onClick: () -> Unit) {
    val colors = Theme.colors
    val (container, content) = when (on) {
        null -> colors.danger to colors.onDanger
        true -> colors.ink to colors.background
        false -> colors.fill to colors.ink
    }
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Theme.space.x6),
    ) {
        Box(
            Modifier
                .size(Theme.size.round)
                .clip(CircleShape)
                .background(container)
                .clickable(
                    interactionSource = null,
                    indication = ripple(color = content),
                    role = if (on == null) Role.Button else Role.Switch,
                    onClick = onClick,
                )
                .semantics {
                    contentDescription = label
                    if (on != null) toggleableState = if (on) ToggleableState.On else ToggleableState.Off
                },
            contentAlignment = Alignment.Center,
        ) {
            Icon(painterResource(icon), contentDescription = null, Modifier.size(Theme.size.roundIcon), tint = content)
        }
        Text(
            label,
            Modifier.clearAndSetSemantics {},
            style = Theme.type.caption,
            color = colors.secondary,
        )
    }
}
