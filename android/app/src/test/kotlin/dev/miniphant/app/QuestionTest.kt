package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.Choice
import uniffi.mphant_ffi.ChoiceKind
import uniffi.mphant_ffi.Question
import uniffi.mphant_ffi.QuestionKind

class QuestionTest {
    private fun choice(label: String, kind: ChoiceKind, detail: String? = null) = Choice(label, detail, kind, emptyList(), false)

    private fun question(kind: QuestionKind, vararg choices: Choice) = Question(kind, "", "", null, choices = choices.toList(), seen = "s")

    private val yes = choice("Yes", ChoiceKind.ALLOW)
    private val always = choice("Yes, always", ChoiceKind.ALLOW_MORE)
    private val edits = choice("Yes, all edits", ChoiceKind.ALLOW_MORE)
    private val no = choice("No", ChoiceKind.DENY)

    @Test
    fun an_approval_begins_with_what_allows_once_and_ends_with_the_refusal() {
        assertEquals(listOf(yes, always, no), question(QuestionKind.APPROVAL, no, always, yes).ordered)
    }

    @Test
    fun a_notification_has_room_for_both_sides_of_an_approval() {
        assertEquals(listOf(yes, always, no), answersShown(question(QuestionKind.APPROVAL, yes, always, edits, no)))
        val picks = List(5) { choice("$it", ChoiceKind.PICK) }
        assertEquals(picks.take(3), answersShown(question(QuestionKind.QUESTION, *picks.toTypedArray())))
    }

    @Test
    fun what_the_agent_recommends_is_told_from_its_words() {
        val tagged = choice("SQLite (Recommended)", ChoiceKind.PICK, "One file").labelled()
        assertEquals("SQLite", tagged.label)
        assertTrue(tagged.recommended)
        val behind = choice("SQLite", ChoiceKind.PICK, "（推奨）").labelled()
        assertTrue(behind.recommended)
        assertNull(behind.detail)
        assertFalse(choice("Recommended reading", ChoiceKind.PICK).labelled().recommended)
    }

    @Test
    fun the_heading_stands_for_the_agents_own_question() {
        fun said(text: String, code: String?) = Question(QuestionKind.APPROVAL, "", text, code, choices = listOf(yes, no), seen = "s").said
        assertEquals("Install the packages", said("Install the packages\n\nDo you want to proceed?", "npm install"))
        assertEquals("", said("Do you want to proceed?", "npm install"))
        assertEquals("Trust this folder?", said("Trust this folder?", null))
    }

    @Test
    fun a_change_is_told_from_a_command() {
        assertTrue(isPatch("@@ -1,2 +1,2 @@\n-a\n+b"))
        assertTrue(isPatch(" 12  fn main() {\n 13 -    old\n 13 +    new"))
        assertFalse(isPatch("npm install"))
        assertFalse(isPatch("git diff --stat\nls -l"))
    }

    @Test
    fun a_long_command_is_said_in_short() {
        assertEquals("cargo test", inShort("cargo test\n"))
        assertEquals("set -eu", inShort("set -eu\n" + "echo step\n".repeat(200)))
        val long = "cargo build --release && ".repeat(20)
        assertEquals(long.take(100).trimEnd() + "…", inShort(long))
    }
}
