import Foundation
import HubSession

/// The Mac's part of every hub session: logins live in the keychain.
struct MacSession: HubSessionDelegate {
    func keep(_ login: String, for machine: UUID) {
        try? SecretStore.logins.save(login, for: machine)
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
