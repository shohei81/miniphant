package dev.miniphant.app

import dev.miniphant.app.ui.attachedPictures
import org.junit.Assert.assertEquals
import org.junit.Test

class PromptTest {
    @Test
    fun attached_files_lead_the_prompt_and_show_as_pictures_in_the_conversation() {
        val prompt = promptOf(listOf("/up/1.png", "/up/2.JPG"), " What is wrong here? ")
        assertEquals("/up/1.png\n/up/2.JPG\nWhat is wrong here?", prompt)
        assertEquals(listOf("/up/1.png", "/up/2.JPG") to "What is wrong here?", attachedPictures(prompt))
    }

    @Test
    fun a_path_that_is_no_picture_stays_in_the_text() {
        val prompt = promptOf(listOf("/up/log.txt"), "Read it")
        assertEquals(emptyList<String>() to prompt, attachedPictures(prompt))
    }
}
