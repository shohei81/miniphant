package dev.miniphant.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.miniphant.app.Drafts
import dev.miniphant.app.Habits
import dev.miniphant.app.R
import dev.miniphant.app.terminalPoints
import dev.miniphant.app.terminal.Cap
import dev.miniphant.app.terminal.Layout
import dev.miniphant.app.terminal.RowKey
import dev.miniphant.app.terminal.Terminal
import dev.miniphant.app.terminal.TerminalColors
import dev.miniphant.app.terminal.TerminalView
import java.io.IOException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.InputArea

/** The lines of [terminal] in [layout]; [view] receives the view itself, for the keys beside it. */
@Composable
private fun Lines(
    terminal: Terminal,
    layout: Layout,
    writable: Boolean,
    view: Ref<TerminalView>,
    modifier: Modifier = Modifier,
    part: IntRange = IntRange.EMPTY,
    touchable: Boolean = true,
    onTouch: () -> Unit = {},
    textSize: Float? = null,
    onTextSize: (Float) -> Unit = {},
    onFollowing: (Boolean) -> Unit = {},
) {
    val palette = Theme.colors
    val colors = TerminalColors(palette.ink.toArgb(), palette.background.toArgb(), palette.accentSoft.toArgb())
    AndroidView(
        factory = { TerminalView(it).also { made -> view.value = made } },
        update = {
            it.colors = colors
            it.layout = layout
            it.part = part
            it.touchable = touchable
            it.onTouch = onTouch
            it.textSize = textSize
            it.onTextSize = onTextSize
            it.onFollowing = onFollowing
            it.writable = writable
            it.terminal = terminal
        },
        onRelease = {
            it.terminal = null
            view.value = null
        },
        modifier = modifier,
    )
}

/** The size of a point of terminal text in pixels, as the terminal's view has it. */
@Composable
private fun pointPixels(): Float = LocalResources.current.let { it.displayMetrics.density * it.configuration.fontScale }

/**
 * A live terminal with the keys an on-screen keyboard lacks. With the habit
 * to fit, it takes this phone's size; otherwise it is shown as wide as the
 * screen at the size it has on the desktop. A pinch changes the text in
 * either. [trouble] says why nothing is typed now, and [again] what to do
 * about it.
 */
@Composable
fun TerminalPane(
    terminal: Terminal,
    habits: Habits,
    files: TerminalFiles?,
    writable: Boolean,
    commands: Commands,
    modifier: Modifier = Modifier,
    trouble: String? = null,
    again: Pair<String, () -> Unit>? = null,
) {
    val view = remember { Ref<TerminalView>() }
    val fits by habits.fits.flow.collectAsStateWithLifecycle()
    val points by habits.terminalText.flow.collectAsStateWithLifecycle()
    val keys by habits.rowKeys.flow.collectAsStateWithLifecycle()
    val keepsOn by habits.keepsScreenOn.flow.collectAsStateWithLifecycle()
    val point = pointPixels()
    var zoomed by remember { mutableStateOf<Float?>(null) }
    var following by remember { mutableStateOf(true) }
    LaunchedEffect(fits) { if (!fits) terminal.fit(null) }
    if (keepsOn) KeepScreenOn()
    Column(modifier) {
        Box(Modifier.weight(1f).fillMaxWidth()) {
            Lines(
                terminal,
                if (fits) Layout.Fit else Layout.AsIs,
                writable,
                view,
                Modifier.fillMaxSize().padding(horizontal = Theme.space.x8, vertical = Theme.space.x4),
                textSize = if (fits) points * point else zoomed,
                onTextSize = {
                    if (fits) habits.terminalText.value = (it / point).coerceIn(terminalPoints) else zoomed = it
                },
                onFollowing = { following = it },
            )
            if (terminal.state == null && trouble == null) Loading(stringResource(R.string.terminal_connecting))
            if (!following) {
                PillButton(
                    stringResource(R.string.terminal_latest),
                    onClick = { view.value?.toLatest() },
                    Modifier.align(Alignment.BottomEnd).padding(Theme.space.x12),
                    small = true,
                    icon = R.drawable.ic_arrow_down,
                )
            }
        }
        val ended = terminal.detached
        val problem = trouble ?: ended?.ifEmpty { stringResource(R.string.session_ended) }
        if (problem != null) {
            Problem(problem)
            if (again != null) PillButton(again.first, again.second, Modifier.padding(horizontal = Theme.space.x16, vertical = Theme.space.x4), small = true)
        }
        if (writable) CapRow(keys.flatMap { it.caps }, terminal, view, files, commands)
    }
}

/** Keeps the screen on while it is in the composition. */
@Composable
private fun KeepScreenOn() {
    val view = LocalView.current
    DisposableEffect(view) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
}

/** Where a file that is attached to a terminal goes. */
class TerminalFiles(val drafts: Drafts, val machineId: String)

/**
 * What an agent opened in its own terminal, a picker, its settings, a
 * question: a sheet with those rows, live, over the conversation, and the
 * keys to work it. Without an [area] it is the whole screen. Swiped down or
 * closed it is out of the way ([onHide]) until the agent opens something else.
 */
@Composable
fun DialogSheet(
    terminal: Terminal,
    agent: String?,
    title: String,
    area: InputArea?,
    writable: Boolean,
    commands: Commands,
    onTouch: () -> Unit,
    onHide: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val view = remember { Ref<TerminalView>() }
    // What is typed now is for the dialog, not for the field behind it.
    LaunchedEffect(terminal) { if (writable) view.value?.requestFocus() }
    val most = with(LocalDensity.current) { (LocalWindowInfo.current.containerSize.height * SHEET_SHARE).toDp() }
    // Read so that the rows move with what the terminal shows.
    terminal.revision
    val top = maxOf(0, terminal.total - (terminal.state?.rows?.toInt() ?: 0))
    val part = if (area == null) top until terminal.total else top + area.top.toInt()..top + area.bottom.toInt()
    val haptics = LocalHapticFeedback.current
    val shape = RoundedCornerShape(topStart = Theme.radius.panel, topEnd = Theme.radius.panel)
    Column(
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(Theme.colors.background)
            .border(Theme.size.line, Theme.colors.line, shape)
            // A tap on its ground is not one on what is behind it.
            .pointerInput(Unit) { detectTapGestures {} },
    ) {
        Column(
            Modifier.fillMaxWidth().pointerInput(Unit) {
                var pulled = 0f
                detectVerticalDragGestures(
                    onDragStart = { pulled = 0f },
                    onDragEnd = {
                        if (pulled > HIDE_PULL.toPx()) {
                            haptics.performHapticFeedback(HapticFeedbackType.GestureEnd)
                            onHide()
                        }
                    },
                ) { change, by ->
                    change.consume()
                    pulled += by
                }
            },
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Box(
                Modifier
                    .padding(top = Theme.space.x8, bottom = Theme.space.x4)
                    .size(Theme.size.handle, Theme.size.handleHeight)
                    .background(Theme.colors.fillPressed, Round),
            )
            SheetTitle(title, leading = { AgentMark(agent, size = Theme.size.stepIcon, tint = Theme.colors.ink) }) {
                IconAction(R.drawable.ic_x, stringResource(R.string.close), onHide, tint = Theme.colors.secondary)
            }
        }
        Box(Modifier.fillMaxWidth().heightIn(max = most).verticalScroll(rememberScrollState(), reverseScrolling = true)) {
            Lines(
                terminal,
                Layout.Part,
                writable,
                view,
                Modifier.fillMaxWidth().padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x4, bottom = Theme.space.x16),
                part = part,
                onTouch = onTouch,
            )
        }
        Column(Modifier.navigationBarsPadding()) {
            if (writable) CapRow(RowKey.dialog, terminal, view, null, commands)
        }
    }
}

/** How much of the window an agent's dialog may take, and how far a pull hides it. */
private const val SHEET_SHARE = 0.6f
private val HIDE_PULL = 48.dp

/** The most rows of a working agent's terminal the conversation shows, its last ones. */
private const val LIVE_ROWS = 10

/** What a working agent has written since the last prompt, as its terminal shows it, to read while it is written; nothing before it wrote. */
@Composable
fun LiveCard(terminal: Terminal, modifier: Modifier = Modifier) {
    val state = terminal.state ?: return
    val writing = state.agent?.writing ?: return
    // Read so that the rows move with what the terminal shows.
    terminal.revision
    val top = maxOf(0, terminal.total - state.rows.toInt())
    val last = top + writing.bottom.toInt()
    val shown = maxOf(top + writing.top.toInt(), last - LIVE_ROWS + 1)..last
    val view = remember { Ref<TerminalView>() }
    Panel(modifier, color = Theme.colors.background) {
        Lines(
            terminal,
            Layout.Part,
            writable = false,
            view,
            Modifier.fillMaxWidth().padding(Theme.space.x12),
            part = shown,
            touchable = false,
        )
    }
}

/** The row of keys over the keyboard, as wide as the screen while they fit; more than fit are scrolled to. */
@Composable
private fun CapRow(caps: List<Cap>, terminal: Terminal, view: Ref<TerminalView>, files: TerminalFiles?, commands: Commands) {
    val scope = rememberCoroutineScope()
    var sending by remember { mutableStateOf(false) }
    val attach = if (files == null) {
        null
    } else {
        rememberPicker(files.drafts, onProblem = commands::report) { uris ->
            scope.launch {
                sending = true
                try {
                    for (uri in uris) terminal.paste(files.drafts.upload(files.machineId, uri) + " ")
                } catch (e: HubException) {
                    commands.report(e.message.orEmpty())
                } catch (e: IOException) {
                    commands.report(e.message.orEmpty())
                } finally {
                    sending = false
                }
            }
        }
    }
    fun tap(does: Cap.Does) {
        val sticky = terminal.sticky
        when (does) {
            is Cap.Does.Press -> {
                view.value?.toLatest()
                terminal.press(does.key, ctrl = does.ctrl)
            }
            is Cap.Does.Type -> {
                view.value?.toLatest()
                terminal.type(does.text)
            }
            Cap.Does.HoldCtrl -> sticky.ctrl = !sticky.ctrl
            Cap.Does.HoldAlt -> sticky.alt = !sticky.alt
            Cap.Does.Paste -> view.value?.pasteClipboard()
            Cap.Does.Attach -> {}
        }
    }
    Column(Modifier.background(Theme.colors.background)) {
        Line()
        CapStrip(caps.filter { it.does != Cap.Does.Attach || attach != null }) { cap, modifier ->
            val held = when (cap.does) {
                Cap.Does.HoldCtrl -> terminal.sticky.ctrl
                Cap.Does.HoldAlt -> terminal.sticky.alt
                else -> null
            }
            if (cap.does == Cap.Does.Attach && attach != null) {
                Box(modifier) {
                    var open by remember { mutableStateOf(false) }
                    if (sending) {
                        Box(Modifier.size(Theme.size.key).align(Alignment.Center), contentAlignment = Alignment.Center) { Spinner() }
                    } else {
                        CapKey(cap, Modifier.fillMaxWidth(), onPress = { open = true })
                    }
                    Menu(open, onDismiss = { open = false }) { AttachItems(attach) { open = false } }
                }
            } else {
                CapKey(cap, modifier, held) { tap(cap.does) }
            }
        }
    }
}

/** Lays keys out in a row: equal parts of it while each has room, else one after the other to scroll through. */
@Composable
fun CapStrip(caps: List<Cap>, modifier: Modifier = Modifier, key: @Composable (Cap, Modifier) -> Unit) {
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val room = maxWidth - Theme.space.x8 * 2
        val fits = (Theme.size.capLeast + Theme.space.x6) * caps.size - Theme.space.x6 <= room
        Row(
            Modifier
                .fillMaxWidth()
                .then(if (fits) Modifier else Modifier.horizontalScroll(rememberScrollState()))
                .padding(horizontal = Theme.space.x8, vertical = Theme.space.x6),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
        ) {
            for (cap in caps) key(cap, if (fits) Modifier.weight(1f) else Modifier.widthIn(min = Theme.size.key))
        }
    }
}

private const val REPEAT_AFTER_MILLIS = 400L
private const val REPEAT_EVERY_MILLIS = 60L

/** One key; [held] is null for one that does not hold. An arrow repeats while it is pressed. */
@Composable
fun CapKey(cap: Cap, modifier: Modifier = Modifier, held: Boolean? = null, onPress: () -> Unit) {
    val spoken = cap.spoken?.let { stringResource(it) } ?: cap.text
    val haptics = LocalHapticFeedback.current
    val press by rememberUpdatedState {
        haptics.performHapticFeedback(HapticFeedbackType.VirtualKey)
        onPress()
    }
    val scope = rememberCoroutineScope()
    val base = modifier
        .heightIn(min = Theme.size.key)
        .clip(Control)
        .background(if (held == true) Theme.colors.ink else Theme.colors.fill)
    val pressed = if ((cap.does as? Cap.Does.Press)?.repeats == true) {
        base
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown()
                    var repeated = false
                    val repeating = scope.launch {
                        delay(REPEAT_AFTER_MILLIS)
                        while (true) {
                            repeated = true
                            press()
                            delay(REPEAT_EVERY_MILLIS)
                        }
                    }
                    // Cancelled when the row is scrolled instead.
                    val up = waitForUpOrCancellation()
                    repeating.cancel()
                    if (up != null && !repeated) press()
                }
            }
            .semantics {
                role = Role.Button
                onClick {
                    press()
                    true
                }
            }
    } else {
        base.clickable(role = Role.Button, onClick = { press() })
    }
    Box(
        pressed
            .semantics {
                contentDescription = spoken
                if (held != null) toggleableState = ToggleableState(held)
            }
            .padding(horizontal = Theme.space.x2),
        contentAlignment = Alignment.Center,
    ) {
        val color = if (held == true) Theme.colors.background else Theme.colors.ink
        if (cap.icon != null) {
            Icon(painterResource(cap.icon), null, Modifier.size(Theme.size.stepIcon), tint = color)
        } else {
            Text(cap.text, style = Theme.type.buttonSmall, color = color, maxLines = 1, softWrap = false)
        }
    }
}
