package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SshTest {
    @Test
    fun an_address_is_read_back() {
        assertEquals(Triple("ann", "studio.local", 22), sshAddress("ann@studio.local:22"))
        assertEquals(Triple("ann", "fe80::1", 2222), sshAddress("ann@fe80::1:2222"))
        assertNull(sshAddress("studio.local:22"))
    }

    @Test
    fun a_machine_is_called_after_its_host_and_an_address_stays_whole() {
        assertEquals("studio", shortHost("studio.example.net"))
        assertEquals("10.0.2.2", shortHost("10.0.2.2"))
        assertEquals("fe80::1", shortHost("fe80::1"))
    }

    @Test
    fun a_fingerprint_is_the_one_ssh_keygen_prints() {
        val line = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl github.com"
        assertEquals("SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU", fingerprintOf(line))
        assertEquals("", fingerprintOf("nothing"))
    }
}
