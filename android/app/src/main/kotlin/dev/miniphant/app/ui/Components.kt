package dev.miniphant.app.ui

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
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldDecorator
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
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
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.Spacer
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.miniphant.app.ApprovalKey
import dev.miniphant.app.BrowserAsk
import dev.miniphant.app.browserAsk
import dev.miniphant.app.HubRepository
import dev.miniphant.app.MachineState
import dev.miniphant.app.R
import dev.miniphant.app.age
import dev.miniphant.app.describeStatus
import dev.miniphant.app.offline
import dev.miniphant.app.looksLikeJpeg
import dev.miniphant.app.pictureSampleSize
import android.graphics.BitmapFactory
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import uniffi.mphant_ffi.Approval
import uniffi.mphant_ffi.ApprovalPicture
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.Status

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

    /** Shows [problem] where refusals go: something else the user has to read to get on. */
    fun report(problem: String) {
        refusals.currentSnackbarData?.dismiss()
        // Not awaited: the sentence stays up long after the command is over.
        scope.launch { refusals.showSnackbar(problem) }
    }

    private fun refuse(refusal: HubException) = report(refusal.message.orEmpty())
}

@Composable
fun rememberCommands(): Commands {
    val scope = rememberCoroutineScope()
    return remember(scope) { Commands(scope) }
}

private val Control = RoundedCornerShape(Theme.radius.control)
private val Round = RoundedCornerShape(Theme.radius.ROUND)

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

/** The bar of a home destination: its name, and what can be started from it. */
@Composable
fun TopBar(title: String, actions: @Composable RowScope.() -> Unit = {}) {
    Bar(startPadding = Theme.space.x20, actions = actions) {
        Text(
            title,
            Modifier.weight(1f).semantics { heading() },
            style = Theme.type.screenTitle,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** The bar of a screen reached from somewhere: the way back, what it is, and what can be done with it. */
@Composable
fun DetailBar(
    title: String,
    onBack: () -> Unit,
    second: String? = null,
    onTitle: Pair<String, () -> Unit>? = null,
    actions: @Composable RowScope.() -> Unit = {},
) {
    Bar(startPadding = Theme.space.x4, actions = actions) {
        IconAction(R.drawable.ic_back, stringResource(R.string.back), onBack)
        // With [onTitle], the title leads on: its label says where.
        Column(
            Modifier.weight(1f).then(
                if (onTitle == null) Modifier else Modifier.clickable(onClickLabel = onTitle.first, onClick = onTitle.second),
            ),
        ) {
            Text(
                title,
                Modifier.semantics { heading() },
                style = Theme.type.barTitle,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (!second.isNullOrEmpty()) {
                Text(
                    second,
                    style = Theme.type.barSecond,
                    color = Theme.colors.secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun Bar(startPadding: Dp, actions: @Composable RowScope.() -> Unit, content: @Composable RowScope.() -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
            .heightIn(min = Theme.size.topBar)
            .padding(start = startPadding, end = Theme.space.x8, top = Theme.space.x6, bottom = Theme.space.x6),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        content()
        actions()
    }
}

/** Where a hub's refusal is read: one sentence, in the colour of things that failed. */
@Composable
private fun Refusals(commands: Commands) {
    SnackbarHost(commands.refusals) { refusal ->
        val shape = RoundedCornerShape(Theme.radius.control)
        Text(
            refusal.visuals.message,
            Modifier
                .padding(Theme.space.x12)
                .fillMaxWidth()
                .clip(shape)
                .background(Theme.colors.background)
                .border(Theme.size.line, Theme.colors.line, shape)
                .padding(horizontal = Theme.space.x16, vertical = Theme.space.x12)
                .semantics { liveRegion = LiveRegionMode.Polite },
            style = Theme.type.second,
            color = Theme.colors.danger,
        )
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

/** How much of something long is done, as a share of a track. */
@Composable
fun ProgressBar(fraction: Float, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(Theme.radius.ROUND)
    Box(modifier.fillMaxWidth().height(Theme.size.progress).clip(shape).background(Theme.colors.fillPressed)) {
        Box(Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).fillMaxHeight().clip(shape).background(Theme.colors.ink))
    }
}

// ---------------------------------------------------------------- lists

/** A name, a second line, and at most one mark. The same height in every state. */
@Composable
fun ListRow(
    title: String,
    second: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    mark: Mark = Mark.None,
) {
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = Theme.size.row)
            .clickable(onClick = onClick)
            .padding(horizontal = Theme.space.x20, vertical = Theme.space.x10),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x14),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = Theme.type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                second,
                style = Theme.type.second,
                color = Theme.colors.secondary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        MarkSlot(mark)
    }
}

/**
 * A row of a list: the name on one line and one trailing slot, holding the
 * mark or, when there is none, the age of the last activity.
 */
@Composable
fun ItemRow(
    title: String,
    activeAt: ULong?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    mark: Mark = Mark.None,
) {
    Row(
        modifier
            .fillMaxWidth()
            .height(Theme.size.itemRow)
            .clickable(onClick = onClick)
            .padding(horizontal = Theme.space.x20),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x14),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, Modifier.weight(1f), style = Theme.type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (mark == Mark.None && activeAt != null) {
            Text(
                age(System.currentTimeMillis() / 1000 - activeAt.toLong()),
                style = Theme.type.second,
                color = Theme.colors.tertiary,
                maxLines = 1,
            )
        } else {
            MarkSlot(mark)
        }
    }
}

@Composable
fun SectionHeader(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        modifier
            .fillMaxWidth()
            .padding(start = Theme.space.x20, end = Theme.space.x20, top = Theme.space.x16, bottom = Theme.space.x4)
            .semantics { heading() },
        style = Theme.type.label,
        color = Theme.colors.secondary,
    )
}

/**
 * What stands above a machine's rows. Its name only where there is more than
 * one machine to tell apart; and whatever keeps the machine from being
 * current, said in a sentence. With [herdr], herdr not running counts.
 */
@Composable
fun MachineHeader(
    machine: MachineState,
    named: Boolean,
    herdr: Boolean = false,
    onPairAgain: (() -> Unit)? = null,
    onLocalNetworkSettings: (() -> Unit)? = null,
) {
    val resources = LocalResources.current
    val down = machine.status !is Status.Connected || (herdr && machine.offline)
    Column {
        if (named) {
            SectionHeader(if (down) stringResource(R.string.machine_named_offline, machine.name) else machine.name)
        }
        when (machine.status) {
            Status.Connecting -> Loading(machine.describeStatus(resources))
            Status.Connected -> if (herdr && machine.offline) Problem(machine.describeStatus(resources))
            // Android refused the local network: the cure is in the app's settings.
            is Status.Retrying -> if (onLocalNetworkSettings != null) {
                Problem(stringResource(R.string.local_network_refused))
                PillButton(
                    stringResource(R.string.open_settings),
                    onLocalNetworkSettings,
                    Modifier.padding(horizontal = Theme.space.x20, vertical = Theme.space.x4),
                    small = true,
                )
            } else {
                Problem(machine.describeStatus(resources))
            }
            is Status.Untrusted -> Problem(machine.describeStatus(resources))
            // Only where pairing again is the cure. A certificate that
            // changed needs a look at the machine first.
            Status.Rejected -> {
                Problem(machine.describeStatus(resources))
                if (onPairAgain != null) {
                    PillButton(
                        stringResource(R.string.pair_again),
                        onPairAgain,
                        Modifier.padding(horizontal = Theme.space.x20, vertical = Theme.space.x4),
                        small = true,
                    )
                }
            }
        }
    }
}

/**
 * A line of lesser text: a hint, or that there is nothing. It stands on the rail of
 * the rows unless [rail] says where the text around it stands.
 */
@Composable
fun Note(text: String, modifier: Modifier = Modifier, rail: Dp = Theme.space.x20) {
    Text(
        text,
        modifier.fillMaxWidth().padding(horizontal = rail, vertical = Theme.space.x8),
        style = Theme.type.second,
        color = Theme.colors.secondary,
    )
}

/** What failed, in one sentence, under the thing that failed. */
@Composable
fun Problem(text: String, modifier: Modifier = Modifier, rail: Dp = Theme.space.x20) {
    Text(
        text,
        modifier.fillMaxWidth().padding(horizontal = rail, vertical = Theme.space.x8),
        style = Theme.type.second,
        color = Theme.colors.danger,
    )
}

/** A line that is being waited for, with the spinner leading it. */
@Composable
fun Loading(text: String, modifier: Modifier = Modifier, rail: Dp = Theme.space.x20) {
    Row(
        modifier.fillMaxWidth().padding(horizontal = rail, vertical = Theme.space.x8),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Spinner()
        Text(text, style = Theme.type.second, color = Theme.colors.secondary)
    }
}

/**
 * Why something could not be done, in the sentence written for it, and
 * beneath it what can be done about it: having it done again, the one
 * [fix] the sentence names, and the technical detail for whoever wants it.
 * None of them is the primary button: a problem is not what the user came
 * for. [waiting] says that it is being done again right now.
 */
@Composable
fun ProblemMessage(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = Theme.type.body,
    enabled: Boolean = true,
    waiting: Boolean = false,
    onRetry: (() -> Unit)? = null,
    fix: String? = null,
    onFix: () -> Unit = {},
    onDetails: (() -> Unit)? = null,
    highlight: Highlight? = null,
) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
        Text(highlighted(AnnotatedString(text), highlight), style = style, color = Theme.colors.danger)
        if (onRetry != null || fix != null || onDetails != null) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (onRetry != null) {
                    PillButton(stringResource(R.string.try_again), onRetry, enabled = enabled, small = true)
                }
                if (fix != null) PillButton(fix, onFix, enabled = enabled, small = true)
                if (onDetails != null) {
                    PillButton(stringResource(R.string.details), onDetails, kind = ButtonKind.Plain, small = true)
                }
                if (waiting) Spinner()
            }
        }
    }
}

/** Why the controls next to it are switched off. */
@Composable
fun ReadOnlyLine(modifier: Modifier = Modifier, rail: Dp = Theme.space.x20) {
    Note(stringResource(R.string.read_only), modifier, rail)
}

/** Nothing here: one short line, and at most one thing to do about it. */
@Composable
fun EmptyState(text: String, modifier: Modifier = Modifier, action: (@Composable () -> Unit)? = null) {
    Column(
        modifier.fillMaxSize().padding(Theme.space.x32),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x16, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(text, style = Theme.type.second, color = Theme.colors.secondary, textAlign = TextAlign.Center)
        action?.invoke()
    }
}

@Composable
fun Line(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().height(with(LocalDensity.current) { 1.toDp() }).background(Theme.colors.line))
}

// ---------------------------------------------------------------- controls

enum class ButtonKind {
    /** On a fill. */
    Default,

    /** In ink: the one thing the user most likely came to do. At most one per view. */
    Primary,

    /** It ends or deletes something. Only ever the confirm button of a confirmation, or the end of a call. */
    Danger,

    /** Something lesser that can also be done: the label alone, in the colour of second lines. */
    Plain,
}

/**
 * A button with a label; or, with [icon], one that shows the icon alone and
 * has [text] as its name. Switched off, it keeps its colours at half strength.
 */
@Composable
fun PillButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    kind: ButtonKind = ButtonKind.Default,
    enabled: Boolean = true,
    small: Boolean = false,
    spoken: String? = null,
    @DrawableRes icon: Int? = null,
) {
    val colors = Theme.colors
    val (container, content) = when (kind) {
        ButtonKind.Default -> colors.fill to colors.ink
        ButtonKind.Primary -> colors.accent to colors.onAccent
        ButtonKind.Danger -> colors.danger to colors.onDanger
        ButtonKind.Plain -> Color.Transparent to colors.secondary
    }
    Box(
        modifier
            .alpha(if (enabled) 1f else Theme.DIMMED)
            .height(if (small) Theme.size.buttonSmall else Theme.size.button)
            .clip(Control)
            .background(container)
            .clickable(
                interactionSource = null,
                indication = ripple(color = content),
                enabled = enabled,
                role = Role.Button,
                onClick = onClick,
            )
            .padding(horizontal = if (kind == ButtonKind.Plain) Theme.size.none else Theme.space.x12)
            .then(if (spoken != null) Modifier.semantics { contentDescription = spoken } else Modifier),
        contentAlignment = Alignment.Center,
    ) {
        if (icon != null) {
            Icon(painterResource(icon), text, Modifier.size(Theme.size.smallIcon), tint = content)
        } else {
            Text(
                text,
                Modifier.padding(horizontal = Theme.space.x4),
                style = if (small) Theme.type.buttonSmall else Theme.type.button,
                color = content,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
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
) {
    Box(
        modifier
            .size(Theme.size.iconButton)
            .clip(Control)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            painterResource(icon),
            label,
            Modifier.size(Theme.size.icon),
            tint = if (enabled && !dimmed) Theme.colors.ink else Theme.colors.tertiary,
        )
    }
}

/** One of a few things to choose between, as text. The chosen one sits on a fill. */
@Composable
fun Chip(
    text: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    role: Role = Role.Tab,
    enabled: Boolean = true,
) {
    val shape = RoundedCornerShape(Theme.radius.tab)
    Box(
        modifier
            .height(Theme.size.tab)
            .clip(shape)
            .background(if (selected) Theme.colors.activeTab else Color.Transparent)
            .then(if (selected) Modifier.border(0.5.dp, Theme.colors.borderStrong, shape) else Modifier)
            .then(if (selected) Modifier.tactileGrain(Theme.colors.dark, alpha = 0.022f) else Modifier)
            .selectable(selected, enabled = enabled, role = role, onClick = onClick)
            .padding(horizontal = Theme.space.x14),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            style = if (selected) Theme.type.buttonSmall else Theme.type.second,
            color = if (selected) Theme.colors.ink else Theme.colors.secondary,
            maxLines = 1,
        )
    }
}

/** Text tabs: exactly one of [entries] is chosen. */
@Composable
fun <T> Tabs(
    entries: List<T>,
    selected: T,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
    label: @Composable (T) -> String,
) {
    Row(
        modifier
            .clip(RoundedCornerShape(Theme.radius.control))
            .background(Theme.colors.tabTray)
            .tactileGrain(Theme.colors.dark, alpha = 0.018f)
            .padding(3.dp)
            .selectableGroup(),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x2),
    ) {
        for (entry in entries) {
            Chip(label(entry), selected = entry == selected, onClick = { onSelect(entry) })
        }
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
            .padding(Theme.space.x2),
        contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        Box(
            Modifier
                .size(Theme.size.knob)
                .shadow(Theme.size.knobShadow, CircleShape)
                .background(if (checked) Theme.colors.onAccent else Theme.colors.onDanger, CircleShape),
        )
    }
}

// ---------------------------------------------------------------- menus

@Composable
fun Menu(
    expanded: Boolean,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    DropdownMenu(
        expanded = expanded,
        onDismissRequest = onDismiss,
        modifier = modifier,
        shape = RoundedCornerShape(Theme.radius.control),
        containerColor = Theme.colors.background,
        tonalElevation = Theme.size.none,
        shadowElevation = Theme.size.menuShadow,
        border = BorderStroke(Theme.size.line, Theme.colors.line),
        content = content,
    )
}

@Composable
fun MenuItem(text: String, onClick: () -> Unit, enabled: Boolean = true, second: String? = null) {
    DropdownMenuItem(
        text = {
            Column {
                Text(text, style = Theme.type.body)
                if (second != null) Text(second, style = Theme.type.label, color = Theme.colors.secondary)
            }
        },
        onClick = onClick,
        enabled = enabled,
        colors = MenuDefaults.itemColors(
            textColor = Theme.colors.ink,
            disabledTextColor = Theme.colors.tertiary,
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

/**
 * Shows the chosen one of several and opens the list of them. Small at the
 * end of a settings row; [wide] as a field of a form.
 */
@Composable
fun Select(
    text: String,
    expanded: Boolean,
    onExpanded: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    wide: Boolean = false,
    enabled: Boolean = true,
    content: @Composable ColumnScope.() -> Unit,
) {
    val shape = RoundedCornerShape(if (wide) Theme.radius.control else Theme.radius.control)
    Box(modifier.alpha(if (enabled) 1f else Theme.DIMMED)) {
        Row(
            Modifier
                .then(if (wide) Modifier.fillMaxWidth() else Modifier)
                .heightIn(min = if (wide) Theme.size.field else Theme.size.select)
                .clip(shape)
                .border(Theme.size.line, Theme.colors.line, shape)
                .clickable(enabled = enabled, role = Role.DropdownList) { onExpanded(true) }
                .padding(start = if (wide) Theme.space.x14 else Theme.space.x10, end = Theme.space.x8),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text,
                if (wide) Modifier.weight(1f) else Modifier,
                style = if (wide) Theme.type.body else Theme.type.second,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Icon(
                painterResource(R.drawable.ic_chevron_down),
                contentDescription = null,
                Modifier.size(Theme.size.smallIcon),
                tint = Theme.colors.secondary,
            )
        }
        Menu(expanded, onDismiss = { onExpanded(false) }, content = content)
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
        verticalArrangement = Arrangement.spacedBy(Theme.space.x16),
        content = content,
    )
}

/** A sentence between the fields of a form, on the rail of their labels; a [problem] is what failed. */
@Composable
fun FormText(text: String, modifier: Modifier = Modifier, problem: Boolean = false) {
    Text(
        text,
        modifier.padding(horizontal = Theme.space.x4),
        style = Theme.type.second,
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
    field: @Composable () -> Unit,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Theme.space.x6)) {
        Text(
            label,
            Modifier.padding(horizontal = Theme.space.x4),
            style = Theme.type.label,
            color = Theme.colors.secondary,
        )
        field()
        (problem ?: hint)?.let {
            Text(
                it,
                Modifier.padding(horizontal = Theme.space.x4),
                style = Theme.type.label,
                color = if (problem != null) Theme.colors.danger else Theme.colors.secondary,
            )
        }
    }
}

@Composable
private fun FieldBox(content: @Composable () -> Unit) {
    val shape = RoundedCornerShape(Theme.radius.control)
    Box(
        Modifier
            .fillMaxWidth()
            .heightIn(min = Theme.size.field)
            .border(Theme.size.line, Theme.colors.line, shape)
            .padding(horizontal = Theme.space.x14, vertical = Theme.space.x12),
        contentAlignment = Alignment.CenterStart,
    ) {
        content()
    }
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
    Labelled(label, modifier.alpha(if (enabled) 1f else Theme.DIMMED), hint) {
        BasicTextField(
            state = state,
            modifier = Modifier.fillMaxWidth().semantics { contentDescription = label },
            enabled = enabled,
            readOnly = readOnly,
            textStyle = Theme.type.body.copy(color = Theme.colors.ink),
            keyboardOptions = keyboardOptions,
            lineLimits = if (singleLine) TextFieldLineLimits.SingleLine else TextFieldLineLimits.MultiLine(minLines),
            cursorBrush = SolidColor(Theme.colors.ink),
            decorator = TextFieldDecorator { inner ->
                FieldBox {
                    if (state.text.isEmpty() && placeholder != null) {
                        Text(placeholder, style = Theme.type.body, color = Theme.colors.tertiary, maxLines = 1)
                    }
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
private fun rememberText(value: String, onValueChange: (String) -> Unit): TextFieldState {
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

/** A field for something secret: it shows dots and is typed as a password. */
@Composable
fun SecretField(
    state: TextFieldState,
    label: String,
    modifier: Modifier = Modifier,
    hint: String? = null,
    problem: String? = null,
) {
    Labelled(label, modifier, hint, problem) {
        BasicSecureTextField(
            state = state,
            modifier = Modifier.fillMaxWidth().semantics { contentDescription = label },
            textStyle = Theme.type.body.copy(color = Theme.colors.ink),
            cursorBrush = SolidColor(Theme.colors.ink),
            decorator = TextFieldDecorator { inner -> FieldBox { inner() } },
        )
    }
}

/**
 * Where something is said to a bot or typed to an agent: one raised card
 * with the lift shadow. On top the field; under it the control row: `+`
 * with [more] at the left, then [leading] (a permission switch), [trailing]
 * (model and effort) at the right, and the round button. It sends; while a
 * turn runs and there is nothing to send, [onStop] is given and it stops
 * the turn instead, in the same place and size. A [compact] one, such as a
 * browser's address, is the field and the button on one row.
 */
@Composable
fun Composer(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    onSend: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onStop: (() -> Unit)? = null,
    maxLines: Int = 10,
    compact: Boolean = false,
    more: List<ComposerAction> = emptyList(),
    leading: @Composable RowScope.() -> Unit = {},
    trailing: @Composable RowScope.() -> Unit = {},
) {
    val colors = Theme.colors
    val state = rememberText(value, onValueChange)
    val shape = RoundedCornerShape(Theme.radius.composer)
    val stops = onStop != null && value.isBlank()
    val ready = enabled && (stops || value.isNotBlank())
    val field = @Composable { fieldModifier: Modifier ->
        BasicTextField(
            state = state,
            modifier = fieldModifier,
            enabled = enabled,
            textStyle = Theme.type.body.copy(color = colors.ink),
            lineLimits = if (maxLines == 1) TextFieldLineLimits.SingleLine else TextFieldLineLimits.MultiLine(maxHeightInLines = maxLines),
            cursorBrush = SolidColor(colors.ink),
            decorator = TextFieldDecorator { inner ->
                Box {
                    if (state.text.isEmpty()) {
                        Text(
                            placeholder,
                            style = Theme.type.body,
                            color = colors.tertiary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    inner()
                }
            },
        )
    }
    val send = @Composable {
        Box(
            Modifier
                .size(Theme.size.send)
                .clip(CircleShape)
                .background(if (ready) colors.accent else colors.fill)
                .clickable(
                    interactionSource = null,
                    indication = ripple(color = colors.onAccent),
                    enabled = ready,
                    role = Role.Button,
                    onClick = { if (stops) onStop() else onSend() },
                ),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                painterResource(if (stops) R.drawable.ic_stop else R.drawable.ic_up),
                stringResource(if (stops) R.string.stop else R.string.send),
                Modifier.size(Theme.size.smallIcon),
                tint = if (ready) colors.onAccent else colors.tertiary,
            )
        }
    }
    val card = modifier
        .padding(start = Theme.space.x12, end = Theme.space.x12, top = Theme.space.x4, bottom = Theme.space.x8)
        .alpha(if (enabled) 1f else Theme.DIMMED)
        .fillMaxWidth()
        .heightIn(min = Theme.size.composer)
        // The lift: soft in light, deeper in dark, and its ring the only outline.
        .dropShadow(shape, Shadow(radius = if (colors.dark) 24.dp else 12.dp, color = Color.Black, alpha = if (colors.dark) 0.30f else 0.06f, offset = DpOffset(0.dp, if (colors.dark) 8.dp else 4.dp)))
        .background(colors.raised, shape)
        .border(Theme.size.line, if (colors.dark) Color.White.copy(alpha = 0.12f) else Color.Black.copy(alpha = 0.10f), shape)
    if (compact) {
        Row(
            card.padding(start = Theme.space.x16, end = Theme.space.x6),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x8),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            field(Modifier.weight(1f).padding(vertical = Theme.space.x12))
            send()
        }
        return
    }
    Column(card) {
        field(Modifier.fillMaxWidth().padding(start = Theme.space.x16, end = Theme.space.x16, top = Theme.space.x14, bottom = Theme.space.x4))
        Row(
            Modifier.fillMaxWidth().padding(start = Theme.space.x6, end = Theme.space.x6, bottom = Theme.space.x6),
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (more.isNotEmpty()) ComposerMore(more, enabled)
            leading()
            Spacer(Modifier.weight(1f))
            trailing()
            send()
        }
    }
}

/** Something the composer's `+` offers: a call, a command. */
class ComposerAction(val label: String, val onClick: () -> Unit)

@Composable
private fun ComposerMore(actions: List<ComposerAction>, enabled: Boolean) {
    var open by remember { mutableStateOf(false) }
    Box {
        Box(
            Modifier
                .size(Theme.size.send)
                .clip(Control)
                .clickable(enabled = enabled, role = Role.Button, onClick = { open = true }),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                painterResource(R.drawable.ic_plus),
                stringResource(R.string.composer_more),
                Modifier.size(Theme.size.smallIcon),
                tint = Theme.colors.secondary,
            )
        }
        Menu(open, onDismiss = { open = false }) {
            for (action in actions) {
                MenuItem(action.label, onClick = {
                    open = false
                    action.onClick()
                })
            }
        }
    }
}

/**
 * A control of the composer's lower row that opens a menu: [title] in
 * secondary with a `⌄`; [label] says what it chooses. [menu] gets a
 * function that closes the menu.
 */
@Composable
fun ComposerSelect(
    title: String,
    label: String,
    enabled: Boolean = true,
    menu: @Composable ColumnScope.(close: () -> Unit) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier
                .height(Theme.size.send)
                .clip(Control)
                .clickable(enabled = enabled, role = Role.Button, onClickLabel = label, onClick = { open = true })
                .padding(horizontal = Theme.space.x8)
                .semantics { contentDescription = "$label: $title" },
            horizontalArrangement = Arrangement.spacedBy(Theme.space.x4),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(title, style = Theme.type.second, color = Theme.colors.secondary, maxLines = 1)
            Icon(painterResource(R.drawable.ic_chevron_down), null, Modifier.size(Theme.space.x12), tint = Theme.colors.secondary)
        }
        Menu(open, onDismiss = { open = false }) { menu { open = false } }
    }
}

// ---------------------------------------------------------------- cards

/** Something that asks for an answer: an outline around a title, the exact thing in question, and the answers. */
@Composable
fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val shape = RoundedCornerShape(Theme.radius.card)
    Column(
        modifier.fillMaxWidth().border(Theme.size.cardLine, Theme.colors.line, shape).padding(Theme.space.x16),
        verticalArrangement = Arrangement.spacedBy(Theme.space.x14),
        content = content,
    )
}

/** What a card is about and who asks. With [onOpen], tapping it leads to where the question came from. */
@Composable
fun CardHeader(title: String, second: String, onOpen: (() -> Unit)? = null) {
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(Theme.radius.control))
            .then(if (onOpen != null) Modifier.clickable(onClick = onOpen) else Modifier),
    ) {
        Text(title, style = Theme.type.strong)
        Text(second, style = Theme.type.label, color = Theme.colors.secondary)
    }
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
    highlight: Highlight? = null,
) {
    Box(
        modifier
            .fillMaxWidth()
            .heightIn(max = maxHeight)
            .clip(RoundedCornerShape(Theme.radius.control))
            .background(Theme.colors.fill),
    ) {
        val body = @Composable {
            Text(
                highlighted(AnnotatedString(text), highlight),
                Modifier
                    .then(if (maxHeight != Dp.Unspecified) Modifier.verticalScroll(rememberScrollState()) else Modifier)
                    .then(if (wraps) Modifier else Modifier.horizontalScroll(rememberScrollState()))
                    .padding(horizontal = Theme.space.x12, vertical = Theme.space.x10),
                style = Theme.type.code,
                softWrap = wraps,
            )
        }
        if (selectable) SelectionContainer(content = body) else body()
    }
}

/**
 * Something a bot, or a device, wants to do and may only do once the user
 * allows it. [approval]'s detail is what exactly would be done, so it is
 * shown in full, in a block that scrolls; for the bot's browser, as the
 * page, the element and what was typed into the form, with [onBrowser]
 * leading to the browser while it is open. [onOpen] leads to the bot's chat.
 */
@Composable
fun ApprovalCard(
    hubs: HubRepository,
    machine: MachineState,
    approval: Approval,
    commands: Commands,
    modifier: Modifier = Modifier,
    onOpen: (() -> Unit)? = null,
    onBrowser: (() -> Unit)? = null,
) {
    val bot = machine.bots?.find { it.name == approval.bot }
    val asker = bot?.title
        ?: approval.bot
        ?: stringResource(R.string.approval_from_device)
    val key = ApprovalKey(machine.id, approval.id)
    val browser = remember(approval.title, approval.detail) { browserAsk(approval.title, approval.detail) }
    Card(modifier) {
        // Where it would act, unless the browser's page below says so.
        val destination = approval.destination?.takeIf { browser == null }
        CardHeader(
            approval.title,
            if (destination != null) {
                stringResource(R.string.approval_asks_at, asker, destination)
            } else {
                stringResource(R.string.approval_asks, asker)
            },
            onOpen,
        )
        approval.picture?.let { ApprovalPictureView(it) }
        if (browser != null) {
            BrowserAskParts(browser)
            if (onBrowser != null && bot?.browser == true) {
                PillButton(stringResource(R.string.browser_watch), onBrowser, kind = ButtonKind.Plain, small = true)
            }
        } else if (approval.detail.isNotEmpty()) {
            Well(approval.detail, maxHeight = Theme.size.wellMax)
        }
        if (machine.readOnly) {
            // As in its notification: what cannot be answered from this phone offers no answers.
            Text(stringResource(R.string.read_only), style = Theme.type.label, color = Theme.colors.secondary)
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(Theme.space.x8)) {
                val enabled = machine.controllable && !commands.busy
                PillButton(
                    stringResource(R.string.deny),
                    onClick = { commands.send { hubs.decide(key, allow = false) } },
                    Modifier.weight(1f),
                    enabled = enabled,
                )
                PillButton(
                    stringResource(R.string.allow),
                    onClick = { commands.send { hubs.decide(key, allow = true) } },
                    Modifier.weight(1f),
                    kind = ButtonKind.Primary,
                    enabled = enabled,
                )
            }
        }
    }
}

/** The longest side a decoded approval picture keeps, in pixels. */
private const val PICTURE_MAX_PX = 1600

/** [picture]'s JPEG as a bitmap, smaller when large; null when it is not one that decodes. */
private fun decodePicture(picture: ApprovalPicture): ImageBitmap? {
    val jpeg = picture.jpeg
    if (!looksLikeJpeg(jpeg)) return null
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size, bounds)
    val sample = pictureSampleSize(bounds.outWidth, bounds.outHeight, PICTURE_MAX_PX)
    if (sample == 0) return null
    val options = BitmapFactory.Options().apply { inSampleSize = sample }
    return BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size, options)?.asImageBitmap()
}

/** What an approval would act on, as the hub pictured it; nothing when it does not decode. */
@Composable
private fun ApprovalPictureView(picture: ApprovalPicture) {
    val bitmap = remember(picture) { decodePicture(picture) } ?: return
    val label = stringResource(R.string.approval_picture)
    Image(
        bitmap,
        contentDescription = label,
        Modifier
            .fillMaxWidth()
            .heightIn(max = Theme.size.pictureMax)
            .clip(RoundedCornerShape(Theme.radius.control)),
        alignment = Alignment.CenterStart,
        contentScale = ContentScale.Fit,
    )
}

/** The page, the element and the form's values of something a bot asks to do in its browser. */
@Composable
private fun BrowserAskParts(ask: BrowserAsk) {
    @Composable
    fun Part(label: String, text: String) {
        Column {
            Text(label, style = Theme.type.label, color = Theme.colors.secondary)
            SelectionContainer { Text(text, style = Theme.type.second) }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x10)) {
        Part(stringResource(R.string.browser_page), ask.page)
        ask.element?.let { Part(stringResource(R.string.browser_element), it) }
        ask.form?.let {
            Column(verticalArrangement = Arrangement.spacedBy(Theme.space.x4)) {
                Text(stringResource(R.string.browser_typed), style = Theme.type.label, color = Theme.colors.secondary)
                Well(it, maxHeight = Theme.size.wellMax)
            }
        }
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

/** Settings that belong together: a label where they need one, and one outline around rows split by lines. */
@Composable
fun SettingsGroup(label: String?, modifier: Modifier = Modifier, rows: SettingsRows.() -> Unit) {
    val shape = RoundedCornerShape(Theme.radius.card)
    Column(modifier) {
        if (label != null) {
            Text(
                label,
                Modifier
                    .padding(start = Theme.space.x4, end = Theme.space.x4, bottom = Theme.space.x8)
                    .semantics { heading() },
                style = Theme.type.label,
                color = Theme.colors.secondary,
            )
        }
        Column(Modifier.fillMaxWidth().clip(shape).border(Theme.size.line, Theme.colors.line, shape)) {
            for ((index, row) in SettingsRows().apply(rows).rows.withIndex()) {
                if (index > 0) Line()
                row()
            }
        }
    }
}

/** One setting: what it is, optionally a second line or what is wrong with it, and one control at the right. */
@Composable
fun SettingsRow(
    label: String,
    modifier: Modifier = Modifier,
    second: String? = null,
    problem: String? = null,
    secondLines: Int = Int.MAX_VALUE,
    control: @Composable () -> Unit = {},
) {
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = Theme.size.settingsRow)
            .padding(horizontal = Theme.space.x14, vertical = Theme.space.x8),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x12),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(label, style = Theme.type.body)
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
        control()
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
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = !flush)) {
        val shape = RoundedCornerShape(Theme.radius.sheet)
        val sides = Modifier.padding(horizontal = Theme.space.x20)
        Column(
            Modifier
                .then(if (flush) Modifier.padding(horizontal = Theme.space.x16) else Modifier)
                .widthIn(max = Theme.size.sheet)
                .clip(shape)
                .background(Theme.colors.background)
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

/** Asks before something is ended or deleted. The only place the button that does it is red. */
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
    Bar(
        startPadding = Theme.space.x4,
        actions = {
            IconAction(
                R.drawable.ic_chevron_up,
                stringResource(R.string.search_previous),
                search::previous,
                enabled = total > 0,
            )
            IconAction(
                R.drawable.ic_chevron_down,
                stringResource(R.string.search_next),
                search::next,
                enabled = total > 0,
            )
        },
    ) {
        IconAction(R.drawable.ic_back, stringResource(R.string.search_close), search::close)
        Row(
            Modifier
                .weight(1f)
                .heightIn(min = Theme.size.searchField)
                .border(Theme.size.line, colors.line, Control)
                .padding(horizontal = Theme.space.x14),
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
                cursorBrush = SolidColor(colors.ink),
                decorator = TextFieldDecorator { inner ->
                    Box {
                        if (state.text.isEmpty()) {
                            Text(
                                placeholder,
                                style = Theme.type.body,
                                color = colors.tertiary,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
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
    }
}
