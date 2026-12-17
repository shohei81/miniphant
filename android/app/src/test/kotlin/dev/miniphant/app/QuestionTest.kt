package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.Question

class QuestionTest {
    private fun asks(vararg choices: Pair<String, String>) =
        Question("Run this?\n  ls", choices.map { (key, label) -> Choice(key, label) }, "s")

    @Test
    fun a_card_offers_the_screens_choices_then_esc() {
        val question = asks("1" to "Yes", "2" to "No")
        assertEquals("Run this?\n  ls\n\n1. Yes\n2. No", question.shown)
        assertEquals(listOf("1", "2", "esc"), question.answerKeys)
    }

    @Test
    fun without_choices_a_card_offers_enter_and_esc() {
        val question = asks()
        assertEquals("Run this?\n  ls", question.shown)
        assertEquals(listOf("enter", "esc"), question.answerKeys)
    }
}
