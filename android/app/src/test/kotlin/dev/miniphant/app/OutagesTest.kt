package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.Status

class OutagesTest {
    private val stored = preferences()
    private var now = 100_000L

    private fun outages(ended: Ended? = null) = Outages(stored, ended) { now }

    private fun studio(status: Status, on: Boolean = true) = listOf(MachineState("m", null, "studio", status, null, on = on))

    @Test
    fun what_was_lost_and_came_back_is_told_with_its_times() {
        val outages = outages()
        outages.machinesChanged(studio(Status.Connected))
        now = 200_000
        outages.machinesChanged(studio(Status.Connecting))
        assertEquals(listOf(Outage("m", 200_000, null, null)), outages.of("m"))
        now = 260_000
        outages.machinesChanged(studio(Status.Connected))
        assertEquals(listOf(Outage("m", 200_000, 260_000, null)), outages.of("m"))
    }

    @Test
    fun a_reconnect_within_seconds_and_a_machine_left_out_are_none() {
        val outages = outages()
        outages.machinesChanged(studio(Status.Connecting))
        now += 1_000
        outages.machinesChanged(studio(Status.Connected))
        outages.machinesChanged(studio(Status.Connecting, on = false))
        assertEquals(emptyList<Outage>(), outages.of("m"))
    }

    @Test
    fun the_time_the_app_did_not_run_counts() {
        outages().machinesChanged(studio(Status.Connected))
        now = 900_000
        val next = outages(Ended(300_000, "LOW_MEMORY"))
        next.machinesChanged(studio(Status.Connecting))
        now = 901_000
        next.machinesChanged(studio(Status.Connected))
        assertEquals(listOf(Outage("m", 300_000, 901_000, "LOW_MEMORY")), next.of("m"))
        // What comes later has another reason, and a new process knows what was written down.
        now = 950_000
        next.machinesChanged(studio(Status.Connecting))
        assertEquals(listOf(950_000L to null, 300_000L to "LOW_MEMORY"), outages().of("m").map { it.from to it.why })
    }

    @Test
    fun what_was_lost_as_the_phone_went_off_has_its_reason() {
        val outages = outages()
        outages.machinesChanged(studio(Status.Connecting))
        now = 500_000
        val next = outages(Ended(101_000, "PHONE_RESTARTED"))
        next.machinesChanged(studio(Status.Connecting))
        assertEquals(listOf(Outage("m", 100_000, null, "PHONE_RESTARTED")), next.of("m"))
    }

    @Test
    fun what_is_older_than_a_day_and_what_was_removed_is_forgotten() {
        val outages = outages()
        outages.machinesChanged(studio(Status.Connecting))
        now += 60_000
        outages.machinesChanged(studio(Status.Connected))
        now += 25 * 60 * 60 * 1000L
        outages.machinesChanged(studio(Status.Connecting))
        assertEquals(1, outages.of("m").size)
        outages.machinesChanged(emptyList())
        assertEquals(emptyList<Outage>(), outages.of("m"))
    }
}
