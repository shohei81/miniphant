package dev.miniphant.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.ContextCompat

/** Android's page of what this app may do. */
fun Context.openAppSettings() =
    startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))

private fun Context.granted(permission: String): Boolean =
    ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED

/**
 * False when Android keeps the app from connecting to addresses on the local
 * network, where a machine at home is. Connections there then time out without
 * any other sign of the cause; those over Tailscale do not need it.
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
