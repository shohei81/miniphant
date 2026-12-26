package dev.miniphant.app.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class ReorderTest {
    @Test
    fun a_row_moves_and_the_others_keep_their_order() {
        assertEquals(listOf(2, 3, 1, 4), moved(listOf(1, 2, 3, 4), from = 0, to = 2))
        assertEquals(listOf(4, 1, 2, 3), moved(listOf(1, 2, 3, 4), from = 3, to = 0))
        assertEquals(listOf(1, 2), moved(listOf(1, 2), from = 1, to = 2))
    }
}
