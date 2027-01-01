package dev.miniphant.app.ui

import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.node.Ref
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle

/**
 * A text that is selected with a long press, also on its links. A link of Compose
 * keeps every press for itself, so here they are drawn alone and the text opens
 * them; a keyboard and a screen reader need them as they are.
 */
@Composable
fun LinkText(
    text: AnnotatedString,
    modifier: Modifier = Modifier,
    style: TextStyle,
    softWrap: Boolean = true,
    inlineContent: Map<String, InlineTextContent> = emptyMap(),
) {
    val links = remember(text) { text.getLinkAnnotations(0, text.length) }
    val touched = LocalInputModeManager.current.inputMode == InputMode.Touch && !rememberExplored()
    if (links.isEmpty() || !touched) {
        Text(text, modifier, style = style, softWrap = softWrap, inlineContent = inlineContent)
        return
    }
    val uris by rememberUpdatedState(LocalUriHandler.current)
    val laid = remember { Ref<TextLayoutResult>() }
    Text(
        remember(text) { text.withoutLinks() },
        modifier.pointerInput(links) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                val layout = laid.value ?: return@awaitEachGesture
                val link = links.find { layout.shows(it, down.position) } ?: return@awaitEachGesture
                // Null once it is held, or moved: that selects, or scrolls.
                val up = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) { waitForUpOrCancellation() } ?: return@awaitEachGesture
                up.consume()
                link.item.open(uris)
            }
        },
        style = style,
        softWrap = softWrap,
        inlineContent = inlineContent,
        onTextLayout = { laid.value = it },
    )
}

/** The same text, with its links only looking like some. */
private fun AnnotatedString.withoutLinks(): AnnotatedString = flatMapAnnotations { range ->
    val link = range.item as? LinkAnnotation ?: return@flatMapAnnotations listOf(range)
    listOfNotNull(link.styles?.style?.let { AnnotatedString.Range(it, range.start, range.end) })
}

private fun TextLayoutResult.shows(link: AnnotatedString.Range<LinkAnnotation>, at: Offset): Boolean =
    (link.start until minOf(link.end, layoutInput.text.length)).any { getBoundingBox(it).contains(at) }

private fun LinkAnnotation.open(uris: UriHandler) {
    val listener = linkInteractionListener
    when {
        listener != null -> listener.onClick(this)
        this is LinkAnnotation.Url -> try {
            uris.openUri(url)
        } catch (_: IllegalArgumentException) {
            // No app on this phone opens it.
        }
    }
}

/** Whether a screen reader reads what the finger touches. */
@Composable
private fun rememberExplored(): Boolean {
    val context = LocalContext.current
    val manager = remember(context) { context.getSystemService(AccessibilityManager::class.java) }
    var explored by remember(manager) { mutableStateOf(manager.isTouchExplorationEnabled) }
    DisposableEffect(manager) {
        val listener = AccessibilityManager.TouchExplorationStateChangeListener { explored = it }
        manager.addTouchExplorationStateChangeListener(listener)
        onDispose { manager.removeTouchExplorationStateChangeListener(listener) }
    }
    return explored
}
