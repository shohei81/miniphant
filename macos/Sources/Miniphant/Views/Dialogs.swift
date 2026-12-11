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
