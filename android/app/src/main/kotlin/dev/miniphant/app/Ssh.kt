package dev.miniphant.app

import android.content.res.Resources
import uniffi.mphant_ffi.SshException

/** The line that puts Miniphant on a machine or updates it there, as the README has it. */
const val INSTALL_LINE = "curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh"

/** Why [host] was not reached over SSH, in a sentence that says what to do; [byKey] says what was signed in with. */
fun SshException.explain(resources: Resources, host: String, byKey: Boolean): String = when (this) {
    is SshException.HostKeyUnknown -> resources.getString(R.string.host_key_body, host)
    is SshException.HostKeyChanged -> resources.getString(R.string.host_key_changed_body, host)
    is SshException.SignInRefused -> resources.getString(if (byKey) R.string.ssh_refused_key else R.string.ssh_refused_password, host)
    is SshException.HungUp -> resources.getString(R.string.ssh_hung_up, host)
    is SshException.NoHub -> resources.getString(R.string.no_hub_title, host)
    is SshException.HubTooOld -> resources.getString(R.string.hub_old_title, host)
    is SshException.HubStopped, is SshException.JoinAgain -> resources.getString(R.string.machine_hub_stopped_hint)
    is SshException.ForwardingOff -> resources.getString(R.string.ssh_forwarding_off, host)
    is SshException.Unreachable -> resources.getString(R.string.ssh_unreachable, host)
    is SshException.Failed -> reason
}

/** `ann@studio.local:22` as it is kept, read back. */
fun sshAddress(text: String): Triple<String, String, Int>? {
    val user = text.substringBefore('@', "").ifEmpty { return null }
    val rest = text.substringAfter('@')
    val port = rest.substringAfterLast(':', "").toIntOrNull() ?: return null
    return Triple(user, rest.substringBeforeLast(':'), port)
}

/** What a machine is called until it has a name: the first part of its host name, or the whole of an address. */
fun shortHost(host: String): String =
    if (':' in host || host.all { it.isDigit() || it == '.' }) host else host.substringBefore('.')

/** Which file of the machine holds the public half of a host key given as `ssh-ed25519 AAAA…`. */
fun hostKeyFile(hostKey: String): String {
    val kind = when {
        "ecdsa" in hostKey.substringBefore(' ') -> "ecdsa"
        "rsa" in hostKey.substringBefore(' ') -> "rsa"
        else -> "ed25519"
    }
    return "/etc/ssh/ssh_host_${kind}_key.pub"
}
