import AppKit
import HubSession
import MphantFFI
import SwiftUI

/// Pairs a machine by its pasted pairing link. The link is a credential: it
/// is typed into a secure field and goes straight to the keychain.
struct PairingSheet: View {
    let model: AppModel
    let request: AppModel.PairingRequest

    @Environment(\.dismiss) private var dismiss
    @ViewState private var link = ""
    @ViewState private var name = ""
    @ViewState private var failure: String?

    var body: some View {
        SheetFrame(
            title: title,
            message:
                "On the machine, run “mphd pair <device name>” (with --read-only for a Mac that only watches) and paste the pairing link it prints. The machine knows this Mac by that name, with that access, and revokes it in its Settings › Devices."
        ) {
            VStack(alignment: .leading, spacing: Space.x12) {
                Field(label: "Pairing link") {
                    HStack(spacing: Space.x8) {
                        TextBox(
                            label: "Pairing link", prompt: "mphant://…", text: $link, secure: true)
                        Button("Paste") {
                            link = NSPasteboard.general.string(forType: .string) ?? ""
                        }
                        .buttonStyle(.pill)
                    }
                }
                Field(label: "Hub address") {
                    // The same height whatever it says, so pasting a link
                    // moves nothing below it.
                    addressLine
                        .frame(minHeight: TextStyle.body.lineHeight)
                }
                if case .add = request {
                    Field(label: "Name", note: "Optional; the hub's name otherwise") {
                        TextBox(label: "Name", text: $name)
                    }
                }
            }
            if let failure {
                ErrorLine(message: failure)
            }
        } actions: {
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button(confirmTitle, action: save)
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(address == nil)
        }
    }

    private var title: String {
        switch request {
        case .add: "Add machine"
        case .repair(let machine): "Pair “\(machine.name)” again"
        }
    }

    private var confirmTitle: String {
        if case .add = request { "Add" } else { "Pair" }
    }

    private var trimmedLink: String {
        link.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The hub address inside the link, shown so the user can check which
    /// machine the link belongs to before it is saved.
    private var address: String? {
        try? pairingLinkAddress(link: trimmedLink)
    }

    @ViewBuilder
    private var addressLine: some View {
        if let address {
            Text(address)
                .text(.body)
                .textSelection(.enabled)
        } else if trimmedLink.isEmpty {
            DetailText("Shown once a link is pasted")
        } else {
            ErrorLine(message: "Not a Miniphant pairing link", style: .detail)
        }
    }

    private func save() {
        do {
            switch request {
            case .add:
                let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
                try model.addMachine(link: trimmedLink, name: name.isEmpty ? nil : name)
            case .repair(let machine):
                try model.repair(machine, link: trimmedLink)
            }
            dismiss()
        } catch {
            failure = error.userMessage
        }
    }
}
