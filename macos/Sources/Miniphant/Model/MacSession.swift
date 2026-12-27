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
        L10n.now.t(
            "Connect to the machine again: Settings › Devices.",
            "マシンにもう一度接続してください: 「設定」›「デバイス」")
    }
    var noLogin: String {
        L10n.now.t(
            "Add the machine again: its login is gone from this Mac.",
            "マシンをもう一度追加してください。このMacのログイン情報が失われています。")
    }
}
