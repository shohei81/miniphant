package dev.miniphant.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OutingTest {
    private var now = 0L
    private val outing = Outing { now }

    @Test
    fun a_picture_taken_soon_keeps_the_app_open() {
        outing.stepOut()
        assertFalse(outing.left())
        now += 59_000
        outing.answered()
        assertFalse(outing.back())
    }

    @Test
    fun coming_back_without_an_answer_locks() {
        outing.stepOut()
        outing.left()
        now += 5_000
        assertTrue(outing.back())
    }

    @Test
    fun coming_back_after_more_than_a_minute_locks_even_with_an_answer() {
        outing.stepOut()
        outing.left()
        now += 61_000
        outing.answered()
        assertTrue(outing.back())
    }

    @Test
    fun a_picker_that_never_covered_the_app_does_not_excuse_leaving_it_later() {
        outing.stepOut()
        outing.answered()
        assertTrue(outing.left())
    }

    @Test
    fun an_answer_to_an_earlier_outing_does_not_count_for_the_next() {
        outing.stepOut()
        outing.left()
        outing.answered()
        outing.back()
        outing.stepOut()
        outing.left()
        assertTrue(outing.back())
    }
}
