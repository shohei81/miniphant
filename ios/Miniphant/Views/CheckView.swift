import ConnectionRules
import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// Connects to the machine once from the network the phone is on now and
/// says whether that reached the paired hub, by which route and with what
/// access, or what to check.
struct CheckView: View {
    let machine: HubSession
    @ViewState private var round = 0
    @ViewState private var found: ConnectionCheck?
    @ViewState private var failure: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x12) {
                if let failure {
                    ErrorLine(text: failure)
                } else if let found {
                    switch found {
                    case .reached(let route, let control):
                        reached(route: route, control: control)
                    case .unreached(let hints, let directUnanswered, let detail):
                        unreached(
                            CheckAdvice.advice(
                                hints: hints.map(Self.advice), directUnanswered: directUnanswered,
                                localNetworkAllowed: nil, address: machine.address ?? ""),
                            detail: detail)
                    }
                } else {
                    HStack(spacing: Space.x12) {
                        Spinner()
                        Text("Connecting to \(machine.name) from the network this phone is on now…")
                            .font(.control).foregroundStyle(Theme.secondary)
                    }
                }
                Button("Check again") { round += 1 }
                    .buttonStyle(.pill(.standard, fullWidth: true))
                    .disabled(found == nil && failure == nil)
            }
            .padding(Space.x16)
        }
        .navigationTitle("Connection to \(machine.name)")
        .screen()
        .task(id: round) {
            found = nil
            failure = nil
            do {
                found = try await machine.check()
            } catch {
                failure = error.userMessage
            }
        }
    }

    private var relay: String { machine.relay ?? machine.hubRelay ?? "" }

    @ViewBuilder
    private func reached(route: MphantFFI.Route, control: Bool) -> some View {
        Text("Reached \(machine.name): the same hub this phone was paired with, by the certificate it showed.")
            .font(.content).foregroundStyle(Theme.ink)
        labelled("Route") {
            Well(
                text: route == .relay
                    ? "Through the relay \(relay)" : "Direct, at \(machine.address ?? "")")
        }
        labelled("Access") {
            Well(
                text: control
                    ? "Control: this phone can type into sessions and manage bots."
                    : "Read-only: this phone can watch and read, not type.")
        }
        Text("To end this phone's access, revoke it on \(machine.name) in Settings › Devices.")
            .font(.control).foregroundStyle(Theme.secondary)
    }

    @ViewBuilder
    private func unreached(_ advice: [CheckAdvice], detail: String) -> some View {
        if advice == [.revoked] {
            ErrorLine(text: text(for: .revoked))
        } else {
            ErrorLine(text: "Could not reach \(machine.name). Check:")
            ForEach(Array(advice.enumerated()), id: \.offset) { _, item in
                Text("• " + text(for: item)).font(.control).foregroundStyle(Theme.ink)
            }
            if advice.contains(.localNetwork) {
                Button("Open Settings") {
                    if let url = URL(string: UIApplication.openSettingsURLString) {
                        UIApplication.shared.open(url)
                    }
                }
                .buttonStyle(.pill)
            }
        }
        if !detail.isEmpty {
            DisclosureGroup("Details") { Well(text: detail) }
                .font(.control).foregroundStyle(Theme.secondary)
        }
    }

    private func text(for advice: CheckAdvice) -> String {
        switch advice {
        case .localNetwork:
            "That Miniphant may reach the local network: Settings › Privacy & Security › Local Network. Without it the machine's address cannot answer."
        case .revoked:
            "\(machine.name) no longer admits this phone: it was revoked there in Settings › Devices."
        case .otherHub:
            "Who answers at \(machine.address ?? ""). It is not the paired hub, and nothing was sent to it."
        case .hubAwake: "That \(machine.name) is awake and its hub is running."
        case .noRelay:
            "That a relay is set. Away from the machine's network nothing else leads to it: set one on the machine, or here under Relay."
        case .relayReachable: "That the relay \(relay) is right and reachable from this network."
        case .hubOnRelay:
            "That the hub on \(machine.name) uses this relay. The relay is up but has not heard from it."
        case .notAdmitted:
            "That this phone is still listed in Settings › Devices on \(machine.name). The relay does not let it through."
        case .relayBusy: "That the relay is within its limits. It is busy now; try again later."
        }
    }

    private func labelled<Content: View>(_ label: String, @ViewBuilder content: () -> Content)
        -> some View
    {
        VStack(alignment: .leading, spacing: Space.x6) {
            Text(label).font(.caption13).foregroundStyle(Theme.secondary)
            content()
        }
    }

    private static func advice(_ hint: CheckHint) -> CheckAdvice {
        switch hint {
        case .revoked: .revoked
        case .otherHub: .otherHub
        case .hubAwake: .hubAwake
        case .noRelay: .noRelay
        case .relayReachable: .relayReachable
        case .hubOnRelay: .hubOnRelay
        case .notAdmitted: .notAdmitted
        case .relayBusy: .relayBusy
        }
    }
}
