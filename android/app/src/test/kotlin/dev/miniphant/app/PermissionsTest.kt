package dev.miniphant.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PermissionsTest {
    @Test
    fun a_refused_local_network_is_named_for_local_hosts_only() {
        assertTrue(localNetworkRefused(retrying = true, granted = false, address = "192.168.1.20:47186"))
        assertTrue(localNetworkRefused(retrying = true, granted = false, address = "10.0.2.2:47186"))
        assertTrue(localNetworkRefused(retrying = true, granted = false, address = "172.20.0.5:47186"))
        assertTrue(localNetworkRefused(retrying = true, granted = false, address = "[fe80::1]:47186"))
        assertTrue(localNetworkRefused(retrying = true, granted = false, address = "mac-mini.local:47186"))
        assertFalse(localNetworkRefused(retrying = true, granted = false, address = "172.32.0.5:47186"))
        assertFalse(localNetworkRefused(retrying = true, granted = false, address = "100.101.102.103:47186"))
        assertFalse(localNetworkRefused(retrying = true, granted = false, address = "[2001:db8::1]:47186"))
    }

    @Test
    fun a_granted_permission_or_a_machine_not_retrying_is_not_blamed() {
        assertFalse(localNetworkRefused(retrying = true, granted = true, address = "192.168.1.20:47186"))
        assertFalse(localNetworkRefused(retrying = false, granted = false, address = "192.168.1.20:47186"))
    }
}
