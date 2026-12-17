import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// Takes a pairing link from the camera or the keyboard, shows which hub it
/// leads to, and pairs once the user agrees. The link is a credential: it is
/// typed in a secure field, never saved with the view's state, and goes to
/// the Keychain only.
struct PairingView: View {
    let model: AppModel
    /// The machine to give a new link, e.g. after a revoke.
    let replaces: HubSession?
    @Environment(\.dismiss) private var dismiss
    @ViewState private var candidate: Candidate?
    @ViewState private var scanning = false

    /// A pairing link that parsed, and the hub address inside it.
    struct Candidate {
        let link: String
        let address: String

        init?(_ text: String) {
            let link = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard let address = try? pairingLinkAddress(link: link) else { return nil }
            self.link = link
            self.address = address
        }
    }

    var body: some View {
        NavigationStack {
            Group {
                if let candidate {
                    ConfirmStep(
                        model: model, candidate: candidate,
                        replaces: replaces ?? model.machines.first { $0.address == candidate.address },
                        done: { dismiss() })
                } else if scanning {
                    ScanStep { candidate = $0 }
                } else {
                    EnterStep(scan: { scanning = true }, found: { candidate = $0 })
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .screen()
            .navigationTitle(replaces == nil ? "Pair a machine" : "Pair \(replaces!.name) again")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(candidate != nil || scanning ? "Back" : "Cancel") {
                        if candidate != nil {
                            candidate = nil
                        } else if scanning {
                            scanning = false
                        } else {
                            dismiss()
                        }
                    }
                }
            }
        }
    }
}

private struct EnterStep: View {
    let scan: () -> Void
    let found: (PairingView.Candidate) -> Void
    @ViewState private var link = ""
    @ViewState private var rejected: String?
    @ViewState private var cameraDenied = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x16) {
                Text(
                    "In the Miniphant app on the machine, choose Pair a phone and scan the QR code it shows. Without the app, run the command below on the machine and scan the code it prints. Either way, pasting the link works too."
                )
                .font(.control)
                .foregroundStyle(Theme.secondary)
                Well(text: "mphd pair <device name>")
                if QRScanner.hasCamera {
                    Button("Scan QR code") {
                        Task {
                            if await QRScanner.cameraAllowed() { scan() } else { cameraDenied = true }
                        }
                    }
                    .buttonStyle(.pill(.primary, fullWidth: true))
                    if cameraDenied {
                        ErrorLine(
                            text:
                                "Camera access is off. Allow it in Settings › Miniphant, or paste the link instead."
                        )
                    }
                }
                VStack(alignment: .leading, spacing: Space.x6) {
                    Text("Pairing link").font(.caption13).foregroundStyle(Theme.secondary)
                    // A secure field shows dots and keeps the link out of the
                    // keyboard's suggestions.
                    SecureField("mphant://…", text: $link)
                        .font(.content)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .padding(.horizontal, Space.x12)
                        .frame(minHeight: Size.button)
                        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.control))
                        .onSubmit { submit(link) }
                    if let rejected, rejected == link || link.isEmpty {
                        ErrorLine(text: "Not a Miniphant pairing link")
                    }
                }
                HStack(spacing: Space.x8) {
                    PasteButton(payloadType: String.self) { texts in
                        guard let text = texts.first else { return }
                        Task { @MainActor in submit(text) }
                    }
                    .labelStyle(.titleOnly)
                    .buttonBorderShape(.roundedRectangle(radius: Radius.control))
                    .tint(Theme.fill)
                    .foregroundStyle(Theme.ink)
                    .frame(maxWidth: .infinity)
                    Button("Continue") { submit(link) }
                        .buttonStyle(.pill(QRScanner.hasCamera ? .standard : .primary, fullWidth: true))
                        .disabled(link.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            .padding(Space.x16)
        }
    }

    private func submit(_ text: String) {
        if let candidate = PairingView.Candidate(text) {
            found(candidate)
        } else {
            rejected = text
        }
    }
}

private struct ScanStep: View {
    let found: (PairingView.Candidate) -> Void
    @ViewState private var foreign = false

    var body: some View {
        ZStack(alignment: .bottom) {
            QRScanner { text in
                if let candidate = PairingView.Candidate(text) {
                    found(candidate)
                } else {
                    foreign = true
                }
            }
            .ignoresSafeArea(edges: .bottom)
            Text(foreign ? "That is not a Miniphant pairing code." : "Point the camera at the QR code.")
                .font(.control)
                .foregroundStyle(Theme.ink)
                .padding(.horizontal, Space.x16)
                .padding(.vertical, Space.x10)
                .background(Theme.background, in: RoundedRectangle(cornerRadius: Radius.control))
                .padding(Space.x24)
        }
    }
}

private struct ConfirmStep: View {
    let model: AppModel
    let candidate: PairingView.Candidate
    let replaces: HubSession?
    let done: () -> Void
    @ViewState private var name = ""
    @ViewState private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x16) {
            Text(
                replaces.map { "This link is for \($0.name). Pairing again gives it the new link." }
                    ?? "This link leads to the hub below. Pair only with a machine you trust: it gets to run what this phone sends."
            )
            .font(.control)
            .foregroundStyle(Theme.secondary)
            Well(text: candidate.address.isEmpty ? "Through its relay" : candidate.address)
            if replaces == nil {
                VStack(alignment: .leading, spacing: Space.x6) {
                    Text("Name, optional").font(.caption13).foregroundStyle(Theme.secondary)
                    TextField("The hub's own name", text: $name)
                        .font(.content)
                        .padding(.horizontal, Space.x12)
                        .frame(minHeight: Size.button)
                        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.control))
                }
            }
            if let failure { ErrorLine(text: failure) }
            Button(replaces == nil ? "Pair" : "Pair again", action: pair)
                .buttonStyle(.pill(.primary, fullWidth: true))
        }
        .padding(Space.x16)
    }

    private func pair() {
        do {
            if let replaces {
                try model.repair(replaces, link: candidate.link)
            } else {
                let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
                try model.addMachine(link: candidate.link, name: name.isEmpty ? nil : name)
            }
            done()
        } catch {
            failure = error.userMessage
        }
    }
}
