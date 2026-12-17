package dev.miniphant.app

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.ContextCompat

private fun Context.granted(permission: String): Boolean =
    ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED

/** Whether a call can hear the user. Asked for when the first call starts. */
fun Context.hasMicrophone(): Boolean = granted(Manifest.permission.RECORD_AUDIO)

/**
 * False when Android keeps the app from connecting to addresses on the local
 * network, which is where a hub usually is. Connections then time out
 * without any other sign of the cause.
 */
fun Context.hasLocalNetworkAccess(): Boolean =
    Build.VERSION.SDK_INT < Build.VERSION_CODES.CINNAMON_BUN || granted(Manifest.permission.ACCESS_LOCAL_NETWORK)

/**
 * Whether a machine at [address] (`host:port`) that keeps failing to connect
 * does so because the local-network permission was refused: it is [retrying],
 * the permission is not [granted], and its host may be on the local network.
 * A host given by name may be, an address only in the private, link-local or
 * unique-local ranges.
 */
fun localNetworkRefused(retrying: Boolean, granted: Boolean, address: String): Boolean =
    retrying && !granted && mayBeLocal(address)

private fun mayBeLocal(address: String): Boolean {
    val host = if (address.startsWith("[")) {
        address.substringAfter("[").substringBefore("]")
    } else {
        address.substringBeforeLast(":")
    }.lowercase()
    if (':' in host) return host.startsWith("fe80:") || host.startsWith("fc") || host.startsWith("fd")
    val octets = host.split(".").map { it.toIntOrNull() ?: return true }
    if (octets.size != 4) return true
    val (a, b) = octets
    return a == 10 || (a == 172 && b in 16..31) || (a == 192 && b == 168) || (a == 169 && b == 254)
}

/**
 * The permissions to ask for when a machine is paired, the point from which
 * they matter: reaching hubs on the local network, and notifying about
 * sessions that start waiting while the app is in the background.
 */
fun Context.permissionsToRequestOnPairing(): Array<String> =
    buildList {
        if (!hasLocalNetworkAccess()) add(Manifest.permission.ACCESS_LOCAL_NETWORK)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !granted(Manifest.permission.POST_NOTIFICATIONS)) {
            add(Manifest.permission.POST_NOTIFICATIONS)
        }
    }.toTypedArray()
