package dev.miniphant.app.ui

import dev.miniphant.app.Markdown
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole

class WordsTest {
    private var parses = 0
    private val words = Words {
        parses++
        Markdown.parse(it)
    }

    private fun message(seq: Int, role: ChatRole, text: String) =
        ChatMessage(seq.toULong(), seq.toLong(), role, text, done = true, failed = false, step = null)

    @Test
    fun a_search_finds_what_a_message_shows_not_how_it_is_written() {
        val table = "| test | b |\n| --- | --- |\n| 1 | **te**st |"
        val said = listOf(
            message(1, ChatRole.USER, "**test**, Test"),
            message(2, ChatRole.AGENT, "# A te**st**\n- [test](https://test.dev)\n\n> `test`\n\n$table"),
            message(3, ChatRole.ACTION, "cargo test"),
        )
        assertEquals(listOf(2, 5, 1), words.matches(said, "test"))
        assertEquals(listOf(2, 0, 0), words.matches(said, "**"))
    }

    @Test
    fun a_letter_typed_and_a_word_that_arrives_do_not_read_the_whole_conversation_again() {
        val replies = List(1000) { message(it, ChatRole.AGENT, "Reply **$it**") }
        for (query in listOf("r", "re", "rep")) words.matches(replies, query)
        assertEquals(1000, parses)

        val grown = replies.dropLast(1) + message(999, ChatRole.AGENT, "Reply **999** goes on")
        assertEquals(1000, words.matches(grown, "rep").sum())
        assertEquals(1001, parses)
    }
}
