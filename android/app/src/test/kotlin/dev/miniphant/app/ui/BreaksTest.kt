package dev.miniphant.app.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class BreaksTest {
    /** With `|` where a line may end and `~` where it may not. */
    private fun String.marked() = replace('\u200B', '|').replace('\u2060', '~')

    @Test
    fun a_command_breaks_after_slashes_and_not_in_its_options() {
        assertEquals("rm -~rf ./src/|app -~-~dry-~run", breaking("rm -rf ./src/app --dry-run").marked())
        assertEquals("curl https://a.b/|c", breaking("curl https://a.b/c").marked())
    }

    @Test
    fun a_short_one_in_a_sentence_stays_whole() {
        assertEquals("git ~log ~-~1", breakingInText("git log -1").marked())
    }

    @Test
    fun what_stands_on_one_line_is_copied_on_one() {
        val selected = "1.$THEN_SPACE\n${breakingInText("scripts/clean.sh")} is new\nstep$THEN_TAB\n${THEN_TAB}\nafter\ncheck$THEN_TAB"
        assertEquals("1. scripts/clean.sh is new\nstep\t\tafter\ncheck", copied(selected))
    }
}
