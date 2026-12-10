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
