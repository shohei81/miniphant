package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.CheckHint

class ConnectionAdviceTest {
    @Test
    fun a_refused_local_network_comes_first_when_only_a_direct_way_is_left() {
        assertEquals(
            listOf(CheckAdvice.LocalNetwork, CheckAdvice.HubAwake, CheckAdvice.NoRelay),
            checkAdvice(listOf(CheckHint.HUB_AWAKE, CheckHint.NO_RELAY), onlyDirect = true, localNetworkGranted = false),
        )
    }

    @Test
    fun the_permission_is_not_blamed_when_granted_or_while_a_relay_leads_there() {
        val hints = listOf(CheckHint.HUB_AWAKE)
        assertEquals(listOf(CheckAdvice.HubAwake), checkAdvice(hints, onlyDirect = true, localNetworkGranted = true))
        assertEquals(listOf(CheckAdvice.HubAwake), checkAdvice(hints, onlyDirect = false, localNetworkGranted = false))
    }

    @Test
    fun a_revoked_phone_hears_only_that() {
        assertEquals(listOf(CheckAdvice.Revoked), checkAdvice(listOf(CheckHint.REVOKED), onlyDirect = true, localNetworkGranted = false))
    }
}
