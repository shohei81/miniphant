package dev.miniphant.app.ui

import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.zIndex
import dev.miniphant.app.R

/** [list] with what stands at [from] put to [to]. */
fun <T> moved(list: List<T>, from: Int, to: Int): List<T> =
    if (from == to || from !in list.indices || to !in list.indices) list else list.toMutableList().apply { add(to, removeAt(from)) }

/**
 * Rows the user puts in another order by dragging: where [row] puts the
 * modifier it is given, at once or, with [held], after a long press. A screen
 * reader moves a row with actions. [onOrder] hears the new order at the end.
 */
@Composable
fun <T : Any> Reorderable(items: List<T>, id: (T) -> Any, held: Boolean, onOrder: (List<T>) -> Unit, row: @Composable (index: Int, item: T, drag: Modifier) -> Unit) {
    var order by remember(items) { mutableStateOf(items) }
    var dragged by remember { mutableStateOf<Any?>(null) }
    var shift by remember { mutableFloatStateOf(0f) }
    val heights = remember { HashMap<Any, Int>() }
    val haptics = LocalHapticFeedback.current
    val report by rememberUpdatedState(onOrder)
    val up = stringResource(R.string.move_up)
    val down = stringResource(R.string.move_down)

    fun drag(by: Float) {
        shift += by
        val at = order.indexOfFirst { id(it) == dragged }
        val next = if (shift > 0) at + 1 else at - 1
        val neighbour = order.getOrNull(next) ?: return
        val height = heights[id(neighbour)] ?: return
        if (kotlin.math.abs(shift) < height / 2f) return
        order = moved(order, at, next)
        shift -= if (next > at) height else -height
        haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
    }

    fun end() {
        dragged = null
        shift = 0f
        if (order != items) report(order)
    }

    Column {
        for ((index, item) in order.withIndex()) {
            val itemId = id(item)
            key(itemId) {
                val moves = dragged == itemId
                val gesture = Modifier
                    .pointerInput(itemId, held) {
                        val begin = {
                            dragged = itemId
                            shift = 0f
                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        }
                        if (held) {
                            detectDragGesturesAfterLongPress({ begin() }, ::end, ::end) { change, by ->
                                change.consume()
                                drag(by.y)
                            }
                        } else {
                            detectDragGestures({ begin() }, ::end, ::end) { change, by ->
                                change.consume()
                                drag(by.y)
                            }
                        }
                    }
                Box(
                    Modifier
                        .zIndex(if (moves) 1f else 0f)
                        .graphicsLayer { translationY = if (moves) shift else 0f }
                        .onSizeChanged { heights[itemId] = it.height }
                        .semantics {
                            customActions = listOfNotNull(
                                CustomAccessibilityAction(up) { report(moved(order, index, index - 1)); true }.takeIf { index > 0 },
                                CustomAccessibilityAction(down) { report(moved(order, index, index + 1)); true }.takeIf { index < order.lastIndex },
                            )
                        },
                ) { row(index, item, gesture) }
            }
        }
    }
}
