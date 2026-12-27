package dev.miniphant.app.terminal

import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test
import uniffi.mphant_ffi.ScreenRun

class CellsTest {
    /** The characters these tests use that take two columns. */
    private val wide = { c: Int -> c in 0x3040..0x9fff }

    private fun run(text: String, cells: Int) = ScreenRun(text, cells.toUInt(), null, null, false, false, false, false, false, false)

    private val line = listOf(run("see ", 4), run("端末 src/a.rs", 13), run("   ", 3))

    @Test
    fun columns_are_cut_by_cells_not_characters() {
        assertEquals("端末", textIn(line, 4, 8, wide))
        assertEquals("see 端末 src/a.rs", textIn(line, 0, Int.MAX_VALUE, wide))
    }

    @Test
    fun a_long_press_takes_the_whole_path() {
        assertEquals(9..16, wordAt(line, 12, wide))
        assertEquals(4..7, wordAt(line, 5, wide))
        assertEquals(3..3, wordAt(line, 3, wide))
    }

    @Test
    fun a_mark_shares_the_cell_of_its_letter() {
        val cells = ArrayList<Pair<String, Int>>()
        eachCell("e\u0301字", wide) { start, end, count -> cells += "e\u0301字".substring(start, end) to count }
        assertEquals(listOf("e\u0301" to 1, "字" to 2), cells)
    }

    @Test
    fun frames_and_blocks_are_drawn_and_every_other_character_is_the_fonts() {
        assertEquals(Arms(1, 0, 1, 0), armsOf('─'))
        assertEquals(Arms(1, 3, 1, 3), armsOf('╫'))
        assertEquals(Arms(0, 2, 0, 1), armsOf('╿'))
        assertEquals(listOf(null, null, null), listOf('a', '╱', '▀').map(::armsOf))
        assertEquals(listOf(0f, 0f, 1f, 0.5f), blockOf('▀')?.toList())
        assertEquals(listOf(0.5f, 0f, 1f, 0.5f), blockOf('▝')?.toList())
        assertEquals(listOf(null, null, null, null), listOf('a', '╿', '▟', '■').map(::blockOf))
    }

    @Test
    fun a_sign_stays_a_sign_and_letters_stay_as_they_are() {
        assertEquals("✔\uFE0E", signOf('✔'))
        assertEquals("\u25CF", signOf('\u23FA'))
        assertEquals(listOf(null, null, null), listOf('é', '端', '\u3000').map(::signOf))
    }

    @Test
    fun a_cell_drawn_again_makes_nothing_new() {
        assertSame(blockOf('▀'), blockOf('▀'))
        assertSame(signOf('✔'), signOf('✔'))
    }

    @Test
    fun a_corrected_word_takes_back_only_what_differs() {
        assertEquals(0 to "l", correction("hel", "hell"))
        assertEquals(2 to "the", correction("teh", "tthe"))
        assertEquals(1 to "", correction("a😀", "a"))
    }

    @Test
    fun a_letter_the_keyboard_took_back_is_not_taken_back_again() {
        assertEquals(0 to "", correction(shortened("hel"), "he"))
        assertEquals(0 to "llo", correction(shortened("hel"), "hello"))
        assertEquals(0 to "b", correction(shortened("a😀"), "ab"))
        assertEquals(0 to "a", correction(shortened(""), "a"))
    }
}
