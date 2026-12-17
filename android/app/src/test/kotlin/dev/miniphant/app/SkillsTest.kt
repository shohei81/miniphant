package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SkillsTest {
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
