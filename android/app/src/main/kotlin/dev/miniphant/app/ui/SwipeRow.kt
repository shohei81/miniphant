package dev.miniphant.app.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** Something a row offers when it is pulled aside. */
class SwipeAction(@param:DrawableRes val icon: Int, val label: String, val danger: Boolean = false, val onClick: () -> Unit)

/** A quick pull opens the actions even before it is halfway, in pixels a second. */
private const val QUICK = 600f

/**
 * A row that is pulled aside to what can be done with it: [start] from the
 * left, [end] from the right. A screen reader has the same as actions of the
 * row.
 */
@Composable
fun SwipeRow(
    start: List<SwipeAction>,
    end: List<SwipeAction>,
    modifier: Modifier = Modifier,
    /** What the row stands on. */
    ground: Color = Theme.colors.background,
    /** What else a screen reader can do with the row. */
    more: List<CustomAccessibilityAction> = emptyList(),
    /** The row, which takes the modifier it is given. */
    content: @Composable (Modifier) -> Unit,
) {
    if (start.isEmpty() && end.isEmpty()) {
        Box(modifier) { content(Modifier) }
        return
    }
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    val each = with(LocalDensity.current) { Theme.size.swipe.toPx() }
    val shift = remember { Animatable(0f) }
    val left = start.size * each
    val right = -end.size * each
    fun close() {
        scope.launch { shift.animateTo(0f) }
    }
    val drag = rememberDraggableState { by ->
        val before = shift.value
        val now = (before + by).coerceIn(right, left)
        if ((abs(before) < each) != (abs(now) < each)) haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
        scope.launch { shift.snapTo(now) }
    }
    Box(
        modifier
            .draggable(
                drag,
                Orientation.Horizontal,
                onDragStopped = { speed ->
                    val at = shift.value
                    shift.animateTo(
                        when {
                            at > 0 && (speed > QUICK || (at > left / 2 && speed > -QUICK)) -> left
                            at < 0 && (speed < -QUICK || (at < right / 2 && speed < QUICK)) -> right
                            else -> 0f
                        },
                    )
                },
            ),
    ) {
        Row(Modifier.matchParentSize(), horizontalArrangement = Arrangement.SpaceBetween) {
            for (side in listOf(start, end)) {
                Row(Modifier.fillMaxHeight().clearAndSetSemantics {}) {
                    for (action in side) {
                        Action(action) {
                            close()
                            action.onClick()
                        }
                    }
                }
            }
        }
        Box(Modifier.offset { IntOffset(shift.value.roundToInt(), 0) }.background(ground)) {
            // Only what a screen reader stops at has actions for it.
            content(
                Modifier.semantics {
                    customActions = more + (start + end).map { action ->
                        CustomAccessibilityAction(action.label) {
                            action.onClick()
                            true
                        }
                    }
                },
            )
        }
    }
}

@Composable
private fun Action(action: SwipeAction, onClick: () -> Unit) {
    val tint = if (action.danger) Theme.colors.danger else Theme.colors.ink
    Column(
        Modifier
            .width(Theme.size.swipe)
            .fillMaxHeight()
            .background(Theme.colors.fill)
            .clickable(onClick = onClick)
            .padding(horizontal = Theme.space.x4),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(painterResource(action.icon), null, Modifier.size(Theme.size.rowIcon), tint = tint)
        Text(action.label, style = Theme.type.caption, color = tint, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
    }
}
