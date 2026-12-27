package dev.miniphant.app

import android.content.ContextWrapper
import android.content.pm.PackageManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test
import uniffi.mphant_ffi.Machine
import uniffi.mphant_ffi.Status

class UpdatesTest {
    private fun newer(own: String?, vararg machines: String?) = newer(Release.of(own), machines.toList())?.toString()

    /** The app goes for the release. */
    private class Fetching : Exception()

    /** What the job is told by an app at 0.1.10 whose machine has 0.1.11. */
    private fun alone(allowed: Boolean = true, choose: Habits.() -> Unit = {}): Boolean {
        val preferences = preferences()
        val context = object : ContextWrapper(null) {
            override fun getSharedPreferences(name: String, mode: Int) = preferences
            override fun getPackageManager(): PackageManager = throw Fetching()
        }
        val habits = Habits(context).apply(choose)
        val updates = Updates(context, habits, CoroutineScope(Dispatchers.Unconfined), ConnectionLog(), Release.of("0.1.10")) { allowed }
        updates.machinesChanged(listOf(MachineState("m", null, "mac", Status.Connected, Machine("mac", 1u, "0.1.11", true, emptyList()))))
        return runBlocking { updates.alone() }
    }

    @Test
    fun the_job_comes_again_only_for_what_it_may_take() {
        assertThrows(Fetching::class.java) { alone() }
        assertFalse(alone { updatesAlone.value = false })
        assertFalse(alone(allowed = false))
        assertFalse(alone { updateRefused.value = "0.1.11" })
    }

    @Test
    fun a_download_of_unknown_size_says_no_nonsense() {
        assertEquals(25, percent(1L shl 16, 1L shl 18))
        assertEquals(0, percent(1L shl 16, -1))
        assertEquals(0, percent(1L shl 16, 0))
    }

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
