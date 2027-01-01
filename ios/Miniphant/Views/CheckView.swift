import ConnectionRules
import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// Connects to the machine once from the network the phone is on now and
/// says whether that reached the paired hub, by which route and with what
/// access, or what to check.
struct CheckView: View {
    let model: AppModel
    let machine: HubSession
    @ViewState private var round = 0
    @ViewState private var found: ConnectionCheck?
    /// Whether iOS lets the app through to the machine.
    @ViewState private var access = LocalNetworkAccess.free
    @ViewState private var failure: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x16) {
                if let failure {
                    ErrorLine(text: failure)
                    if model.ssh(of: machine) != nil { connectAgain }
                } else if let found {
                    switch found {
                    case .reached(let route, let control):
                        reached(route: route, control: control)
                    case .unreached(let hints, let detail):
                        unreached(
                            CheckAdvice.advice(
                                hints: hints.map(Self.advice), localNetworkAllowed: access == .free),
                            detail: detail)
                    }
                } else {
                    HStack(spacing: Space.x12) {
                        Spinner()
                        Text("Connecting to \(name) from the network this phone is on now…")
                            .type(.control).foregroundStyle(Theme.secondary)
                    }
                }
                Button("Check again") { round += 1 }
                    .buttonStyle(.pill)
                    .disabled(found == nil && failure == nil)
            }
            .padding(Space.x16)
            .measured(Size.form + 2 * Space.x16)
        }
        .page(String(localized: "Connection"), detail: name)
        .task(id: round) {
            found = nil
            failure = nil
            do {
                let began = ContinuousClock.now
                let check = try await machine.check()
                if case .reached = check {
                    let took = ContinuousClock.now - began
                    model.answeredIn[machine.id] = Int(took / .milliseconds(1))
                }
                if case .unreached = check { access = await model.access(to: machine) }
                found = check
            } catch let error as SshError {
                let ssh = model.ssh(of: machine)
                let kept = isUnreached(error) ? await model.access(to: machine) : .free
                failure =
                    kept.sentence(japanese: speaksJapanese)
                    ?? error.sentence(host: ssh?.host ?? name, withPassword: ssh?.key == nil)
            } catch {
                failure = error.userMessage
            }
        }
    }

    private var name: String { model.name(of: machine) }

    private var connectAgain: some View {
        Button("Connect again") { model.connectAgain(machine, from: .check(machine.id)) }.buttonStyle(.pill(.primary))
    }

    @ViewBuilder
    private func reached(route: MphantFFI.Route, control: Bool) -> some View {
        Text(
            "Reached \(name): the same machine this phone was connected to, by the certificate it showed."
        )
        .type(.content).foregroundStyle(Theme.ink)
        labelled("How it is reached") {
            Well(text: way(route), wraps: true)
        }
        labelled("Access") {
            Well(
                text: control
                    ? String(
                        localized:
                            "Control: this phone can type into sessions, start and close them.")
                    : String(
                        localized:
                            "Read-only: this phone can watch and read. To type, connect again with a code for May type."
                    ),
                wraps: true)
        }
        Text("To end this phone's access, remove it on \(name) in Settings › Devices.")
            .type(.control).foregroundStyle(Theme.secondary)
    }

    private func way(_ route: MphantFFI.Route) -> String {
        switch route {
        case .ssh:
            [route.name, model.ssh(of: machine)?.host].compactMap { $0 }.joined(separator: " · ")
        case .local, .peer: route.name
        }
    }

    @ViewBuilder
    private func unreached(_ advice: [CheckAdvice], detail: String) -> some View {
        if let said = advice.first, said.isFinal {
            // The hub itself said why; there is nothing to look for.
            ErrorLine(text: text(for: said))
            if said == .outdated { InstallLine() } else { connectAgain }
        } else {
            ErrorLine(text: String(localized: "To reach \(name), check:"))
            ForEach(Array(advice.enumerated()), id: \.offset) { _, item in
                Text(verbatim: "• " + text(for: item)).type(.control).foregroundStyle(Theme.ink)
            }
            if advice.contains(.tailscaleOn) || advice.contains(.sameNetwork) {
                Button("Set it up") { model.path.append(.anywhere(machine.id)) }
                    .buttonStyle(.pill)
            }
            if advice.contains(.localNetwork) {
                Button("Open settings", action: openSystemSettings)
                    .buttonStyle(.pill)
            }
        }
        if !detail.isEmpty {
            DisclosureGroup("Details") { Well(text: detail, wraps: true) }
                .type(.control).foregroundStyle(Theme.secondary)
        }
    }

    private func text(for advice: CheckAdvice) -> String {
        switch advice {
        case .localNetwork:
            String(
                localized:
                    "That Miniphant may reach the local network: Settings › Privacy & Security › Local Network."
            )
        case .revoked:
            String(
                localized:
                    "Connect it again: this phone was removed on \(name), in Settings › Devices.")
        case .outdated:
            String(localized: "Update Miniphant on the machine. Its sessions go on.")
        case .otherHub:
            String(
                localized:
                    "What answers there. It is not the machine this phone was connected to, and nothing was sent to it."
            )
        case .hubAwake: String(localized: "That \(name) is awake and its hub is running.")
        case .tailscaleOn:
            String(localized: "Away from its network, turn on Tailscale here.")
        case .sameNetwork:
            String(
                localized:
                    "That this phone is on its network. To reach it from anywhere, set that up."
            )
        }
    }

    private func labelled<Content: View>(
        _ label: LocalizedStringKey, @ViewBuilder content: () -> Content
    )
        -> some View
    {
        VStack(alignment: .leading, spacing: Space.x6) {
            Text(label).type(.caption).foregroundStyle(Theme.secondary)
            content()
        }
    }

    private static func advice(_ hint: CheckHint) -> CheckAdvice {
        switch hint {
        case .revoked: .revoked
        case .outdated: .outdated
        case .otherHub: .otherHub
        case .hubAwake: .hubAwake
        case .tailscaleOn: .tailscaleOn
        case .sameNetwork: .sameNetwork
        }
    }
}
