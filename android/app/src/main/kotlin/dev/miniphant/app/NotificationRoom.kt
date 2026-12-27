package dev.miniphant.app

import android.content.res.Resources
import android.graphics.Typeface
import android.text.StaticLayout
import android.text.TextPaint
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind

/** Text sizes of a notification, in sp, and how tall its lines are. */
private const val TEXT = 14f
private const val LINE = 20f

/** The height an unfolded notification has for its title and text beside its answers, in dp, on every Android. */
private const val HEIGHT = 150f

/** What a button has around its label, in dp. */
private const val BUTTON_SIDES = 32f

/**
 * What a notification shows without Android cutting it, which it does with
 * an ellipsis and in the middle of a command. Reckoned on the safe side:
 * what does not fit is asked in the app.
 */
class NotificationRoom(
    /** In dp, of a line of text. */
    private val width: Float,
    /** How much larger than usual the user reads. */
    private val scale: Float,
    /** How many lines a text takes, and how wide it is on one; sizes are in dp. */
    private val lines: (text: String, size: Float, width: Float) -> Int,
    private val measure: (text: String, size: Float) -> Float,
) {
    /** Whether a line shows all of [text]. */
    fun folds(text: String): Boolean = lines(text, TEXT * scale, width) == 1

    /** Whether all of [title] and [text] shows once it is unfolded. */
    fun holds(title: String, text: String): Boolean =
        folds(title) && (1 + lines(text, TEXT * scale, width)) * LINE * scale <= HEIGHT

    /** The answers to offer below [question], none of whose labels is cut: without room for all, those that allow more stay out. */
    fun answers(question: Question): List<Choice> {
        val shown = answersShown(question)
        if (fit(shown)) return shown
        val once = shown.filter { it.kind != ChoiceKind.ALLOW_MORE }
        return if (question.kind == QuestionKind.APPROVAL && fit(once)) once else emptyList()
    }

    private fun fit(choices: List<Choice>): Boolean =
        choices.sumOf { (measure(it.labelled().label, TEXT * scale) + BUTTON_SIDES).toDouble() } <= width

    companion object {
        /** What the notification has beside its text, in dp, and the widest it is taken for: on a tablet it does not fill the screen. */
        private const val SIDES = 100
        private const val WIDEST = 412

        fun of(resources: Resources): NotificationRoom {
            val configuration = resources.configuration
            fun paint(size: Float) = TextPaint().apply {
                textSize = size
                // Wider than what is not bold, as some makers' fonts are.
                typeface = Typeface.DEFAULT_BOLD
            }
            return NotificationRoom(
                (configuration.smallestScreenWidthDp.coerceAtMost(WIDEST) - SIDES).toFloat(),
                configuration.fontScale,
                lines = { text, size, width ->
                    StaticLayout.Builder.obtain(text, 0, text.length, paint(size), width.toInt()).build().lineCount
                },
                measure = { text, size -> paint(size).measureText(text) },
            )
        }
    }
}
