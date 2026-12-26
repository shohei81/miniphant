import Foundation
import HubSession

/// The Mac's part of every hub session: where logins are kept.
struct MacSession: HubSessionDelegate {
    func keep(_ login: String, for machine: UUID) {
        // The same device has it, only the way to the machine is another.
        let key = SecretStore.own.access(to: machine)?.key
        try? SecretStore.own.save(.init(login: login, key: key), for: machine)
    }

    var notPaired: String {
        L10n.now.t("This Mac is not connected to the machine.", "このMacはマシンに接続されていません。")
    }
    var noLogin: String {
        L10n.now.t(
            "This Mac has no login for the machine. Add it again.",
            "このマシンのログイン情報がありません。もう一度追加してください。")
    }
}
