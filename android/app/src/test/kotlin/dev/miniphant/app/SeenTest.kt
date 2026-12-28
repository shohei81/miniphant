package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind

class SeenTest {
    private var now = 10_000L
    private val seen = Seen { now }
    private val yes = Choice("Yes", null, ChoiceKind.ALLOW, listOf("1"), false)
    private val question = Question(QuestionKind.APPROVAL, "", "", "npm test", choices = listOf(yes), seen = "first")

    private fun onShow() {
        seen.shows(question)
        seen.stands(100)
        now += PAUSE_MILLIS
        assertEquals(0L, seen.left)
    }

    @Test
    fun a_question_can_be_answered_after_half_a_second() {
        assertEquals(null, seen.left)
        seen.shows(question)
        assertEquals(null, seen.left)
        seen.stands(100)
        now += PAUSE_MILLIS - 1
        assertEquals(1L, seen.left)
        // Drawn again as it is, it does not begin anew.
        seen.shows(question.copy())
        seen.stands(100)
        now += 1
        assertEquals(0L, seen.left)
    }

    @Test
    fun another_question_begins_anew() {
        onShow()
        seen.shows(question.copy(code = "rm -rf build"))
        assertEquals(PAUSE_MILLIS, seen.left)
    }

    @Test
    fun other_answers_begin_anew() {
        onShow()
        seen.shows(question.copy(choices = listOf(yes.copy(label = "Yes, always"))))
        assertEquals(PAUSE_MILLIS, seen.left)
    }

    @Test
    fun a_question_that_moved_begins_anew() {
        onShow()
        seen.stands(160)
        assertEquals(PAUSE_MILLIS, seen.left)
    }

    @Test
    fun one_the_user_scrolled_does_not() {
        onShow()
        seen.stands(160, scrolled = true)
        assertEquals(0L, seen.left)
        seen.stands(160)
        assertEquals(0L, seen.left)
        // Another one that comes up meanwhile does.
        seen.shows(question.copy(code = "rm -rf build"))
        seen.stands(220, scrolled = true)
        assertEquals(PAUSE_MILLIS, seen.left)
    }

    @Test
    fun one_that_was_covered_begins_anew() {
        onShow()
        seen.shows(null)
        assertEquals(null, seen.left)
        now += PAUSE_MILLIS
        seen.shows(question)
        assertEquals(PAUSE_MILLIS, seen.left)
    }
}
