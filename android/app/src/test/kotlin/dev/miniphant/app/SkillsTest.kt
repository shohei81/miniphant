package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SkillsTest {
    private val all = listOf("inbox", "notes", "travel")

    @Test
    fun turning_one_off_from_every_skill_keeps_the_rest() {
        assertEquals(listOf("inbox", "travel"), skillsAfter(null, all, "notes", on = false))
    }

    @Test
    fun switches_add_and_remove_from_the_chosen_list() {
        assertEquals(listOf("inbox", "notes"), skillsAfter(listOf("inbox"), all, "notes", on = true))
        assertEquals(listOf("inbox"), skillsAfter(listOf("inbox"), all, "inbox", on = true))
        assertEquals(emptyList<String>(), skillsAfter(listOf("inbox"), all, "inbox", on = false))
    }

    @Test
    fun the_every_skill_switch_chooses_null_or_what_there_is_now() {
        assertNull(everySkill(true, all))
        assertEquals(all, everySkill(false, all))
    }

    @Test
    fun pictures_shrink_by_powers_of_two_and_bad_sizes_are_refused() {
        assertEquals(1, pictureSampleSize(1280, 800, 1024))
        assertEquals(2, pictureSampleSize(2560, 800, 1024))
        assertEquals(4, pictureSampleSize(100, 8000, 1024))
        assertEquals(0, pictureSampleSize(0, 800, 1024))
        assertEquals(0, pictureSampleSize(-1, -1, 1024))
    }

    @Test
    fun only_jpeg_bytes_are_decoded() {
        assertTrue(looksLikeJpeg(byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte())))
        assertFalse(looksLikeJpeg(ByteArray(0)))
        assertFalse(looksLikeJpeg("not a jpeg".toByteArray()))
    }
}
