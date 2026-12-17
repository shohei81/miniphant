import MphantFFI
import SwiftUI

/// Gives a machine a name of the user's own.
struct RenameSheet: View {
    let model: AppModel
    let machine: MachineConnection

    @Environment(\.dismiss) private var dismiss
    @ViewState private var name = ""
    @FocusState private var focused: Bool

    var body: some View {
        SheetFrame(
            title: "Rename machine",
            message: "The name is only used in this app. Leave it empty to use the hub's name.",
            width: Size.dialog
        ) {
            Field(label: "Name") {
                TextBox(label: "Name", text: $name)
                    .focused($focused)
            }
        } actions: {
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button("Rename") {
                model.rename(machine, to: name)
                dismiss()
            }
            .buttonStyle(.pill(.primary))
            .keyboardShortcut(.defaultAction)
        }
        .onAppear {
            name = machine.customName ?? ""
            focused = true
        }
    }
}

/// The relay this Mac reaches a machine through when its address does not
/// answer: the one its hub names, or one chosen here for a hub that moved
/// while this Mac could not hear it.
struct RelaySheet: View {
    let model: AppModel
    let machine: MachineConnection

    @Environment(\.dismiss) private var dismiss
    @ViewState private var host = ""
    @ViewState private var failure: String?
    @FocusState private var focused: Bool

    var body: some View {
        SheetFrame(
            title: "Relay for “\(machine.name)”",
            message:
                "Its hub tells this Mac which relay it uses. If it moved to another one while this Mac could not reach it, give that one here. Leave it empty to follow the hub again.",
            width: Size.dialog
        ) {
            Field(
                label: "Relay host",
                note: machine.hubRelay.map { "The hub's: \($0)" } ?? "The hub names no relay."
            ) {
                TextBox(label: "Relay host", prompt: machine.hubRelay ?? "", text: $host)
                    .focused($focused)
            }
            if let failure { ErrorLine(message: failure) }
        } actions: {
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button("Save") {
                do {
                    try model.setRelay(machine, to: host)
                    dismiss()
                } catch {
                    failure = error.userMessage
                }
            }
            .buttonStyle(.pill(.primary))
            .keyboardShortcut(.defaultAction)
        }
        .onAppear {
            host = machine.relay ?? ""
            focused = true
        }
    }
}

/// Connects to a machine once from the network this Mac is on now and says
/// whether that reached the paired hub, by which route and with what
/// access, or what to check.
struct CheckSheet: View {
    let machine: MachineConnection

    @Environment(\.dismiss) private var dismiss
    @ViewState private var round = 0
    @ViewState private var found: ConnectionCheck?
    @ViewState private var failure: String?

    var body: some View {
        SheetFrame(title: "Connection to “\(machine.name)”", width: Size.dialog) {
            VStack(alignment: .leading, spacing: Space.x12) {
                if let failure {
                    ErrorLine(message: failure)
                } else if let found {
                    result(found)
                } else {
                    HStack(spacing: Space.x8) {
                        Spinner()
                        DetailText("Connecting from the network this Mac is on now…")
                    }
                }
            }
        } actions: {
            Button("Check again") { round += 1 }
                .buttonStyle(.pill)
                .disabled(found == nil && failure == nil)
            Button("Done") { dismiss() }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
        }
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

    @ViewBuilder
    private func result(_ check: ConnectionCheck) -> some View {
        switch check {
        case .reached(let route, let control):
            Text(
                "Reached “\(machine.name)”: the same hub this Mac was paired with, by the certificate it showed."
            )
            .text(.body)
            .fixedSize(horizontal: false, vertical: true)
            Field(label: "Route") {
                Text(
                    route == .relay
                        ? "Through the relay \(relay)" : "Direct, at \(machine.address ?? "")"
                )
                .text(.body)
                .textSelection(.enabled)
            }
            Field(label: "Access") {
                Text(
                    control
                        ? "Control: this Mac can type into sessions and manage bots."
                        : "Read-only: this Mac can watch and read, not type."
                )
                .text(.body)
            }
            DetailText(
                "To end this Mac's access, revoke it on “\(machine.name)” in Settings › Devices."
            )
            .fixedSize(horizontal: false, vertical: true)
        case .unreached(let hints, _, let detail):
            if hints == [.revoked] {
                ErrorLine(message: text(of: .revoked))
            } else {
                ErrorLine(message: "Could not reach “\(machine.name)”. Check:")
                ForEach(hints, id: \.self) { hint in
                    Text("• \(text(of: hint))")
                        .text(.body)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            DetailText(detail)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var relay: String { machine.relay ?? machine.hubRelay ?? "" }

    private func text(of hint: CheckHint) -> String {
        switch hint {
        case .revoked:
            "“\(machine.name)” no longer admits this Mac: it was revoked there in Settings › Devices."
        case .otherHub:
            "Who answers at \(machine.address ?? "its address"). It is not the paired hub, and nothing was sent to it."
        case .hubAwake: "That “\(machine.name)” is awake and its hub is running."
        case .noRelay:
            "That a relay is set. Away from the machine's network nothing else leads to it: set one on the machine, or here with Relay…"
        case .relayReachable: "That the relay \(relay) is right and reachable from this network."
        case .hubOnRelay:
            "That the hub on “\(machine.name)” uses this relay. The relay is up but has not heard from it."
        case .notAdmitted:
            "That this Mac is still listed in Settings › Devices on “\(machine.name)”. The relay does not let it through."
        case .relayBusy: "That the relay is within its limits. It is busy now; try again later."
        }
    }
}

/// What a hub answered to an action that has no form to show it in: the
/// hub's own words, which say what to change.
struct FailureSheet: View {
    let failure: AppModel.Failure
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SheetFrame(title: "The hub did not do that", width: Size.dialog) {
            ErrorLine(message: failure.message)
        } actions: {
            Button("OK") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.defaultAction)
        }
        .onExitCommand { dismiss() }
    }
}
