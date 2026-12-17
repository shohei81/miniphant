package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.CheckHint

class ConnectionAdviceTest {
    private val home = "192.168.1.20:47186"

    @Test
    fun a_refused_local_network_comes_first_when_the_home_address_did_not_answer() {
        assertEquals(
            listOf(CheckAdvice.LocalNetwork, CheckAdvice.HubAwake, CheckAdvice.RelayReachable),
            checkAdvice(listOf(CheckHint.HUB_AWAKE, CheckHint.RELAY_REACHABLE), true, false, home),
        )
    }

    @Test
    fun the_permission_is_not_blamed_when_granted_or_for_an_address_off_the_local_network() {
        val hints = listOf(CheckHint.HUB_AWAKE, CheckHint.NO_RELAY)
        val expected = listOf(CheckAdvice.HubAwake, CheckAdvice.NoRelay)
        assertEquals(expected, checkAdvice(hints, directUnanswered = true, localNetworkGranted = true, address = home))
        assertEquals(expected, checkAdvice(hints, true, false, "100.101.102.103:47186"))
    }

    @Test
    fun the_permission_is_not_blamed_when_the_address_answered_or_was_not_tried() {
        assertEquals(
            listOf(CheckAdvice.HubAwake, CheckAdvice.HubOnRelay),
            checkAdvice(listOf(CheckHint.HUB_AWAKE, CheckHint.HUB_ON_RELAY), false, false, ""),
        )
        assertEquals(listOf(CheckAdvice.OtherHub), checkAdvice(listOf(CheckHint.OTHER_HUB), false, false, home))
    }

    @Test
    fun a_revoked_phone_hears_only_that() {
        assertEquals(listOf(CheckAdvice.Revoked), checkAdvice(listOf(CheckHint.REVOKED), true, false, home))
    }
}
