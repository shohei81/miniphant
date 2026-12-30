package dev.miniphant.app.ui

/*
 * The back stack's rules, apart from Compose. Its bottom is always the root
 * (home): Back there leaves the app, which the system does once nothing above
 * the root is left to close.
 *
 * Leaving is relative to the screen that leaves, not to whatever is on top
 * when the request arrives: two Backs can reach the app within one frame (the
 * handler is still enabled for the screen the first one closed), and a screen
 * can ask to leave after it already has (a session opened after its form was
 * closed). Neither may take another screen, let alone the root, with it.
 */

/** How many screens stay when [screen] leaves: it and those above it go; the root and a screen that already left change nothing. */
internal fun <T> keptWhenLeaving(stack: List<T>, screen: T): Int {
    val at = stack.lastIndexOf(screen)
    return if (at < 1) stack.size else at
}

/** A restored stack with [root] at its bottom, as every stack has. */
internal fun <T> rooted(stack: List<T>, root: T): List<T> =
    if (stack.firstOrNull() == root) stack else listOf(root) + stack.filter { it != root }

/** The [stack] cut down to the [conversation] with the [page] over it: what led to the page from there is left. A conversation nobody came by is over the root. */
internal fun <T> overConversation(stack: List<T>, conversation: T, page: T): List<T> {
    val at = stack.lastIndexOf(conversation)
    return (if (at < 0) stack.take(1) + conversation else stack.take(at + 1)) + page
}
