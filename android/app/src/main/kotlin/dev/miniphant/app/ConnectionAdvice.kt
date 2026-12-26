package dev.miniphant.app

import uniffi.mphant_ffi.CheckHint

/**
 * What a failed connection check asks the user to look at: the core's hints,
 * and before them Android's local-network permission when that may be in the
 * way. Never pairing again, never trusting another certificate.
 */
enum class CheckAdvice {
    LocalNetwork,
    Revoked,
    Outdated,
    OtherHub,
    HubAwake,
    TailscaleOn,
    SameNetwork,
}

/**
 * The advice for a check that did not reach the machine: [hints] as the check
 * gave them, after the local-network permission if it is not
 * [localNetworkGranted] and the machine is silent on whatever network it is.
 */
fun checkAdvice(hints: List<CheckHint>, localNetworkGranted: Boolean): List<CheckAdvice> = buildList {
    val silent = CheckHint.TAILSCALE_ON in hints || CheckHint.SAME_NETWORK in hints
    if (silent && !localNetworkGranted) add(CheckAdvice.LocalNetwork)
    for (hint in hints) {
        add(
            when (hint) {
                CheckHint.REVOKED -> CheckAdvice.Revoked
                CheckHint.OUTDATED -> CheckAdvice.Outdated
                CheckHint.OTHER_HUB -> CheckAdvice.OtherHub
                CheckHint.HUB_AWAKE -> CheckAdvice.HubAwake
                CheckHint.TAILSCALE_ON -> CheckAdvice.TailscaleOn
                CheckHint.SAME_NETWORK -> CheckAdvice.SameNetwork
            },
        )
    }
}
