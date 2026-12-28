package dev.miniphant.app

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import androidx.core.net.toUri
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

private const val TAILSCALE_APP = "com.tailscale.ipn"

/** Follows the networks this phone is on, among them the one Tailscale makes. */
class Networks(private val context: Context) {
    private val abilities = HashMap<Network, NetworkCapabilities>()
    private val links = HashMap<Network, LinkProperties>()
    private val state = MutableStateFlow(Place())
    val place: StateFlow<Place> = state.asStateFlow()

    init {
        val connectivity = context.getSystemService(ConnectivityManager::class.java)
        state.value = Place(online = connectivity.activeNetwork != null, allowed = context.hasLocalNetworkAccess())
        connectivity.registerNetworkCallback(
            NetworkRequest.Builder().removeCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN).build(),
            object : ConnectivityManager.NetworkCallback() {
                override fun onCapabilitiesChanged(network: Network, now: NetworkCapabilities) = change { abilities[network] = now }

                override fun onLinkPropertiesChanged(network: Network, now: LinkProperties) = change { links[network] = now }

                override fun onLost(network: Network) = change {
                    abilities -= network
                    links -= network
                }
            },
        )
    }

    /** The user may have let the app look on the local network meanwhile. */
    fun lookAgain() = change {}

    @Synchronized
    private fun change(what: () -> Unit) {
        what()
        fun on(vararg ways: Int) = links.filterKeys { network -> ways.any { abilities[network]?.hasTransport(it) == true } }
            .values.flatMap { it.linkAddresses }.map { Net(it.address.hostAddress.orEmpty().substringBefore('%'), it.prefixLength) }
        state.value = Place(
            // A VPN stays up without a network under it.
            online = abilities.values.any { !it.hasTransport(NetworkCapabilities.TRANSPORT_VPN) && it.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) },
            tailscale = on(NetworkCapabilities.TRANSPORT_VPN).any { isTailscales(it.address) },
            networks = on(NetworkCapabilities.TRANSPORT_WIFI, NetworkCapabilities.TRANSPORT_ETHERNET)
                .filterNot { isTailscales(it.address) || it.address.startsWith("fe80") }.toSet(),
            allowed = context.hasLocalNetworkAccess(),
        )
    }
}

fun Context.hasTailscale(): Boolean = packageManager.getLaunchIntentForPackage(TAILSCALE_APP) != null

fun Context.openTailscale() {
    packageManager.getLaunchIntentForPackage(TAILSCALE_APP)?.let(::startActivity) ?: getTailscale()
}

/** Opens its page in the store, or on the web for a phone without one. */
fun Context.getTailscale() {
    try {
        startActivity(Intent(Intent.ACTION_VIEW, "market://details?id=$TAILSCALE_APP".toUri()))
    } catch (_: ActivityNotFoundException) {
        startActivity(Intent(Intent.ACTION_VIEW, "https://tailscale.com/download/android".toUri()))
    }
}
