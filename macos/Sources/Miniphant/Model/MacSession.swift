import Foundation
import HubSession
import MphantFFI

/// The Mac's part of every hub session: where logins are kept, and that the
/// user's devices keep in step over it.
struct MacSession: HubSessionDelegate {
    var secrets = SecretStore.own
    var circle: Circle?

    func keep(_ login: String, for machine: UUID) {
        // The same device has it, only the way to the machine is another.
        let key = secrets.access(to: machine)?.key
        try? secrets.save(.init(login: login, key: key), for: machine)
    }

    func dialled(_ hub: Hub) { circle?.attach(hub: hub) }

    var notPaired: String {
        L10n.now.t("This Mac is not connected to the machine.", "このMacはマシンに接続されていません。")
    }
    var noLogin: String {
        L10n.now.t(
            "This Mac has no login for the machine. Add it again.",
            "このマシンのログイン情報がありません。もう一度追加してください。")
    }
}
