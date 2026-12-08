import AppKit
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
        VStack(alignment: .leading, spacing: 14) {
            Text(title)
                .font(.headline)
            Text(
                "On the machine, run “mphantd pair <device name>” and paste the pairing link it prints."
            )
            .font(.callout)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)

            Form {
                HStack {
                    SecureField("Pairing link", text: $link, prompt: Text("mphant://…"))
                    Button("Paste") {
                        link = NSPasteboard.general.string(forType: .string) ?? ""
                    }
                }
                LabeledContent("Hub address") {
                    addressLine
                }
                if case .add = request {
                    TextField(
                        "Name", text: $name, prompt: Text("Optional; the hub's name otherwise"))
                }
            }

            if let failure {
                Label(failure, systemImage: "exclamationmark.octagon.fill")
                    .font(.callout)
                    .foregroundStyle(.red)
            }

            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button(confirmTitle, action: save)
                    .keyboardShortcut(.defaultAction)
                    .disabled(address == nil)
            }
        }
        .padding(20)
        .frame(width: 460)
    }

    private var title: String {
        switch request {
        case .add: "New Machine"
        case .repair(let machine): "Pair “\(machine.name)” Again"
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
                .textSelection(.enabled)
        } else if trimmedLink.isEmpty {
            Text("Shown once a link is pasted")
                .foregroundStyle(.secondary)
        } else {
            Text("Not a Miniphant pairing link")
                .foregroundStyle(.red)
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
