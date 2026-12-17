package dev.miniphant.app

import uniffi.mphant_ffi.CheckHint

/**
 * What a failed connection check asks the user to look at: the hub's hints,
 * and before them Android's local-network permission when that is what
 * kept the machine's address from answering. Never pairing again, never
 * trusting another certificate.
 */
enum class CheckAdvice {
    LocalNetwork,
    Revoked,
    OtherHub,
    HubAwake,
    NoRelay,
    RelayReachable,
    HubOnRelay,
    NotAdmitted,
    RelayBusy,
}

/**
 * The advice for a check that did not reach the machine at [address]:
 * [hints] as the check gave them, after the local-network permission if it
 * is not [localNetworkGranted], the address [directUnanswered] and may be on
 * the local network. A revoked phone is told only that.
 */
fun checkAdvice(
    hints: List<CheckHint>,
    directUnanswered: Boolean,
    localNetworkGranted: Boolean,
    address: String,
): List<CheckAdvice> = buildList {
    if (CheckHint.REVOKED !in hints && localNetworkRefused(directUnanswered, localNetworkGranted, address)) {
        add(CheckAdvice.LocalNetwork)
    }
    for (hint in hints) {
        add(
            when (hint) {
                CheckHint.REVOKED -> CheckAdvice.Revoked
                CheckHint.OTHER_HUB -> CheckAdvice.OtherHub
                CheckHint.HUB_AWAKE -> CheckAdvice.HubAwake
                CheckHint.NO_RELAY -> CheckAdvice.NoRelay
                CheckHint.RELAY_REACHABLE -> CheckAdvice.RelayReachable
                CheckHint.HUB_ON_RELAY -> CheckAdvice.HubOnRelay
                CheckHint.NOT_ADMITTED -> CheckAdvice.NotAdmitted
                CheckHint.RELAY_BUSY -> CheckAdvice.RelayBusy
            },
        )
    }
}
