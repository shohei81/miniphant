package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.CheckHint

class ConnectionAdviceTest {
    @Test
    fun a_refused_local_network_comes_first_for_a_silent_machine() {
        assertEquals(
            listOf(CheckAdvice.LocalNetwork, CheckAdvice.HubAwake, CheckAdvice.SameNetwork),
            checkAdvice(listOf(CheckHint.HUB_AWAKE, CheckHint.SAME_NETWORK), localNetworkGranted = false),
        )
        assertEquals(
            listOf(CheckAdvice.LocalNetwork, CheckAdvice.HubAwake, CheckAdvice.TailscaleOn),
            checkAdvice(listOf(CheckHint.HUB_AWAKE, CheckHint.TAILSCALE_ON), localNetworkGranted = false),
        )
    }

    @Test
    fun the_permission_is_not_blamed_when_granted() {
        assertEquals(
            listOf(CheckAdvice.HubAwake, CheckAdvice.SameNetwork),
            checkAdvice(listOf(CheckHint.HUB_AWAKE, CheckHint.SAME_NETWORK), localNetworkGranted = true),
        )
    }

    @Test
    fun a_revoked_phone_hears_only_that() {
        assertEquals(listOf(CheckAdvice.Revoked), checkAdvice(listOf(CheckHint.REVOKED), localNetworkGranted = false))
    }
}
