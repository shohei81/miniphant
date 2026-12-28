package dev.miniphant.app.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AnswersRoomTest {
    @Test
    fun the_answers_stay_on_show_under_a_command_of_any_length() {
        assertEquals(225, answersRoom(room = 500, about = 9000, command = 100, one = 80))
        assertEquals(400, answersRoom(room = 500, about = 100, command = 100, one = 80))
    }

    @Test
    fun with_the_largest_text_they_scroll_before_the_command_shrinks_further() {
        assertEquals(120, answersRoom(room = 500, about = 9000, command = 380, one = 120))
        // No room for so much of the command and an answer: both scroll as one.
        assertNull(answersRoom(room = 499, about = 9000, command = 380, one = 120))
        // Without a command there is nothing to keep in sight.
        assertEquals(45, answersRoom(room = 100, about = 9000, command = 0, one = 120))
    }
}
