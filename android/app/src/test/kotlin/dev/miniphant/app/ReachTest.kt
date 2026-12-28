package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.Away
import uniffi.mphant_ffi.Status

class ReachTest {
    private val home = setOf(Net("192.168.1.7", 24))
    private val cafe = setOf(Net("10.20.30.40", 20))
    private val atHome = listOf("192.168.1.20", "studio.local")
    private val anywhere = atHome + "100.101.102.103"

    @Test
    fun a_network_holds_what_shares_its_bits() {
        assertTrue(Net("10.20.30.40", 20).holds("10.20.17.1"))
        assertFalse(Net("10.20.30.40", 20).holds("10.20.40.1"))
        assertTrue(Net("fd00:1:2:3::7", 64).holds("fd00:1:2:3:aa::1"))
        assertFalse(Net("fd00:1:2:3::7", 64).holds("192.168.1.20"))
        assertFalse(Net("192.168.1.7", 24).holds("studio.local"))
    }

    @Test
    fun at_home_a_silent_machine_sleeps_whatever_else_there_is() {
        for (addresses in listOf(atHome, anywhere)) for (tailscale in listOf(false, true)) {
            assertEquals(Silence.Asleep, silence(addresses, Place(tailscale = tailscale, networks = home)))
        }
        assertEquals(Silence.NotAllowed, silence(atHome, Place(networks = home, allowed = false)))
    }

    @Test
    fun away_it_depends_on_tailscale_at_both_ends() {
        // On mobile data the phone is on no network of its own.
        for (networks in listOf(cafe, emptySet())) {
            assertEquals(Silence.HomeOnly, silence(atHome, Place(networks = networks)))
            assertEquals(Silence.HomeOnly, silence(atHome, Place(tailscale = true, networks = networks)))
            assertEquals(Silence.TailscaleOff, silence(anywhere, Place(networks = networks)))
            assertEquals(Silence.Asleep, silence(anywhere, Place(tailscale = true, networks = networks)))
        }
        assertEquals(Silence.Offline, silence(anywhere, Place(online = false)))
        // Its name alone does not say that the phone is elsewhere.
        assertEquals(Silence.Asleep, silence(listOf("studio.local"), Place(networks = cafe)))
    }

    @Test
    fun only_a_machine_that_says_nothing_is_silent() {
        fun seen(status: Status, ssh: String? = null) =
            MachineState("m", null, "studio", status, null, ssh = ssh, addresses = atHome).seenFrom(Place(networks = cafe)).silence
        assertEquals(Silence.HomeOnly, seen(Status.Retrying("timed out", Away.SILENT)))
        assertEquals(null, seen(Status.Retrying("no hub", Away.NO_HUB)))
        assertEquals(null, seen(Status.Connected))
        assertEquals(null, seen(Status.Retrying("timed out", Away.SILENT), ssh = "ann@studio"))
    }

    @Test
    fun steps_are_ticked_as_they_are_seen() {
        val machine = MachineState("m", null, "studio", Status.Connected, null, addresses = atHome)
        assertEquals(emptySet<AnywhereStep>(), machine.stepsDone(installed = false, Place()))
        // Somebody may have it from elsewhere than its own app.
        assertEquals(setOf(AnywhereStep.Get, AnywhereStep.TurnOn), machine.stepsDone(installed = false, Place(tailscale = true)))
        assertEquals(AnywhereStep.entries.toSet(), machine.copy(addresses = anywhere, proven = true).stepsDone(installed = true, Place(tailscale = true)))
    }
}
