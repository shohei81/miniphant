package dev.miniphant.app.ui

import android.content.ClipData
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.Clipboard
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics

/** Keeps what stands on both sides of it on one line. */
private const val JOINER = '\u2060'

/** Lets a line end where it stands. */
private const val BREAK = '\u200B'

/** Whether [char] is one of the marks [breaking] puts in. */
internal fun isMark(char: Char): Boolean = char == JOINER || char == BREAK

/** At the end of a text, not seen: what follows is copied on the same line, after a space. */
const val THEN_SPACE = '\u2063'

/** The same, after a tab. */
const val THEN_TAB = '\u2064'

/** How long a piece of code in a sentence may be to stay on one line. */
private const val SHORT = 24

/**
 * A command or path to be shown over several lines: they end at spaces and
 * after slashes, never at a hyphen, where half an option would read as another
 * one. Only for display: the marks this puts in must not be copied, see
 * [Selectable].
 */
fun breaking(command: String): String {
    if ('-' !in command && '/' !in command) return command
    return buildString(command.length + 8) {
        for ((at, char) in command.withIndex()) {
            append(char)
            val next = command.getOrNull(at + 1) ?: break
            if (next.isWhitespace()) continue
            if (char == '-') append(JOINER)
            // `https://` and the first slash of a path stay with what follows.
            if (char == '/' && next != '/' && command.getOrNull(at - 1)?.isLetterOrDigit() == true) append(BREAK)
        }
    }
}

/** The same for code within a sentence, where a short one is not broken at all. */
fun breakingInText(code: String): String =
    if (code.length > SHORT) breaking(code) else code.replace("-", "-$JOINER").replace("/", "/$JOINER").replace(" ", " $JOINER")

/** Has a screen reader read the text as it is written, without the marks of [breaking]. */
fun Modifier.readAs(text: String): Modifier = semantics { contentDescription = text }

/** What is copied of a selected [text]: without the marks of [breaking], and with what stands on one line on one line. */
fun copied(text: String): String = text
    .replace("$THEN_SPACE\n", " ")
    .replace("$THEN_TAB\n", "\t")
    .filter { !isMark(it) && it != THEN_SPACE && it != THEN_TAB }

/** Text that can be selected, and is copied as [copied] has it. */
@Composable
fun Selectable(content: @Composable () -> Unit) {
    val clipboard = LocalClipboard.current
    val plain = remember(clipboard) {
        object : Clipboard by clipboard {
            override suspend fun setClipEntry(clipEntry: ClipEntry?) {
                val text = clipEntry?.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString()
                val clean = text?.let(::copied)
                clipboard.setClipEntry(if (clean == null || clean == text) clipEntry else ClipEntry(ClipData.newPlainText("Miniphant", clean)))
            }
        }
    }
    CompositionLocalProvider(LocalClipboard provides plain) { SelectionContainer(content = content) }
}
