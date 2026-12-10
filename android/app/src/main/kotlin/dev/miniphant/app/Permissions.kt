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
