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
    NoRelay,
    Offline,
    RelayReachable,
    NotAdmitted,
}

/**
 * The advice for a check that did not reach the machine: [hints] as the check
 * gave them, after the local-network permission if it is not
 * [localNetworkGranted] and [onlyDirect]ly, over the common network, is the
 * one way there now. A revoked phone is told only that.
 */
fun checkAdvice(hints: List<CheckHint>, onlyDirect: Boolean, localNetworkGranted: Boolean): List<CheckAdvice> = buildList {
    if (CheckHint.REVOKED !in hints && onlyDirect && !localNetworkGranted) add(CheckAdvice.LocalNetwork)
    for (hint in hints) {
        add(
            when (hint) {
                CheckHint.REVOKED -> CheckAdvice.Revoked
                CheckHint.OUTDATED -> CheckAdvice.Outdated
                CheckHint.OTHER_HUB -> CheckAdvice.OtherHub
                CheckHint.HUB_AWAKE -> CheckAdvice.HubAwake
                CheckHint.NO_RELAY -> CheckAdvice.NoRelay
                CheckHint.OFFLINE -> CheckAdvice.Offline
                CheckHint.RELAY_REACHABLE -> CheckAdvice.RelayReachable
                CheckHint.NOT_ADMITTED -> CheckAdvice.NotAdmitted
            },
        )
    }
}
