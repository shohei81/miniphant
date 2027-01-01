package dev.miniphant.app.ui

import android.view.View
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldDecorator
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.age
import dev.miniphant.app.describeStatus
import dev.miniphant.app.reconnects
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.HubException

/**
 * Sends a screen's commands to a hub. When the hub refuses one, its own
 * explanation ("this device is paired read-only", "no such agent kind") is
 * what the user needs to read, so it is shown on the screen as is.
 */
class Commands(private val scope: CoroutineScope) {
    val refusals = SnackbarHostState()

    /** True while a command is on its way; forms use it to not send twice. */
    var busy by mutableStateOf(false)
        private set

    /** Asks the hub for something a screen shows; null when the hub refused, which is then on screen instead. */
    suspend fun <T> ask(question: suspend () -> T): T? =
        try {
            question()
        } catch (e: HubException) {
            refuse(e)
            null
        }

    fun send(command: suspend () -> Unit) {
        // What was said about the one before is over.
        dismiss()
        scope.launch {
            busy = true
            try {
                command()
            } catch (e: HubException) {
                refuse(e)
            } finally {
                busy = false
            }
        }
    }

    /** Shows [problem] where refusals go, something else the user has to read to get on; [helps] is a button that does what it takes. */
    fun report(problem: String, helps: Pair<String, () -> Unit>? = null) {
        dismiss()
        // Not awaited: the sentence stays up long after the command is over.
        scope.launch {
            if (refusals.showSnackbar(problem, helps?.first) == SnackbarResult.ActionPerformed) helps?.second?.invoke()
        }
    }

    /** What was reported no longer holds. */
    fun dismiss() {
        refusals.currentSnackbarData?.dismiss()
    }

    private fun refuse(refusal: HubException) = report(refusal.message.orEmpty())
}

/** Has a screen reader say [text]: something happened that it does not come to by itself. */
@Suppress("DEPRECATION") // A live region says what is on show, which this is not.
fun View.say(text: String) = announceForAccessibility(text)

@Composable
fun rememberCommands(): Commands {
    val scope = rememberCoroutineScope()
    return remember(scope) { Commands(scope) }
}

internal val Control = RoundedCornerShape(Theme.radius.control)
internal val FieldShape = RoundedCornerShape(Theme.radius.field)
internal val PanelShape = RoundedCornerShape(Theme.radius.panel)
internal val Round = RoundedCornerShape(Theme.radius.ROUND)

// ---------------------------------------------------------------- screens

/**
 * A screen: its bar, what it shows, and the place where a refused command
 * explains itself. With [keyboard] the whole of it stays above the keyboard.
 */
@Composable
fun Page(
    top: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    bottom: @Composable () -> Unit = {},
    commands: Commands? = null,
    keyboard: Boolean = false,
    content: @Composable (PaddingValues) -> Unit,
) {
    Scaffold(
        modifier = if (keyboard) modifier.imePadding() else modifier,
        topBar = top,
        bottomBar = bottom,
        snackbarHost = { if (commands != null) Refusals(commands) },
        containerColor = Theme.colors.background,
        contentColor = Theme.colors.ink,
        content = content,
    )
}

/** Whether the keyboard leaves too little room for a screen's bar, as on a phone that is turned. */
@Composable
fun rememberCrowded(): Boolean {
    val ime = WindowInsets.ime
    val density = LocalDensity.current
    val window = LocalWindowInfo.current
    val crowded by remember(ime, density, window) {
        derivedStateOf {
            val keyboard = ime.getBottom(density)
            keyboard > 0 && window.containerSize.height - keyboard < with(density) { Theme.size.overKeyboard.toPx() }
        }
    }
    return crowded
}

/**
 * What stands over a screen: something at the left, the title in the middle
 * of the screen as long as it fits there, and something at the right.
 */
@Composable
fun Header(
    leading: @Composable () -> Unit,
    trailing: @Composable () -> Unit = {},
    /** What a screen reader calls the screen when it comes. */
    pane: String? = null,
    title: @Composable () -> Unit = {},
) {
    Layout(
        contents = listOf(leading, title, trailing),
        modifier = Modifier
            .semantics {
                if (pane != null) paneTitle = pane
                // Before a list that reaches up under it.
                isTraversalGroup = true
                traversalIndex = -1f
            }
            .fillMaxWidth()
            // What is scrolled goes away under it.
            .background(Theme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
            .heightIn(min = Theme.size.topBar)
            .padding(horizontal = Theme.space.x16, vertical = Theme.space.x6),
    ) { (leads, titles, trails), constraints ->
        val loose = constraints.copy(minWidth = 0, minHeight = 0)
        val lead = leads.firstOrNull()?.measure(loose)
        val trail = trails.firstOrNull()?.measure(loose)
        val gap = Theme.space.x8.roundToPx()
        val left = lead?.let { it.width + gap } ?: 0
        val right = trail?.let { it.width + gap } ?: 0
        val name = titles.firstOrNull()?.measure(loose.copy(maxWidth = (constraints.maxWidth - left - right).coerceAtLeast(0)))
        val height = maxOf(constraints.minHeight, lead?.height ?: 0, trail?.height ?: 0, name?.height ?: 0)
        layout(constraints.maxWidth, height) {
            lead?.placeRelative(0, (height - lead.height) / 2)
            trail?.placeRelative(constraints.maxWidth - trail.width, (height - trail.height) / 2)
            if (name != null) {
                val x = ((constraints.maxWidth - name.width) / 2).coerceIn(left, maxOf(left, constraints.maxWidth - right - name.width))
                name.placeRelative(x, (height - name.height) / 2)
            }
        }
    }
}

/** Buttons that belong together, in one capsule. */
@Composable
fun Capsule(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Row(modifier.clip(Round).background(Theme.colors.fill), verticalAlignment = Alignment.CenterVertically, content = content)
}

/** The way back, alone in its capsule. */
@Composable
fun BackButton(onBack: () -> Unit, @DrawableRes icon: Int = R.drawable.ic_arrow_left) {
    Capsule { IconAction(icon, stringResource(if (icon == R.drawable.ic_x) R.string.close else R.string.back), onBack) }
}

/**
 * The bar of a screen reached from somewhere: the way back, what it is, and
 * what can be done with it in a capsule. Its place goes to what is written
 * where the keyboard leaves too little.
 */
@Composable
fun DetailBar(
    title: String,
    onBack: () -> Unit,
    second: String? = null,
    @DrawableRes backIcon: Int = R.drawable.ic_arrow_left,
    mark: (@Composable () -> Unit)? = null,
    actions: (@Composable RowScope.() -> Unit)? = null,
) {
    if (rememberCrowded()) return
    Header(
        leading = { BackButton(onBack, backIcon) },
        trailing = { if (actions != null) Capsule(content = actions) },
        pane = title,
    ) {
        Column(Modifier.semantics(mergeDescendants = true) { heading() }, horizontalAlignment = Alignment.CenterHorizontally) {
            Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x6), verticalAlignment = Alignment.CenterVertically) {
                mark?.invoke()
                Text(
                    title,
                    style = Theme.type.barTitle,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (!second.isNullOrEmpty()) {
                Text(
                    second,
                    style = Theme.type.label,
                    color = Theme.colors.secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** Two pages behind one switch of icons; exactly one is shown. */
@Composable
fun <T> IconSwitch(entries: List<T>, selected: T, onSelect: (T) -> Unit, icon: (T) -> Int, label: @Composable (T) -> String) {
    Row(
        Modifier.clip(Round).background(Theme.colors.fill).padding(Theme.space.x4).selectableGroup(),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x2),
    ) {
        for (entry in entries) {
            val chosen = entry == selected
            val name = label(entry)
            Box(
                Modifier
                    .size(Theme.size.switchIcon, Theme.size.send)
                    .clip(Round)
                    .background(if (chosen) Theme.colors.fillPressed else Color.Transparent)
                    .selectable(chosen, role = Role.Tab) { onSelect(entry) }
                    .semantics { contentDescription = name },
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    painterResource(icon(entry)),
                    null,
                    Modifier.size(Theme.size.rowIcon),
                    tint = if (chosen) Theme.colors.ink else Theme.colors.tertiary,
                )
            }
        }
    }
}

/** A few words to choose between, as wide as the page. */
@Composable
fun <T> Segments(entries: List<T>, selected: T, onSelect: (T) -> Unit, modifier: Modifier = Modifier, label: @Composable (T) -> String) {
    val haptics = LocalHapticFeedback.current
    Row(
        modifier
            .fillMaxWidth()
            .height(IntrinsicSize.Min)
            .clip(FieldShape)
            .background(Theme.colors.fill)
            .padding(Theme.space.x4)
            .selectableGroup(),
    ) {
        for (entry in entries) {
            val chosen = entry == selected
            Box(
                Modifier
                    .weight(1f)
                    .fillMaxHeight()
                    .heightIn(min = Theme.size.switchPart)
                    .clip(Control)
                    .background(if (chosen) Theme.colors.fillPressed else Color.Transparent)
                    .selectable(chosen, role = Role.Tab) {
                        haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
                        onSelect(entry)
                    }
                    .padding(horizontal = Theme.space.x8, vertical = Theme.space.x6),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label(entry),
                    style = if (chosen) Theme.type.buttonSmall else Theme.type.second,
                    color = if (chosen) Theme.colors.ink else Theme.colors.secondary,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

/** Where a hub's refusal is read: one sentence, in the colour of things that failed. */
@Composable
private fun Refusals(commands: Commands) {
    SnackbarHost(commands.refusals) { refusal ->
        val shape = RoundedCornerShape(Theme.radius.panel)
        val helps = refusal.visuals.actionLabel
        Column(
            Modifier
                .padding(Theme.space.x16)
                .fillMaxWidth()
                .clip(shape)
                .background(Theme.colors.raised)
                .border(Theme.size.line, Theme.colors.line, shape)
                .padding(horizontal = Theme.space.x16, vertical = Theme.space.x12)
                .semantics { liveRegion = LiveRegionMode.Polite },
            verticalArrangement = Arrangement.spacedBy(Theme.space.x8),
        ) {
            Text(refusal.visuals.message, style = Theme.type.second, color = if (helps == null) Theme.colors.danger else Theme.colors.ink)
            if (helps != null) PillButton(helps, refusal::performAction, small = true)
        }
    }
}

// ---------------------------------------------------------------- marks

/** What a row says about its state. The default state has no mark. */
enum class Mark(@param:StringRes val spoken: Int?) {
    None(null),
    Working(R.string.mark_working),

    /** It waits for the user: the one thing the attention colour is for. */
    Waiting(R.string.mark_waiting),

    /** Finished, and not looked at since. */
    Finished(R.string.mark_finished),
}

/** The trailing slot of a row. It is as wide with a mark as without, and says what the mark means. */
@Composable
fun MarkSlot(mark: Mark, modifier: Modifier = Modifier) {
    val spoken = mark.spoken?.let { stringResource(it) }
    Box(
        modifier
            .size(Theme.size.markSlot)
            .then(if (spoken != null) Modifier.semantics { contentDescription = spoken } else Modifier),
        contentAlignment = Alignment.Center,
    ) {
        when (mark) {
            Mark.None -> {}
            Mark.Working -> Spinner()
            Mark.Waiting -> Dot(Theme.colors.attention)
            Mark.Finished -> Dot(Theme.colors.ink)
        }
    }
}

@Composable
fun Dot(color: Color, modifier: Modifier = Modifier, size: Dp = Theme.size.mark) {
    Box(modifier.size(size).background(color, CircleShape))
}

private const val TURN_MILLIS = 900

/** Something is going on. Its motion is the signal, so it has no colour. */
@Composable
fun Spinner(modifier: Modifier = Modifier) {
    val track = Theme.colors.fillPressed
    val arc = Theme.colors.secondary
    val turn by rememberInfiniteTransition().animateFloat(
        initialValue = 0f,
        targetValue = 360f,
        animationSpec = infiniteRepeatable(tween(TURN_MILLIS, easing = LinearEasing)),
    )
    Canvas(modifier.size(Theme.size.spinner)) {
        val stroke = Theme.size.spinnerStroke.toPx()
        drawCircle(track, radius = (size.minDimension - stroke) / 2, style = Stroke(stroke))
        drawArc(
            arc,
            startAngle = turn - 90f,
            sweepAngle = 90f,
            useCenter = false,
            topLeft = Offset(stroke / 2, stroke / 2),
            size = Size(size.width - stroke, size.height - stroke),
            style = Stroke(stroke, cap = StrokeCap.Round),
        )
    }
}

// ---------------------------------------------------------------- lists

/**
 * A name, a second line, and one trailing slot, holding the mark or, when
 * there is none, the age of the last activity. [leading] is what the row
 * begins with. The name of a [pinned] one has a pin after it. A [note] stands
 * in place of the age, and before the slot how many [subagents] are at work.
 */
@Composable
fun ListRow(
    title: String,
    second: String?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    mark: Mark = Mark.None,
    activeAt: ULong? = null,
    strong: Boolean = false,
    pinned: Boolean = false,
    note: String? = null,
    subagents: Int = 0,
    titleLines: Int = 1,
    highlight: Highlight? = null,
    onLongClick: Pair<String, () -> Unit>? = null,
    leading: (@Composable () -> Unit)? = null,
) {
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = Theme.size.sessionRow)
            .combinedClickable(
                onLongClickLabel = onLongClick?.first,
                onLongClick = onLongClick?.second,
                onClick = onClick,
            )
            .padding(horizontal = Theme.space.x16, vertical = Theme.space.x8),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        leading?.invoke()
        Column(Modifier.weight(1f)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x4), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    highlighted(AnnotatedString(title), highlight),
                    Modifier.weight(1f, fill = false),
                    style = if (strong) Theme.type.strong else Theme.type.body,
                    maxLines = titleLines,
                    overflow = TextOverflow.Ellipsis,
                )
                if (pinned) {
                    Icon(painterResource(R.drawable.ic_pin), stringResource(R.string.pinned), Modifier.size(Theme.size.smallIcon), tint = Theme.colors.tertiary)
                }
            }
            if (!second.isNullOrEmpty()) {
                Text(
                    second,
                    style = Theme.type.second,
                    color = Theme.colors.secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (subagents > 0) {
            val spoken = pluralStringResource(R.plurals.subagents_count, subagents, subagents)
            Row(
                Modifier.clearAndSetSemantics { contentDescription = spoken },
                horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(painterResource(R.drawable.ic_bot), null, Modifier.size(Theme.size.smallIcon), tint = Theme.colors.tertiary)
                SubagentCount(subagents)
            }
        }
        val told = note ?: activeAt?.let { LocalResources.current.age(System.currentTimeMillis() / 1000 - it.toLong()) }
        if (mark == Mark.None && told != null) {
            Text(
                told,
                style = Theme.type.label,
                color = Theme.colors.tertiary,
                maxLines = 1,
            )
        } else if (mark != Mark.None) {
            MarkSlot(mark)
        }
    }
}

/** The name of a section of a page, quiet, on the rail of the text in its cards. */
@Composable
fun SectionHeader(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        modifier
            .fillMaxWidth()
            .padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x8)
            .semantics { heading() },
        style = Theme.type.label,
        color = Theme.colors.secondary,
    )
}

/**
 * A line of lesser text: a hint, or that there is nothing. It stands on the rail of
 * the rows unless [rail] says where the text around it stands.
 */
@Composable
fun Note(text: String, modifier: Modifier = Modifier, rail: Dp = Theme.space.x16) {
    Text(
        text,
        modifier.fillMaxWidth().padding(horizontal = rail, vertical = Theme.space.x8),
        style = Theme.type.second,
        color = Theme.colors.secondary,
    )
}

/** What failed, in one sentence, under the thing that failed. */
@Composable
fun Problem(text: String, modifier: Modifier = Modifier, rail: Dp = Theme.space.x16) {
    Text(
        text,
        modifier.fillMaxWidth().padding(horizontal = rail, vertical = Theme.space.x8),
        style = Theme.type.second,
        color = Theme.colors.danger,
    )
}

/**
 * What [commands] reported, as a line of the page it is in, which gives no
 * place to what floats: for a page whose lower end is needed. It stands until
 * it no longer holds.
 */
@Composable
fun Reported(commands: Commands) {
    val reported = commands.refusals.currentSnackbarData ?: return
    val helps = reported.visuals.actionLabel
    val spoken = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
    if (helps == null) return Problem(reported.visuals.message, spoken)
    Column(Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, bottom = Theme.space.x8)) {
        Note(reported.visuals.message, spoken, rail = Theme.size.none)
        PillButton(helps, reported::performAction, small = true)
    }
}

/** Why nothing comes from [machine] now: it is being connected to, or something has to be done first. */
@Composable
fun Away(machine: MachineState, modifier: Modifier = Modifier) {
    val text = machine.describeStatus(LocalResources.current)
    if (machine.reconnects) Loading(text, modifier) else Problem(text, modifier)
}

/** A line that is being waited for, with the spinner leading it. */
@Composable
fun Loading(text: String, modifier: Modifier = Modifier, rail: Dp = Theme.space.x16, tight: Boolean = false) {
    Row(
        modifier.fillMaxWidth().padding(horizontal = rail, vertical = if (tight) Theme.size.none else Theme.space.x8),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Spinner()
        Text(text, style = Theme.type.second, color = Theme.colors.secondary)
    }
}

/** Why the controls next to it are switched off. */
@Composable
fun ReadOnlyLine(modifier: Modifier = Modifier, rail: Dp = Theme.space.x16) {
    Note(stringResource(R.string.read_only), modifier, rail)
}

/** Nothing here: one short line, what to do about it, and at most one button that does. */
@Composable
fun EmptyState(
    text: String,
    modifier: Modifier = Modifier,
    hint: String? = null,
    @DrawableRes icon: Int? = null,
    action: (@Composable () -> Unit)? = null,
) {
    Column(
        modifier.fillMaxSize().padding(Theme.space.x32),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x12, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (icon != null) Icon(painterResource(icon), null, Modifier.size(Theme.size.emptyIcon), tint = Theme.colors.tertiary)
        if (hint != null) {
            Text(text, style = Theme.type.strong, textAlign = TextAlign.Center)
            Text(hint, style = Theme.type.second, color = Theme.colors.secondary, textAlign = TextAlign.Center)
        } else {
            Text(text, style = Theme.type.second, color = Theme.colors.secondary, textAlign = TextAlign.Center)
        }
        action?.invoke()
    }
}

/** As wide as [width] is for text of the usual size: it grows with the text in it. */
@Composable
fun Modifier.textWidth(width: Dp): Modifier = width(width * LocalDensity.current.fontScale)

@Composable
fun Line(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().height(with(LocalDensity.current) { 1.toDp() }).background(Theme.colors.line))
}

/** Between two halves of the screen. */
@Composable
fun VerticalLine() {
    Box(Modifier.fillMaxHeight().width(with(LocalDensity.current) { 1.toDp() }).background(Theme.colors.line))
}

// ---------------------------------------------------------------- controls

enum class ButtonKind {
    /** On a fill. */
    Default,

    /** On the accent: the one thing the user most likely came to do. At most one per view. */
    Primary,

    /** It ends, deletes or refuses something: on a fill, said in danger. */
    Danger,

    /** Something lesser that can also be done: the label alone, in the colour of second lines. */
    Plain,
}

/**
 * A button with a label, led by [icon] where it has one. Long labels wrap:
 * some are an agent's own words. Switched off, it keeps its colours at half
 * strength.
 */
@Composable
fun PillButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    kind: ButtonKind = ButtonKind.Default,
    enabled: Boolean = true,
    small: Boolean = false,
    height: Dp = if (small) Theme.size.buttonSmall else Theme.size.button,
    spoken: String? = null,
    @DrawableRes icon: Int? = null,
) {
    val colors = Theme.colors
    val (container, content) = if (!enabled) {
        (if (kind == ButtonKind.Plain) Color.Transparent else colors.fill) to colors.tertiary
    } else when (kind) {
        ButtonKind.Plain -> Color.Transparent to colors.secondary
        ButtonKind.Default -> colors.fill to colors.ink
        ButtonKind.Primary -> colors.accent to colors.onAccent
        ButtonKind.Danger -> colors.fill to colors.danger
    }
    Row(
        modifier
            .heightIn(min = height)
            .clip(FieldShape)
            .background(container)
            .clickable(
                interactionSource = null,
                indication = ripple(color = content),
                enabled = enabled,
                role = Role.Button,
                onClick = onClick,
            )
            .padding(horizontal = if (kind == ButtonKind.Plain) Theme.space.x6 else Theme.space.x16, vertical = Theme.space.x8)
            .then(if (spoken != null) Modifier.semantics { contentDescription = spoken } else Modifier),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(painterResource(icon), null, Modifier.size(if (small) Theme.size.stepIcon else Theme.size.rowIcon), tint = content)
        Text(
            text,
            Modifier.weight(1f, fill = false),
            style = if (small) Theme.type.buttonSmall else Theme.type.button,
            color = content,
            textAlign = TextAlign.Center,
        )
    }
}

/**
 * A button that is only an icon, named by [label] for a screen reader.
 * [dimmed] makes it look switched off while it still answers a tap, for the
 * button that has to say why it does nothing.
 */
@Composable
fun IconAction(
    @DrawableRes icon: Int,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    dimmed: Boolean = false,
    tint: Color = Theme.colors.ink,
    small: Boolean = false,
) {
    Box(
        modifier
            .size(Theme.size.iconButton)
            .clip(Round)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            painterResource(icon),
            label,
            Modifier.size(if (small) Theme.size.stepIcon else Theme.size.icon),
            tint = if (enabled && !dimmed) tint else Theme.colors.tertiary,
        )
    }
}

/** One of a few things to narrow a list down with. The chosen one sits on a fill. */
@Composable
fun Chip(
    text: String?,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    @DrawableRes trailing: Int? = null,
    spoken: String? = null,
) {
    Row(
        modifier
            .heightIn(min = Theme.size.chip)
            .clip(Round)
            .then(if (selected) Modifier.background(Theme.colors.fill) else Modifier.border(Theme.size.outline, Theme.colors.line, Round))
            .selectable(selected, role = Role.Tab, onClick = onClick)
            .padding(horizontal = Theme.space.x12, vertical = Theme.space.x4)
            .then(if (spoken != null) Modifier.semantics { contentDescription = spoken } else Modifier),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val color = if (selected) Theme.colors.ink else Theme.colors.secondary
        if (icon != null) Icon(painterResource(icon), null, Modifier.size(Theme.size.smallIcon), tint = color)
        if (text != null) Text(text, style = if (selected) Theme.type.buttonSmall else Theme.type.second, color = color, maxLines = 1)
        if (trailing != null) Icon(painterResource(trailing), null, Modifier.size(Theme.space.x14), tint = color)
    }
}

/** How a switch looks. What it switches belongs to the row it is in, which is what gets tapped. */
@Composable
fun Toggle(checked: Boolean, modifier: Modifier = Modifier) {
    Box(
        modifier
            .size(Theme.size.switchWidth, Theme.size.switchHeight)
            .clip(Round)
            .background(if (checked) Theme.colors.accent else Theme.colors.fillPressed)
            .then(if (checked) Modifier else Modifier.border(Theme.size.chosenLine, Theme.colors.tertiary, Round))
            .padding(horizontal = if (checked) Theme.space.x4 else Theme.space.x8),
        contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        Box(
            Modifier
                .size(if (checked) Theme.size.knob else Theme.size.knobOff)
                .background(if (checked) Theme.colors.onAccent else Theme.colors.tertiary, CircleShape),
        )
    }
}

// ---------------------------------------------------------------- menus

@Composable
fun Menu(
    expanded: Boolean,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    offset: DpOffset = DpOffset.Zero,
    content: @Composable ColumnScope.() -> Unit,
) {
    // A window of its own begins with Android's text size; the app's comes along.
    val density = LocalDensity.current
    DropdownMenu(
        expanded = expanded && !LocalLocked.current,
        onDismissRequest = onDismiss,
        modifier = modifier.widthIn(min = Theme.size.menu),
        offset = offset,
        shape = RoundedCornerShape(Theme.radius.panel),
        containerColor = Theme.colors.raised,
        tonalElevation = Theme.size.none,
        shadowElevation = Theme.size.menuShadow,
        border = BorderStroke(Theme.size.line, Theme.colors.line),
        content = { CompositionLocalProvider(LocalDensity provides density) { content() } },
    )
}

/** What a menu offers, led by its icon or [leading]; [danger] is for what ends something, [quiet] for what cannot be had as it is. [note] stands at the right. */
@Composable
fun MenuItem(
    text: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    second: String? = null,
    @DrawableRes icon: Int? = null,
    danger: Boolean = false,
    chosen: Boolean = false,
    quiet: Boolean = false,
    note: String? = null,
    leading: (@Composable () -> Unit)? = null,
    value: (@Composable () -> Unit)? = null,
) {
    DropdownMenuItem(
        text = {
            Column {
                Text(text, style = Theme.type.body)
                if (second != null) Text(second, style = Theme.type.label, color = Theme.colors.secondary)
            }
        },
        leadingIcon = leading ?: icon?.let { { Icon(painterResource(it), null, Modifier.size(Theme.size.rowIcon)) } },
        trailingIcon = if (chosen || note != null) {
            {
                Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8), verticalAlignment = Alignment.CenterVertically) {
                    if (note != null) Text(note, Modifier.widthIn(max = Theme.size.value), style = Theme.type.second, color = Theme.colors.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (chosen) Icon(painterResource(R.drawable.ic_check), stringResource(R.string.chosen), Modifier.size(Theme.size.rowIcon))
                }
            }
        } else {
            value
        },
        onClick = onClick,
        modifier = Modifier.heightIn(min = Theme.size.menuItem),
        enabled = enabled,
        contentPadding = PaddingValues(horizontal = Theme.space.x18, vertical = Theme.space.x6),
        colors = MenuDefaults.itemColors(
            textColor = if (danger) Theme.colors.danger else if (quiet) Theme.colors.tertiary else Theme.colors.ink,
            leadingIconColor = if (danger) Theme.colors.danger else Theme.colors.secondary,
            trailingIconColor = Theme.colors.ink,
            disabledTextColor = Theme.colors.tertiary,
            disabledLeadingIconColor = Theme.colors.tertiary,
        ),
    )
}

/** Names the items under it. */
@Composable
fun MenuLabel(text: String) {
    Text(
        text,
        Modifier.padding(horizontal = Theme.space.x12, vertical = Theme.space.x8),
        style = Theme.type.label,
        color = Theme.colors.secondary,
    )
}

/** A row of a card that opens a [wide] or a usual menu to choose from; it shows what is chosen. */
@Composable
fun SelectRow(
    label: String,
    value: String,
    @DrawableRes icon: Int,
    second: String? = null,
    mark: (@Composable () -> Unit)? = null,
    wide: Boolean = false,
    content: @Composable ColumnScope.(close: () -> Unit) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    SettingsRow(label, icon = icon, second = second, onClick = { open = true }) {
        Box {
            Selected(value, mark)
            Menu(open, onDismiss = { open = false }, if (wide) Modifier.width(Theme.size.menuWide) else Modifier) { content { open = false } }
        }
    }
}

/** What is chosen in a row that offers others. */
@Composable
fun Selected(value: String, mark: (@Composable () -> Unit)? = null) {
    Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x6), verticalAlignment = Alignment.CenterVertically) {
        mark?.invoke()
        Text(value, Modifier.widthIn(max = Theme.size.value), style = Theme.type.step, color = Theme.colors.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Icon(painterResource(R.drawable.ic_chevrons_up_down), null, Modifier.size(Theme.size.smallIcon), tint = Theme.colors.tertiary)
    }
}

// ---------------------------------------------------------------- fields

/** The body of a screen that is filled in: its fields one under the other, scrolling as one. */
@Composable
fun Form(padding: PaddingValues, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier
            .fillMaxSize()
            .padding(padding)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = Theme.space.x16, vertical = Theme.space.x12),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x20),
        content = content,
    )
}

/** A sentence between the fields of a form, on the rail of their labels; a [problem] is what failed. */
@Composable
fun FormText(text: String, modifier: Modifier = Modifier, problem: Boolean = false) {
    Text(
        text,
        modifier.padding(horizontal = Theme.space.x16),
        style = Theme.type.label,
        color = if (problem) Theme.colors.danger else Theme.colors.secondary,
    )
}

/** A label above something to fill in, and under it a hint, or what is wrong with what was filled in. */
@Composable
fun Labelled(
    label: String,
    modifier: Modifier = Modifier,
    hint: String? = null,
    problem: String? = null,
    /** The field says its label itself to a screen reader. */
    named: Boolean = false,
    field: @Composable () -> Unit,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Theme.space.x6)) {
        Text(label, if (named) Modifier.clearAndSetSemantics {} else Modifier, style = Theme.type.label, color = Theme.colors.secondary)
        field()
        (problem ?: hint)?.let {
            Text(
                it,
                if (problem != null) Modifier.semantics { liveRegion = LiveRegionMode.Polite } else Modifier,
                style = Theme.type.label,
                color = if (problem != null) Theme.colors.danger else Theme.colors.secondary,
            )
        }
    }
}

@Composable
private fun FieldBox(minHeight: Dp = Theme.size.field, content: @Composable () -> Unit) {
    Box(
        Modifier
            .fillMaxWidth()
            .heightIn(min = minHeight)
            .background(Theme.colors.fill, FieldShape)
            .padding(horizontal = Theme.space.x12, vertical = Theme.space.x10),
        contentAlignment = if (minHeight > Theme.size.field) Alignment.TopStart else Alignment.CenterStart,
    ) {
        content()
    }
}

/** What an empty field takes. A screen reader has it from the field's name. */
@Composable
fun Placeholder(text: String) {
    Text(
        text,
        Modifier.clearAndSetSemantics {},
        style = Theme.type.body,
        color = Theme.colors.tertiary,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

/** A text field under its [label]. */
@Composable
fun Field(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    hint: String? = null,
    enabled: Boolean = true,
    readOnly: Boolean = false,
    placeholder: String? = null,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    singleLine: Boolean = true,
    minLines: Int = 1,
) {
    val state = rememberText(value, onValueChange)
    Labelled(label, modifier.alpha(if (enabled) 1f else Theme.DIMMED), hint, named = true) {
        BasicTextField(
            state = state,
            modifier = Modifier.fillMaxWidth().semantics { contentDescription = label },
            enabled = enabled,
            readOnly = readOnly,
            textStyle = Theme.type.body.copy(color = Theme.colors.ink),
            keyboardOptions = keyboardOptions,
            lineLimits = if (singleLine) TextFieldLineLimits.SingleLine else TextFieldLineLimits.MultiLine(minLines),
            cursorBrush = SolidColor(Theme.colors.accent),
            decorator = TextFieldDecorator { inner ->
                FieldBox {
                    if (state.text.isEmpty() && placeholder != null) Placeholder(placeholder)
                    inner()
                }
            },
        )
    }
}

/**
 * A field's own state for text that its screen holds as a string: what is
 * typed goes to the screen, and what the screen sets, such as nothing after
 * a message was sent, replaces what was typed.
 */
@Composable
internal fun rememberText(value: String, onValueChange: (String) -> Unit): TextFieldState {
    val state = remember { TextFieldState(value) }
    val report by rememberUpdatedState(onValueChange)
    // What the screen was last told, and what it was told that has yet to
    // come back as its value: those are echoes, not the screen's own doing.
    val told = remember { ArrayDeque<String>() }
    val last = remember { Ref<String>().also { it.value = value } }
    LaunchedEffect(value) {
        val echo = told.indexOf(value)
        if (echo >= 0) {
            repeat(echo + 1) { told.removeFirst() }
        } else if (state.text.toString() != value) {
            told.clear()
            last.value = value
            state.setTextAndPlaceCursorAtEnd(value)
        }
    }
    LaunchedEffect(state) {
        snapshotFlow { state.text.toString() }.collect { text ->
            if (text != last.value) {
                last.value = text
                told += text
                report(text)
            }
        }
    }
    return state
}

/** A field that looks for something in the list under it, with the way to empty it. */
@Composable
fun SearchField(value: String, onValueChange: (String) -> Unit, placeholder: String, modifier: Modifier = Modifier) {
    val state = rememberText(value, onValueChange)
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = Theme.size.field)
            .clip(FieldShape)
            .background(Theme.colors.fill)
            .padding(start = Theme.space.x12),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x10),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.ic_search), null, Modifier.size(Theme.size.stepIcon), tint = Theme.colors.tertiary)
        BasicTextField(
            state = state,
            modifier = Modifier.weight(1f).semantics { contentDescription = placeholder },
            textStyle = Theme.type.body.copy(color = Theme.colors.ink),
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                imeAction = ImeAction.Search,
            ),
            lineLimits = TextFieldLineLimits.SingleLine,
            cursorBrush = SolidColor(Theme.colors.accent),
            decorator = TextFieldDecorator { inner ->
                Box {
                    if (state.text.isEmpty()) Placeholder(placeholder)
                    inner()
                }
            },
        )
        if (value.isNotEmpty()) IconAction(R.drawable.ic_x, stringResource(R.string.search_clear), onClick = { onValueChange("") })
    }
}

/** A field without a label; its [placeholder] says what it takes. */
@Composable
fun PlainField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    minHeight: Dp = Theme.size.field,
    singleLine: Boolean = true,
    mono: Boolean = false,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
) {
    val state = rememberText(value, onValueChange)
    BasicTextField(
        state = state,
        modifier = modifier.semantics { contentDescription = placeholder },
        textStyle = (if (mono) Theme.type.code else Theme.type.body).copy(color = Theme.colors.ink),
        keyboardOptions = keyboardOptions,
        lineLimits = if (singleLine) TextFieldLineLimits.SingleLine else TextFieldLineLimits.MultiLine(maxHeightInLines = 8),
        cursorBrush = SolidColor(Theme.colors.accent),
        decorator = TextFieldDecorator { inner ->
            FieldBox(minHeight) {
                if (state.text.isEmpty()) Placeholder(placeholder)
                inner()
            }
        },
    )
}

/** A field for something secret: it shows dots and is typed as a password. [end] stands in it at the right. */
@Composable
fun SecretField(
    state: TextFieldState,
    label: String,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    problem: String? = null,
    enabled: Boolean = true,
    end: (@Composable () -> Unit)? = null,
) {
    Labelled(label, modifier.alpha(if (enabled) 1f else Theme.DIMMED), problem = problem, named = true) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = Theme.size.field).background(Theme.colors.fill, FieldShape),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicSecureTextField(
                state = state,
                modifier = Modifier.weight(1f).semantics { contentDescription = label },
                enabled = enabled,
                textStyle = Theme.type.body.copy(color = Theme.colors.ink),
                cursorBrush = SolidColor(Theme.colors.accent),
                decorator = TextFieldDecorator { inner ->
                    Box(Modifier.padding(horizontal = Theme.space.x12, vertical = Theme.space.x10)) {
                        if (state.text.isEmpty() && placeholder != null) Placeholder(placeholder)
                        inner()
                    }
                },
            )
            end?.invoke()
        }
    }
}

// ---------------------------------------------------------------- cards

/**
 * What stands apart from the page: the composer, a question, what is offered,
 * an agent's dialog. One that [floats] over other content has a shadow.
 */
@Composable
fun Panel(
    modifier: Modifier = Modifier,
    floats: Boolean = false,
    color: Color = Theme.colors.raised,
    content: @Composable ColumnScope.() -> Unit,
) {
    val shape = RoundedCornerShape(Theme.radius.panel)
    val alpha = if (Theme.colors.dark) 0.4f else 0.14f
    Column(
        modifier
            .fillMaxWidth()
            .then(if (floats) Modifier.dropShadow(shape, Shadow(radius = 24.dp, color = Color.Black, alpha = alpha, offset = DpOffset(0.dp, 6.dp))) else Modifier)
            .clip(shape)
            .background(color)
            .border(Theme.size.line, Theme.colors.line, shape),
        content = content,
    )
}

/**
 * Text that is to be read exactly as it is: code, JSON, a command, a piece
 * of a terminal. Lines are not wrapped, unless it is prose that [wraps];
 * with [maxHeight] it scrolls.
 */
@Composable
fun Well(
    text: String,
    modifier: Modifier = Modifier,
    maxHeight: Dp = Dp.Unspecified,
    selectable: Boolean = true,
    wraps: Boolean = false,
    /** Whether it wraps where commands and paths may; keys and fingerprints do anywhere. */
    command: Boolean = true,
    highlight: Highlight? = null,
    style: TextStyle = Theme.type.code,
) {
    Box(
        modifier
            .fillMaxWidth()
            .heightIn(max = maxHeight)
            .clip(Control)
            .background(Theme.colors.code),
    ) {
        val breaks = wraps && command && highlight == null
        val body = @Composable {
            LinkText(
                highlighted(linked(AnnotatedString(if (breaks) breaking(text) else text)), highlight),
                Modifier
                    .then(if (breaks) Modifier.readAs(text) else Modifier)
                    .then(if (maxHeight != Dp.Unspecified) Modifier.verticalScroll(rememberScrollState()) else Modifier)
                    .then(if (wraps) Modifier else Modifier.horizontalScroll(rememberScrollState()))
                    .padding(horizontal = Theme.space.x12, vertical = Theme.space.x10),
                style = style,
                softWrap = wraps,
            )
        }
        if (selectable) Selectable(body) else body()
    }
}

// ---------------------------------------------------------------- settings

/** Collects the rows of a [SettingsGroup], so that the group can draw the lines between them. */
class SettingsRows {
    internal val rows = mutableListOf<@Composable () -> Unit>()

    fun row(content: @Composable () -> Unit) {
        rows += content
    }
}

/** Rows that belong together: a name where they need one, and one card split by lines. [footer] explains them all. */
@Composable
fun SettingsGroup(
    label: String?,
    modifier: Modifier = Modifier,
    footer: String? = null,
    /** Where the lines between the rows begin: at their text, beside the icons. */
    inset: Dp = Theme.space.x50,
    rows: SettingsRows.() -> Unit,
) {
    Column(modifier) {
        if (label != null) SectionHeader(label)
        CardOf {
            for ((index, row) in SettingsRows().apply(rows).rows.withIndex()) {
                if (index > 0) Line(Modifier.padding(start = inset))
                row()
            }
        }
        if (footer != null) {
            Text(
                footer,
                Modifier.padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x8),
                style = Theme.type.label,
                color = Theme.colors.secondary,
            )
        }
    }
}

/** A card in a page. */
@Composable
fun CardOf(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val shape = RoundedCornerShape(Theme.radius.panel)
    Column(
        modifier.fillMaxWidth().clip(shape).background(Theme.colors.card).border(Theme.size.line, Theme.colors.line, shape),
        content = content,
    )
}

/**
 * One row of a card: its icon, what it is, optionally a second line, what is
 * chosen now ([value]), and one [control] at the right. One that leads on
 * ([onClick]) and has no control ends in a chevron.
 */
@Composable
fun SettingsRow(
    label: String,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    second: String? = null,
    value: String? = null,
    problem: String? = null,
    secondLines: Int = Int.MAX_VALUE,
    danger: Boolean = false,
    /** The row does something here and now, and says so in the accent. */
    action: Boolean = false,
    enabled: Boolean = true,
    onClick: (() -> Unit)? = null,
    leading: (@Composable () -> Unit)? = null,
    control: (@Composable () -> Unit)? = null,
) {
    Row(
        modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable(enabled = enabled, role = Role.Button, onClick = onClick) else Modifier.semantics(mergeDescendants = true) {})
            .alpha(if (enabled) 1f else Theme.DIMMED)
            .heightIn(min = Theme.size.row)
            .padding(start = Theme.space.x16, end = Theme.space.x14, top = Theme.space.x8, bottom = Theme.space.x8),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x14),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        leading?.invoke()
        val tint = when {
            danger -> Theme.colors.danger
            action -> Theme.colors.accent
            else -> null
        }
        if (icon != null) Icon(painterResource(icon), null, Modifier.size(Theme.size.rowIcon), tint = tint ?: Theme.colors.secondary)
        Column(Modifier.weight(1f)) {
            Text(label, style = Theme.type.body, color = tint ?: Theme.colors.ink)
            if (second != null) {
                Text(
                    second,
                    style = Theme.type.label,
                    color = Theme.colors.secondary,
                    maxLines = secondLines,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (problem != null) Text(problem, style = Theme.type.label, color = Theme.colors.danger)
        }
        if (value != null) {
            Text(
                value,
                Modifier.widthIn(max = Theme.size.value),
                style = Theme.type.step,
                color = Theme.colors.secondary,
                textAlign = TextAlign.End,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (control != null) {
            control()
        } else if (onClick != null && !danger && !action) {
            Icon(painterResource(R.drawable.ic_chevron_right), null, Modifier.size(Theme.size.stepIcon), tint = Theme.colors.tertiary)
        }
    }
}

/** What stands at the end of a row in place of its chevron. */
@Composable
fun EndIcon(@DrawableRes icon: Int, tint: Color = Theme.colors.tertiary, spoken: String? = null) {
    Icon(painterResource(icon), spoken, Modifier.size(Theme.size.stepIcon), tint = tint)
}

/** A setting that is on or off; the whole row switches it. */
@Composable
fun SwitchRow(
    label: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
    @DrawableRes icon: Int? = null,
    second: String? = null,
    enabled: Boolean = true,
    leading: (@Composable () -> Unit)? = null,
) {
    val haptics = LocalHapticFeedback.current
    SettingsRow(
        label,
        Modifier.toggleable(checked, enabled = enabled, role = Role.Switch) {
            haptics.performHapticFeedback(if (it) HapticFeedbackType.ToggleOn else HapticFeedbackType.ToggleOff)
            onChange(it)
        },
        icon = icon,
        second = second,
        enabled = enabled,
        leading = leading,
    ) { Toggle(checked) }
}

/** One of several to choose from in a card; the chosen one has a check. */
@Composable
fun ChoiceRow(
    label: String,
    chosen: Boolean,
    onChoose: () -> Unit,
    second: String? = null,
    leading: (@Composable () -> Unit)? = null,
) {
    SettingsRow(label, Modifier.selectable(chosen, role = Role.RadioButton, onClick = onChoose), second = second, leading = leading) {
        if (chosen) Icon(painterResource(R.drawable.ic_check), null, Modifier.size(Theme.size.rowIcon), tint = Theme.colors.accent)
    }
}

/**
 * Something over the lower part of the screen, pulled away with a finger: a
 * step, an agent's modes, a server's key. [title] stands on top.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LowerSheet(onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    if (LocalLocked.current) return
    val density = LocalDensity.current
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
        shape = RoundedCornerShape(topStart = Theme.radius.panel, topEnd = Theme.radius.panel),
        containerColor = Theme.colors.raised,
        contentColor = Theme.colors.ink,
        tonalElevation = Theme.size.none,
        dragHandle = {
            Box(
                Modifier
                    .padding(top = Theme.space.x8, bottom = Theme.space.x4)
                    .size(Theme.size.handle, Theme.size.handleHeight)
                    .background(Theme.colors.fillPressed, Round),
            )
        },
        content = { CompositionLocalProvider(LocalDensity provides density) { OverPages(onDismiss) { content() } } },
    )
}

/** What a [LowerSheet] is about, led by its icon; what can be done with it stands at the right. */
@Composable
fun SheetTitle(title: String, leading: (@Composable () -> Unit)? = null, trailing: @Composable RowScope.() -> Unit = {}) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = Theme.size.button).padding(start = Theme.space.x16, end = Theme.space.x6),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x10),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        leading?.invoke()
        Text(title, Modifier.weight(1f).semantics { heading() }, style = Theme.type.barTitle)
        Row(content = trailing)
    }
}

// ---------------------------------------------------------------- dialogs

/**
 * A question or a small form over the screen: a title, what it is about,
 * and its buttons as equal parts of one row. [flush] content reaches the
 * edges, for the pickers that bring their own margins.
 */
@Composable
fun Sheet(
    title: String,
    onDismiss: () -> Unit,
    text: String? = null,
    flush: Boolean = false,
    buttons: @Composable RowScope.() -> Unit,
    content: (@Composable () -> Unit)? = null,
) {
    if (LocalLocked.current) return
    val density = LocalDensity.current
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = !flush)) {
        CompositionLocalProvider(LocalDensity provides density) {
            val shape = RoundedCornerShape(Theme.radius.panel)
            val sides = Modifier.padding(horizontal = Theme.space.x20)
            Column(
                Modifier
                    .then(if (flush) Modifier.padding(horizontal = Theme.space.x16) else Modifier)
                    .widthIn(max = Theme.size.sheet)
                    .clip(shape)
                    .background(Theme.colors.raised)
                    .border(Theme.size.line, Theme.colors.line, shape)
                    .verticalScroll(rememberScrollState())
                    .padding(vertical = Theme.space.x20),
                verticalArrangement = Arrangement.spacedBy(Theme.space.x16),
            ) {
                Text(title, sides.semantics { heading() }, style = Theme.type.barTitle)
                if (text != null) Text(text, sides, style = Theme.type.second, color = Theme.colors.secondary)
                if (content != null) Box(if (flush) Modifier else sides) { content() }
                Row(sides, horizontalArrangement = Arrangement.spacedBy(Theme.space.x8), content = buttons)
            }
        }
    }
}

/** Asks before something is ended or deleted. */
@Composable
fun ConfirmDialog(
    title: String,
    text: String,
    confirm: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    Sheet(
        title = title,
        onDismiss = onDismiss,
        text = text,
        buttons = {
            PillButton(stringResource(R.string.cancel), onDismiss, Modifier.weight(1f))
            PillButton(confirm, onConfirm, Modifier.weight(1f), kind = ButtonKind.Danger)
        },
    )
}

// ---------------------------------------------------------------- search

/**
 * A search in what a screen shows. Matches are counted back from the
 * newest, so the first one shown is the latest and text added below does
 * not move the current one. The content searched says how many matches
 * there are in [total].
 */
@Stable
class Search {
    var open by mutableStateOf(false)
        private set
    var query by mutableStateOf("")
        private set

    /** How many matches the content has for [query]. Set by the content. */
    var total by mutableIntStateOf(0)

    /** The current match, counted back from the newest. */
    private var back by mutableIntStateOf(0)

    /** What to look for, while there is something. */
    val looking: String? get() = query.takeIf { open && it.isNotEmpty() }

    /** The current match, counted from the oldest; -1 while there is none. */
    val current: Int get() = if (total == 0) -1 else total - 1 - back.coerceAtMost(total - 1)

    fun show() {
        open = true
    }

    fun close() {
        open = false
        query = ""
        back = 0
    }

    fun find(text: String) {
        query = text
        back = 0
    }

    /** The match before the current one, further up. */
    fun previous() {
        if (total > 0) back = (back.coerceAtMost(total - 1) + 1) % total
    }

    fun next() {
        if (total > 0) back = (back.coerceAtMost(total - 1) - 1 + total) % total
    }

    companion object {
        /** Keeps a search open, with what it looks for, when the activity is made again. */
        val Saver = listSaver<Search, Any>(
            save = { listOf(it.open, it.query, it.back) },
            restore = { saved ->
                Search().apply {
                    open = saved[0] as Boolean
                    query = saved[1] as String
                    back = saved[2] as Int
                }
            },
        )
    }
}

@Composable
fun rememberSearch(): Search = rememberSaveable(saver = Search.Saver) { Search() }

/** Where [query] starts in [text], case aside, one match after the other. */
fun occurrences(text: String, query: String): List<Int> {
    if (query.isEmpty()) return emptyList()
    val found = ArrayList<Int>()
    var at = text.indexOf(query, ignoreCase = true)
    while (at >= 0) {
        found += at
        at = text.indexOf(query, at + query.length, ignoreCase = true)
    }
    return found
}

/**
 * What is looked for in one piece of text, and which of its matches there,
 * counted from the start of the piece, is the current one: -1 for none.
 */
@Immutable
data class Highlight(val query: String, val current: Int = -1) {
    /** The same, for the piece that follows [skipped] matches of this one. */
    fun after(skipped: Int): Highlight = copy(current = current - skipped)
}

/** [text] with every match of [highlight] on the pressed fill, and the current one underlined as well. No colour. */
@Composable
fun highlighted(text: AnnotatedString, highlight: Highlight?): AnnotatedString {
    val fill = Theme.colors.fillPressed
    return remember(text, highlight, fill) {
        val found = highlight?.let { occurrences(text.text, it.query) }.orEmpty()
        if (highlight == null || found.isEmpty()) {
            text
        } else {
            buildAnnotatedString {
                append(text)
                for ((index, start) in found.withIndex()) {
                    val current = index == highlight.current
                    addStyle(
                        SpanStyle(background = fill, textDecoration = if (current) TextDecoration.Underline else null),
                        start,
                        start + highlight.query.length,
                    )
                }
            }
        }
    }
}

/**
 * What takes the place of a [DetailBar] while [search] is open: back closes
 * it, a pill field with how many matches there are, and the ways to the
 * previous and the next match. [placeholder] says how far back the text
 * searched goes.
 */
@Composable
fun SearchBar(search: Search, placeholder: String) {
    val colors = Theme.colors
    val state = rememberText(search.query, search::find)
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val total = search.total
    Row(
        Modifier
            .fillMaxWidth()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
            .heightIn(min = Theme.size.topBar)
            .padding(horizontal = Theme.space.x8, vertical = Theme.space.x6),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconAction(R.drawable.ic_arrow_left, stringResource(R.string.search_close), search::close)
        Row(
            Modifier
                .weight(1f)
                .heightIn(min = Theme.size.field)
                .background(colors.fill, FieldShape)
                .padding(horizontal = Theme.space.x12),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicTextField(
                state = state,
                modifier = Modifier.weight(1f).focusRequester(focus).semantics { contentDescription = placeholder },
                textStyle = Theme.type.body.copy(color = colors.ink),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search, autoCorrectEnabled = false),
                // From the newest match, the keyboard's own button goes further back.
                onKeyboardAction = { search.previous() },
                lineLimits = TextFieldLineLimits.SingleLine,
                cursorBrush = SolidColor(colors.accent),
                decorator = TextFieldDecorator { inner ->
                    Box {
                        if (state.text.isEmpty()) Placeholder(placeholder)
                        inner()
                    }
                },
            )
            if (search.query.isNotEmpty()) {
                Text(
                    if (total == 0) {
                        stringResource(R.string.search_none)
                    } else {
                        stringResource(R.string.search_count, search.current + 1, total)
                    },
                    style = Theme.type.second,
                    color = colors.secondary,
                    maxLines = 1,
                )
            }
        }
        IconAction(R.drawable.ic_chevron_up, stringResource(R.string.search_previous), search::previous, enabled = total > 0)
        IconAction(R.drawable.ic_chevron_down, stringResource(R.string.search_next), search::next, enabled = total > 0)
    }
}
