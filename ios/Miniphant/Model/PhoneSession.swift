import Foundation
import HubSession
import MphantFFI
import UsageRules

/// The phone's part of every hub session: logins live in the
/// Keychain, and refusals speak of this phone.
struct PhoneSession: HubSessionDelegate {
    let devices: UserDevices

    func keep(_ login: String, for machine: UUID) {
        try? SecretStore.logins.save(login, for: machine)
    }

    func dialled(_ hub: Hub) { devices.attach(hub) }

    var notPaired: String { String(localized: "This phone is not connected to the machine.") }
    var noLogin: String { String(localized: "This phone has no login for the machine.") }
}

/// Whether a machine did not answer at all, for which iOS may be the reason.
func isUnreached(_ error: any Error) -> Bool {
    switch error {
    case EnrollError.Unreachable, SshError.Unreachable: true
    default: false
    }
}

extension HubSession {
    /// What the connection is, in a word or two.
    var stateText: String {
        switch state {
        case .connected: String(localized: "Connected")
        case .connecting: String(localized: "Connecting…")
        case .retrying: String(localized: "Not reachable")
        case .outdated: String(localized: "Too old")
        case .rejected: String(localized: "No longer connected")
        case .untrusted: String(localized: "Certificate changed")
        case .loginOutdated, .loginMissing: String(localized: "Connect it again")
        case .hubStopped: String(localized: "Miniphant is not running there")
        case .hostKeyChanged: String(localized: "Its SSH key changed")
        // The last two are of computers, which use the system's ssh.
        case .signInRefused, .needsPerson, .hostRefused: String(localized: "Sign-in refused")
        }
    }

    /// How it is reached now, in a word or two; `nil` while it is not.
    var routeText: String? { route.map(\.name) }

    /// The same for the connection log, with the reason where there is one.
    var logText: String {
        switch state {
        case .retrying(let reason), .untrusted(let reason): "\(stateText): \(reason)"
        case .connected: [stateText, routeText].compactMap { $0 }.joined(separator: " · ")
        default: stateText
        }
    }

    /// What the user has to do something about, in a sentence.
    var trouble: String? {
        switch state {
        case .connected, .connecting, .retrying: nil
        case .hubStopped:
            String(localized: "The machine answers, but Miniphant is not running there.")
        case .outdated:
            String(
                localized: "Miniphant on this machine is too old for this app. Update it there.")
        case .rejected:
            String(localized: "The machine no longer knows this phone. Connect it again.")
        case .untrusted: OtherMachine().errorDescription
        case .loginOutdated:
            String(
                localized:
                    "Machines are found in a new way now. Update Miniphant there, then connect it again with a new code."
            )
        case .loginMissing: String(localized: "This phone has no login for the machine.")
        case .hostKeyChanged:
            String(
                localized:
                    "It shows another key than before. It was set up anew, or something else answers in its place. Nothing was sent to it."
            )
        case .signInRefused, .needsPerson, .hostRefused:
            String(localized: "The machine did not take the key or the password.")
        }
    }

    /// Whether it has to be connected again by hand: nothing more is tried.
    var needsConnecting: Bool { isStopped }
}

extension MphantFFI.Route {
    var name: String {
        switch self {
        case .local, .peer(tailscale: false): String(localized: "On the same network")
        case .peer(tailscale: true): String(localized: "Over Tailscale")
        case .ssh: "SSH"
        }
    }
}

/// Whether the app shows its Japanese strings: the shared rules bring their
/// own words in both languages.
let speaksJapanese = Bundle.main.preferredLocalizations.first?.hasPrefix("ja") == true

/// One of an agent's usage windows, as a bar shows it.
struct UsageBar: Identifiable {
    let engine: String
    /// `5 h`, `Week`, or the models it alone counts with its length.
    let window: String
    let used: Int
    /// When it starts over, for one nearly used up.
    let until: String?

    var id: String { "\(engine) \(window)" }

    static func of(_ usage: [EngineUsage]) -> [UsageBar] {
        usage.flatMap { engine in
            engine.windows.map { window in
                let meter = UsageMeter(
                    minutes: window.minutes, models: window.models,
                    usedPercent: window.usedPercent, resetsAt: window.resetsAt)
                let used = min(Int(window.usedPercent), 100)
                return UsageBar(
                    engine: engine.engine,
                    // `5 h`, as the app writes its other times.
                    window: usageWindowName(meter, words: speaksJapanese ? .japanese : .english)
                        .replacing(/^(\d+)([hm])$/) { "\($0.1) \($0.2)" },
                    used: used, until: used < 80 ? nil : window.resetsAt.map(clock))
            }
        }
    }

    private static func clock(_ at: UInt64) -> String {
        let time = Date(timeIntervalSince1970: TimeInterval(at))
        let today = Calendar.current.isDateInToday(time)
        return time.formatted(date: today ? .omitted : .abbreviated, time: .shortened)
    }
}
