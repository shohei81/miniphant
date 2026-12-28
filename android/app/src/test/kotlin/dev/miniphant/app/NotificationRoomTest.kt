package dev.miniphant.app

import kotlin.math.ceil
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind

class NotificationRoomTest {
    /** Letters half as wide as they are tall: 44 on a line of the usual size. */
    private fun room(scale: Float = 1f) = NotificationRoom(
        308f,
        scale,
        lines = { text, size, width -> text.lines().sumOf { maxOf(1, ceil(it.length * size / 2 / width).toInt()) } },
        measure = { text, size -> text.length * size / 2 },
    )

    private fun choice(label: String, kind: ChoiceKind) = Choice(label, null, kind, emptyList(), false)

    private val yes = choice("Yes", ChoiceKind.ALLOW)
    private val no = choice("No", ChoiceKind.DENY)

    private fun asks(vararg choices: Choice, kind: QuestionKind = QuestionKind.APPROVAL) =
        Question(kind = kind, title = null, text = "", code = "ls", choices = choices.toList(), seen = "s")

    @Test
    fun a_command_that_android_would_cut_is_not_held() {
        assertTrue(room().folds("x".repeat(44)))
        assertFalse(room().folds("x".repeat(45)))
        assertTrue(room().holds("Run this command?", "x".repeat(260)))
        assertFalse(room().holds("Run this command?", "x".repeat(2000)))
        assertFalse(room().holds("Run this command?", "ls\n".repeat(200)))
        assertFalse(room().holds("x".repeat(45), "ls"))
    }

    @Test
    fun larger_text_leaves_less_room() {
        assertFalse(room(2f).holds("Run this command?", "x".repeat(260)))
        assertTrue(room(2f).holds("Run this command?", "x".repeat(30)))
    }

    @Test
    fun a_question_keeps_its_answers_where_own_words_have_no_room() {
        val picks = arrayOf(choice("Half up", ChoiceKind.PICK), choice("Half even", ChoiceKind.PICK))
        val own = Choice("Type something else", null, ChoiceKind.PICK, emptyList(), true)
        val wide = Choice("Type something else entirely", null, ChoiceKind.PICK, emptyList(), true)
        fun labels(vararg choices: Choice) = room().answers(asks(*choices, kind = QuestionKind.QUESTION)).map { it.second }
        assertEquals(listOf("Half up", "Half even"), labels(*picks, own))
        assertEquals(listOf("Half up", "Half even"), labels(*picks, wide))
    }

    @Test
    fun an_answer_whose_label_would_be_cut_is_left_to_the_app() {
        val short = choice("Always", ChoiceKind.ALLOW_MORE)
        val long = choice("Yes, and don't ask again for rm -rf in this folder", ChoiceKind.ALLOW_MORE)
        fun labels(vararg choices: Choice, kind: QuestionKind = QuestionKind.APPROVAL) = room().answers(asks(*choices, kind = kind)).map { it.second }
        assertEquals(listOf("Yes", "Always", "No"), labels(yes, short, no))
        assertEquals(listOf("Yes", "No"), labels(yes, long, no))
        assertEquals(emptyList<String>(), labels(choice("x".repeat(60), ChoiceKind.ALLOW), no))
        val picks = List(3) { choice("$it".repeat(30), ChoiceKind.PICK) }.toTypedArray()
        assertEquals(emptyList<String>(), labels(*picks, kind = QuestionKind.QUESTION))

        // As Codex asks: refusing is offered beside allowing, in as many of its words as there is room for.
        val refusal = choice("No, and tell Codex what to do differently", ChoiceKind.DENY)
        assertEquals(listOf("Yes", "No"), labels(yes, long, refusal))
        assertEquals(listOf("Yes", "Always", "No"), labels(yes, short, refusal))
        assertEquals(refusal, room().answers(asks(yes, long, refusal)).last().first)
        assertEquals(listOf("Yes", "No, stop"), labels(yes, choice("No, stop", ChoiceKind.DENY)))
    }
}
