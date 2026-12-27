package dev.miniphant.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.Away
import uniffi.mphant_ffi.Status

class CatchUpJobTest {
    private fun machine(status: Status, on: Boolean = true, pairAgain: Boolean = false) =
        MachineState("m", null, "mac", status, snapshot = null, pairAgain = pairAgain, on = on)

    private val here = machine(Status.Connected)

    @Test
    fun a_catch_up_waits_for_a_machine_that_may_still_answer() {
        assertFalse(listOf(here, machine(Status.Connecting)).settled)
        assertFalse(listOf(here, machine(Status.Retrying("asleep", Away.SILENT))).settled)
        assertTrue(listOf(here, machine(Status.Rejected), machine(Status.Outdated)).settled)
    }

    @Test
    fun a_catch_up_does_not_wait_for_a_machine_that_needs_the_user() {
        assertTrue(listOf(here, machine(Status.Connecting, on = false)).settled)
        assertTrue(listOf(here, machine(Status.Connecting, pairAgain = true)).settled)
    }
}
