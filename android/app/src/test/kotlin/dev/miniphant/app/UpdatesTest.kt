package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class UpdatesTest {
    private fun newer(own: String?, vararg machines: String?) = newer(Release.of(own), machines.toList())?.toString()

    @Test
    fun the_app_follows_the_newest_of_its_machines() {
        assertEquals("0.1.11", newer("0.1.10", "0.1.9", "0.1.11", "0.1.10"))
        // As numbers, and part by part.
        assertEquals("0.1.10", newer("0.1.9", "0.1.10"))
        assertEquals("1.0.0", newer("0.9.99", "1.0.0"))
        assertNull(newer("0.1.11", "0.1.11", "0.1.10"))
        assertNull(newer("0.2.0", "0.1.99"))
        assertNull(newer("0.1.10"))
        // One from before machines said it.
        assertNull(newer("0.1.10", null))
    }

    @Test
    fun only_a_release_is_followed_and_only_by_one() {
        for (odd in listOf("0.2.0-beta.1", "0.2", "0.2.0.1", "v0.2.0", "../0.2.0", "0.2.0/x", "", "99999.0.0")) assertNull(newer("0.1.10", odd))
        for (own in listOf("0.0.1-debug", "0.1.10-debug-signed", null)) assertNull(newer(own, "0.1.11"))
    }
}
