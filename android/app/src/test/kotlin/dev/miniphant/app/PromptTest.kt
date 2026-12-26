package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test

class PromptTest {
    @Test
    fun attached_files_lead_the_prompt() {
        assertEquals("/up/1.png\n/up/log.txt\nWhat is wrong here?", promptOf(listOf("/up/1.png", "/up/log.txt"), " What is wrong here? "))
        assertEquals("/up/1.png", promptOf(listOf("/up/1.png"), " "))
    }
}
