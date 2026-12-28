package dev.miniphant.app

import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import java.io.FileNotFoundException
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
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
        val updates = Updates(context, habits, CoroutineScope(Dispatchers.Unconfined), ConnectionLog(), Release.of("0.1.10"), { allowed })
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

    /** An app at 0.1.11 whose machine has 0.1.13, and what its carrier meets on the way. */
    private class Phone(var allowed: Boolean = true, var meets: Exception? = null) {
        var asked = 0
        var brought = 0
        var onTheWay = {}
        private val preferences = preferences()
        private val context = object : ContextWrapper(null) {
            override fun getSharedPreferences(name: String, mode: Int) = preferences
            override fun getSystemService(name: String): Any? = null
            override fun startActivity(intent: Intent?) {
                asked++
            }
        }
        val habits = Habits(context)
        val updates = start()

        fun start() = Updates(context, habits, CoroutineScope(Dispatchers.Unconfined), ConnectionLog(), Release.of("0.1.11"), { allowed }) { release, tell ->
            tell(Update.Loading(release, 50))
            meets?.let { throw it }
            onTheWay()
            tell(Update.Installing(release, ++brought))
        }.also {
            it.machinesChanged(listOf(MachineState("m", null, "mac", Status.Connected, Machine("mac", 1u, "0.1.13", true, emptyList()))))
        }

        fun says(status: Int, message: String? = null, question: Intent? = null, of: Int = brought) = updates.answered(of, status, message, question)

        val at get() = (updates.state.value as? Update.Stopped)?.at
    }

    private val question = object : Intent() {
        override fun addFlags(flags: Int) = this
    }

    @Test
    fun without_the_permission_it_stops_there_and_goes_on_once_it_is_given() {
        val phone = Phone(allowed = false)
        assertTrue(phone.updates.state.value is Update.There)
        phone.updates.install()
        assertEquals(Stop.Permission, phone.at)
        phone.updates.back()
        assertEquals(Stop.Permission, phone.at)
        // Also when Android ended the app meanwhile.
        assertEquals(Stop.Permission, (phone.start().state.value as Update.Stopped).at)
        phone.allowed = true
        phone.updates.back()
        assertTrue(phone.updates.state.value is Update.Installing)
        assertEquals("0.1.11", phone.updates.here)
    }

    @Test
    fun a_question_that_is_left_or_turned_down_says_so() {
        val phone = Phone()
        phone.updates.install()
        // Android tells nothing when it is left with Home, or could not be shown.
        phone.says(PackageInstaller.STATUS_PENDING_USER_ACTION, question = question)
        assertEquals(1, phone.asked)
        assertEquals(Stop.Question, phone.at)
        phone.says(PackageInstaller.STATUS_FAILURE_ABORTED, "INSTALL_FAILED_ABORTED: User rejected permissions")
        assertEquals(Stop.Question, phone.at)
        assertEquals("0.1.13", phone.habits.updateRefused.value)
        phone.updates.install()
        assertTrue(phone.updates.state.value is Update.Installing)
        // What Android says late of the one before is no news of this one.
        phone.says(PackageInstaller.STATUS_FAILURE_ABORTED, "Session was abandoned", of = 1)
        assertTrue(phone.updates.state.value is Update.Installing)
    }

    @Test
    fun giving_up_the_one_before_does_not_keep_android_from_asking_again() {
        val phone = Phone()
        phone.updates.install()
        phone.onTheWay = { phone.says(PackageInstaller.STATUS_FAILURE_ABORTED, "INSTALL_FAILED_ABORTED: Session was abandoned") }
        phone.updates.install()
        phone.says(PackageInstaller.STATUS_PENDING_USER_ACTION, question = question)
        assertEquals(1, phone.asked)
    }

    @Test
    fun what_play_protect_stops_or_leaves_open_says_so() {
        val phone = Phone()
        phone.updates.install()
        phone.says(PackageInstaller.STATUS_FAILURE_ABORTED, "INSTALL_FAILED_VERIFICATION_FAILURE: Install not allowed for file:///data/app/vmdl1.tmp")
        assertEquals(Stop.PlayProtect, phone.at)
        phone.updates.install()
        phone.updates.unanswered()
        assertEquals(Stop.PlayProtect, phone.at)
    }

    @Test
    fun what_breaks_off_or_is_turned_down_says_where() {
        for ((meets, at) in listOf(FileNotFoundException() to Stop.Missing, IOException() to Stop.BrokeOff, SecurityException() to Stop.TurnedDown)) {
            val phone = Phone(meets = meets)
            phone.updates.install()
            assertEquals(at, phone.at)
            phone.meets = null
            phone.updates.install()
            assertTrue(phone.updates.state.value is Update.Installing)
            phone.says(PackageInstaller.STATUS_FAILURE_CONFLICT, "INSTALL_FAILED_UPDATE_INCOMPATIBLE")
            assertEquals(Stop.TurnedDown, phone.at)
        }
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
