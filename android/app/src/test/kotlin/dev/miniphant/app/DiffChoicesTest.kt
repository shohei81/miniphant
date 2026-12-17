package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.DiffTurn

class DiffChoicesTest {
    private val turns = listOf(DiffTurn(1u, 100u, 2u), DiffTurn(2u, 200u, null))

    @Test
    fun the_working_tree_comes_first_then_the_newest_turn() {
        assertEquals(
            listOf(DiffChoice(null, 4), DiffChoice(2u, null), DiffChoice(1u, 2)),
            diffChoices(turns, shown = null, shownFiles = 4),
        )
    }

    @Test
    fun the_working_tree_counts_its_files_only_while_shown() {
        assertEquals(DiffChoice(null, null), diffChoices(turns, shown = 1u, shownFiles = 2).first())
    }
}
