package dev.miniphant.app

import java.net.InetAddress
import uniffi.mphant_ffi.Away
import uniffi.mphant_ffi.Status

/** A network by one of its addresses and how many bits of that all of them share. */
data class Net(val address: String, val bits: Int) {
    fun holds(other: String): Boolean {
        val here = numbers(address) ?: return false
        val there = numbers(other) ?: return false
        return here.size == there.size && (0 until bits).all { bit -> here.bit(bit) == there.bit(bit) }
    }

    private fun ByteArray.bit(at: Int): Int = this[at / 8].toInt() shr (7 - at % 8) and 1
}

/** The address in numbers; null for a name, which is not looked up. */
private fun numbers(address: String): ByteArray? =
    if (':' in address || address.all { it.isDigit() || it == '.' }) InetAddress.getByName(address).address else null

/** What Tailscale gives addresses from. */
private val TAILSCALE = Net("100.64.0.0", 10)

fun isTailscales(address: String): Boolean = TAILSCALE.holds(address)

/** Where this phone is, as far as it matters for the way to a machine. */
data class Place(
    /** It has a network at all. */
    val online: Boolean = true,
    /** Tailscale is on here. */
    val tailscale: Boolean = false,
    /** The Wi-Fi or wired networks it is on. */
    val networks: Set<Net> = emptySet(),
    /** Android lets the app connect to machines on them. */
    val allowed: Boolean = true,
)

/** Why a machine does not answer, as far as this phone can tell. */
enum class Silence {
    /** The phone has no network. */
    Offline,

    /** The phone is where the machine is, but may not look for it. */
    NotAllowed,

    /** The way is there: the machine sleeps, is off, or its hub does not run. */
    Asleep,

    /** The machine is reached from anywhere, once Tailscale is on here. */
    TailscaleOff,

    /** The machine is reached on its own network only, and the phone is elsewhere. */
    HomeOnly,
}

/** Why the machine with these [addresses], as its login names them, does not answer a phone in this [place]. */
fun silence(addresses: List<String>, place: Place): Silence {
    val anywhere = addresses.any(::isTailscales)
    val local = addresses.filter { !isTailscales(it) && numbers(it) != null }
    return when {
        !place.online -> Silence.Offline
        local.any { at -> place.networks.any { it.holds(at) } } -> if (place.allowed) Silence.Asleep else Silence.NotAllowed
        anywhere -> if (place.tailscale) Silence.Asleep else Silence.TailscaleOff
        // It has only a name, which says nothing of where it is.
        local.isEmpty() -> Silence.Asleep
        else -> Silence.HomeOnly
    }
}

/** The machine with what a phone in this [place] can tell of its silence. */
fun MachineState.seenFrom(place: Place): MachineState {
    val trouble = (status as? Status.Retrying)?.trouble
    val silent = active && ssh == null && !demo && (trouble == Away.SILENT || trouble == Away.OTHER)
    return copy(silence = if (silent) silence(addresses, place) else null)
}

/** The steps to reach a machine from anywhere, in their order. */
enum class AnywhereStep { Get, TurnOn, There, Try }

/** The steps that are done: the app is [installed], Tailscale is on in this [place], the machine has its address too, and it was reached there. */
fun MachineState.stepsDone(installed: Boolean, place: Place): Set<AnywhereStep> = buildSet {
    if (installed || place.tailscale) add(AnywhereStep.Get)
    if (place.tailscale) add(AnywhereStep.TurnOn)
    if (anywhere) add(AnywhereStep.There)
    if (proven) add(AnywhereStep.Try)
}
