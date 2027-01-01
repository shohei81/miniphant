package dev.miniphant.app.ui

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.node.LayoutModifierNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.invalidateMeasurement
import androidx.compose.ui.unit.Constraints
import kotlinx.coroutines.launch

/**
 * What is added to the entry at [index] of a reversed [list] moves nothing the
 * user looks at. At the end, everything goes up to make room. Further up, the
 * list would hold the lower edge of what is on screen and push the text away
 * under the eyes: there the entry keeps its height at first, and then becomes
 * taller in the same moment as the list is scrolled by as much. So it does at
 * the end, too, while the user looks at something that [stays].
 */
data class GrowsDown(private val list: LazyListState, private val index: Int, private val stays: Boolean) : ModifierNodeElement<GrowsDownNode>() {
    override fun create() = GrowsDownNode(list, index, stays)

    override fun update(node: GrowsDownNode) {
        node.list = list
        node.index = index
        node.stays = stays
    }
}

class GrowsDownNode(var list: LazyListState, var index: Int, var stays: Boolean) : Modifier.Node(), LayoutModifierNode {
    /** The height the list knows of; none before it was laid out. */
    private var told = -1
    private var height = 0

    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        val content = measurable.measure(constraints)
        height = content.height
        val holds = Snapshot.withoutReadObservation { (stays || list.canScrollBackward) && index >= list.firstVisibleItemIndex }
        if (told < 0 || !holds) told = height
        if (told != height) coroutineScope.launch { tell() }
        return layout(content.width, told) { content.place(0, 0) }
    }

    private fun tell() {
        val more = height - told
        if (more == 0) return
        told = height
        invalidateMeasurement()
        list.dispatchRawDelta(more.toFloat())
    }
}
