import ConnectionRules
import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// A machine that lets the phone in, but has no hub it can talk to: none at
/// all, or one that is too old.
private struct Hubless: Hashable {
    let shell: SshShell
    let isOld: Bool
}

/// Signs in to a machine over SSH and gets this phone a login on its hub; or
/// signs in to one again.
struct SshPage: View {
    let model: AppModel
    let replaces: HubSession?
    /// The machine lets the phone in, but has no hub it can talk to.
    @ViewState private var hubless: Hubless?

    private enum SignIn { case key, password }

    @ViewState private var host = ""
    @ViewState private var port = "22"
    @ViewState private var user = ""
    @ViewState private var name = ""
    @ViewState private var signIn = SignIn.key
    @ViewState private var key: UUID?
    @ViewState private var password = ""
    @ViewState private var installsKey = true
    /// The host key the user said yes to, with the host it is of.
    @ViewState private var trusted: (place: String, key: String)?
    @ViewState private var asks: Asked?
    @ViewState private var step: SshStep?
    @ViewState private var work: Task<Void, Never>?
    @ViewState private var failure: String?
    /// Whether iOS lets the app through to the machine.
    @ViewState private var access = LocalNetworkAccess.free
    @ViewState private var imports = false

    private struct Asked: Identifiable {
        let hostKey: String
        let fingerprint: String
        let changed: Bool
        var id: String { hostKey }
    }

    private var place: String { "\(host.trimmed):\(port)" }
    private var chosenKey: SshKey? { model.keys.key(key) ?? model.keys.keys.first }

    private var isComplete: Bool {
        !host.trimmed.isEmpty && !user.trimmed.isEmpty && UInt16(port) != nil
            && (signIn == .key ? chosenKey != nil : !password.isEmpty)
    }

    var body: some View {
        Group {
            if let hubless {
                NoHubPage(
                    isOld: hubless.isOld, busy: work != nil, failure: failure, tryAgain: connect,
                    openTerminal: { model.path.append(.sshTerminal(hubless.shell)) })
            } else {
                form
            }
        }
        .page(back: .chevronLeft, goBack: hubless == nil ? nil : { hubless = nil }) {
            if let access = hubless?.shell.access {
                PageTitle(name: access.host, detail: String(localized: "Signed in as \(access.user)"))
            } else {
                PageTitle(
                    name: String(localized: "Connect over SSH"), detail: replaces.map(model.name(of:)))
            }
        }
    }

    private var form: some View {
        CardPage {
            CardSection(title: String(localized: "Server")) {
                VStack(spacing: Space.x14) {
                    HStack(alignment: .bottom, spacing: Space.x10) {
                        LabelledField(label: "Host") {
                            TextField(text: $host) { hint("studio.example.net") }
                                .keyboardType(.URL)
                                .textContentType(.URL)
                        }
                        LabelledField(label: "Port") {
                            TextField(text: $port) { Text(verbatim: "22") }.keyboardType(.numberPad)
                        }
                        .frame(width: 84)
                    }
                    LabelledField(label: "User") {
                        TextField(text: $user) { Text(verbatim: "") }.textContentType(.username)
                    }
                    if replaces == nil {
                        LabelledField(label: "Name · optional") { TextField(text: $name) { Text(verbatim: "") } }
                    }
                }
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .padding(.horizontal, Space.x16)
                .padding(.vertical, Space.x14)
                .panel(Theme.card)
            }
            CardSection(
                title: String(localized: "Sign in"),
                footer: signIn == .key
                    ? String(
                        localized:
                            "Add this line to ~/.ssh/authorized_keys there. With the password, Miniphant can do it once for you."
                    ) : nil
            ) {
                VStack(alignment: .leading, spacing: Space.x12) {
                    Segments(
                        options: [
                            (SignIn.key, String(localized: "Key")),
                            (SignIn.password, String(localized: "Password")),
                        ], selection: $signIn)
                    switch signIn {
                    case .key: keyChoice
                    case .password: passwordField
                    }
                }
                .padding(Space.x16)
                .panel(Theme.card)
            }
            if let failure { ErrorLine(text: failure) }
        }
        .disabled(work != nil)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                if let said = access.sentence(japanese: speaksJapanese) { keptBack(said) }
                BottomButton(kind: work == nil ? .primary : .standard) {
                    if let work { work.cancel() } else { connect() }
                } label: {
                    if work != nil {
                        Spinner()
                        Text(verbatim: stepText)
                    } else {
                        Text("Connect")
                    }
                }
                .disabled(work == nil && !isComplete)
                .accessibilityHint(work == nil ? "" : "Tap to cancel")
            }
        }
        .onAppear(perform: fill)
        .onDisappear { if asks == nil { work?.cancel() } }
        .sheet(item: $asks) { asked in
            HostKeySheet(
                host: host.trimmed, hostKey: asked.hostKey, fingerprint: asked.fingerprint,
                changed: asked.changed
            ) {
                trusted = (place, asked.hostKey)
                connect()
            }
        }
        .sheet(isPresented: $imports) {
            ImportKeySheet(keys: model.keys) { key = $0.id }
        }
    }

    private func hint(_ text: String) -> Text { Text(verbatim: text).foregroundStyle(Theme.tertiary) }

    /// That iOS is in the way. It goes on by itself once it no longer is.
    private func keptBack(_ said: String) -> some View {
        VStack(alignment: .leading, spacing: Space.x12) {
            ErrorLine(text: said)
            if access == .denied {
                Button("Open settings", action: openSystemSettings).buttonStyle(.pill)
            }
        }
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x12)
        .background(Theme.background)
    }

    // MARK: - Signing in

    @ViewBuilder
    private var keyChoice: some View {
        if let chosen = chosenKey {
            HStack(spacing: Space.x12) {
                Icon(.keyRound).foregroundStyle(Theme.secondary)
                VStack(alignment: .leading, spacing: 0) {
                    Text(verbatim: chosen.name).type(.content).foregroundStyle(Theme.ink)
                    Text(verbatim: chosen.shortFingerprint).type(.code)
                        .foregroundStyle(Theme.secondary)
                }
                .lineLimit(1)
                Spacer(minLength: 0)
                Menu {
                    Picker("Key", selection: Binding(get: { chosen.id }, set: { key = $0 })) {
                        ForEach(model.keys.keys) { Text(verbatim: $0.name).tag($0.id) }
                    }
                    Button("Make a new key", symbol: .plus, action: makeKey)
                    Button("Import a key", symbol: .file) { imports = true }
                } label: {
                    Text("Change").type(.controlStrong).foregroundStyle(Theme.ink)
                        .padding(.horizontal, Space.x12)
                        .frame(minHeight: Size.smallButton)
                        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.field))
                }
                .plainMenu()
            }
            HStack(spacing: Space.x8) {
                Text(verbatim: chosen.line).type(.mono).foregroundStyle(Theme.ink).lineLimit(1)
                    .padding(.horizontal, Space.x12)
                    .frame(maxWidth: .infinity, minHeight: Size.smallButton, alignment: .leading)
                    .background(Theme.code, in: RoundedRectangle(cornerRadius: Radius.control))
                CopyIcon(text: chosen.line, label: "Copy the line", color: Theme.ink)
                    .frame(width: 44, height: Size.smallButton)
                    .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.field))
            }
        } else {
            Button("Make a new key", action: makeKey).buttonStyle(.pill)
            Button("Import a key") { imports = true }.buttonStyle(.pill)
        }
    }

    @ViewBuilder
    private var passwordField: some View {
        SecureField(text: $password) { Text("Password").foregroundStyle(Theme.tertiary) }
            .type(.content)
            .foregroundStyle(Theme.ink)
            .textContentType(.password)
            .padding(.horizontal, Space.x12)
            .frame(minHeight: Size.field)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Radius.field))
        HStack(spacing: Space.x12) {
            VStack(alignment: .leading, spacing: 0) {
                Text("Use it once to add this phone’s key").type(.content).foregroundStyle(Theme.ink)
                Text(
                    installsKey
                        ? "Afterwards the key signs in, and the password is forgotten."
                        : "The password is kept in the Keychain and used each time."
                )
                .type(.caption).foregroundStyle(Theme.secondary)
            }
            Spacer(minLength: 0)
            Switch(label: String(localized: "Use it once to add this phone’s key"), isOn: $installsKey)
        }
    }

    private var stepText: String {
        switch step {
        case nil, .connecting: String(localized: "Connecting to \(host.trimmed)…")
        case .signingIn: String(localized: "Signing in…")
        case .startingHub: String(localized: "Looking for Miniphant there…")
        }
    }

    private func makeKey() {
        do { key = try model.keys.make(for: model.preferences.deviceName).id } catch {
            failure = error.userMessage
        }
    }

    /// As it is now, for a machine that is connected again; and a key of this
    /// phone's own from the start.
    private func fill() {
        if host.isEmpty, let replaces, let access = model.ssh(of: replaces) {
            host = access.host
            port = String(access.port)
            user = access.user
            key = access.key
            signIn = access.key == nil ? .password : .key
            if case .hostKeyChanged(let shown, let fingerprint) = replaces.state {
                asks = Asked(hostKey: shown, fingerprint: fingerprint, changed: true)
            }
            trusted = access.hostKey.map { (place, $0) }
        }
        if model.keys.keys.isEmpty { makeKey() }
    }

    // MARK: - Connecting

    private func connect() {
        guard work == nil, isComplete, let number = UInt16(port) else { return }
        failure = nil
        step = nil
        var access = SshAccess(host: host.trimmed, port: number, user: user.trimmed)
        if let trusted, trusted.place == place { access.hostKey = trusted.key }
        work = Task {
            await join(access)
            work = nil
            self.access = .free
        }
    }

    /// Does `work`, which signs in to `host`, again once iOS lets the app
    /// through to it.
    private func reach<Reached>(
        _ host: String, _ work: @MainActor () async throws -> Reached
    ) async throws -> Reached {
        try await model.localNetwork.reach(
            { [host] }, unreached: isUnreached, tell: { access = $0 }, work: work)
    }

    private func join(_ asked: SshAccess) async {
        var access = asked
        let withPassword = signIn == .password
        do {
            var auth: SshAuth
            if withPassword {
                auth = SshAuth.password(password: password)
                if installsKey, let own = try chosenKey ?? model.keys.make(for: model.preferences.deviceName) as SshKey? {
                    let once = auth
                    try await reach(access.host) {
                        try await sshInstallKey(
                            target: access.target, auth: once, publicKey: own.line)
                    }
                    auth = try await model.keys.auth(own.id)
                    access.key = own.id
                }
            } else {
                guard let chosenKey else { return }
                auth = try await model.keys.auth(chosenKey.id)
                access.key = chosenKey.id
            }
            do {
                let joined = try await reach(access.host) {
                    try await sshJoin(
                        target: access.target, auth: auth, device: model.preferences.deviceName,
                        kind: AppModel.kind, listener: Steps { step = $0 })
                }
                try Task.checkCancellation()
                let name = name.trimmed
                let machine = try model.add(
                    access, joined: joined, password: access.key == nil ? password : nil,
                    name: name.isEmpty ? nil : name)
                password = ""
                model.connected(to: machine, asked: replaces)
            } catch let error as SshError where error == .NoHub || error == .HubTooOld {
                hubless = Hubless(shell: SshShell(access, auth: auth), isOld: error == .HubTooOld)
            }
        } catch is CancellationError {
            // The user took it back.
        } catch SshError.HostKeyUnknown(let key, let fingerprint) {
            asks = Asked(hostKey: key, fingerprint: fingerprint, changed: false)
        } catch SshError.HostKeyChanged(let key, let fingerprint, _) {
            asks = Asked(hostKey: key, fingerprint: fingerprint, changed: true)
        } catch let error as SshError {
            if !Task.isCancelled {
                failure = error.sentence(host: access.host, withPassword: withPassword && access.key == nil)
            }
        } catch let error as SshKeyError {
            failure = error.sentence
        } catch {
            failure = error.userMessage
        }
    }
}

extension String {
    fileprivate var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) }
}

/// Hears how far signing in has come on the client core's threads.
private final class Steps: SshJoinListener {
    private let took: @MainActor @Sendable (SshStep) -> Void

    init(_ took: @escaping @MainActor @Sendable (SshStep) -> Void) { self.took = took }

    func step(step: SshStep) {
        Task { @MainActor [took] in took(step) }
    }
}

/// Whether the machine that answers is the one meant: on the first contact,
/// or when it shows another key than before.
struct HostKeySheet: View {
    let host: String
    /// `ssh-ed25519 AAAA…`.
    let hostKey: String
    let fingerprint: String
    let changed: Bool
    let trust: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x12) {
                HStack(spacing: Space.x10) {
                    Icon(.shieldAlert).foregroundStyle(changed ? Theme.danger : Theme.attention)
                    Text(changed ? "This machine’s key changed" : "Is this your machine?")
                        .type(.title).foregroundStyle(Theme.ink)
                        .accessibilityAddTraits(.isHeader)
                }
                .frame(minHeight: Size.button)
                Group {
                    if changed {
                        Text(
                            "\(host) shows another key than before. It was set up anew, or something else answers in its place. Nothing was sent to it."
                        )
                    } else {
                        Text(
                            "This phone has not seen \(host) before. Compare its fingerprint, then trust it. If it ever changes, Miniphant will not connect."
                        )
                    }
                }
                .type(.detail).foregroundStyle(Theme.secondary)
                Well(text: "\(kind.uppercased())\n\(fingerprint)", wraps: true)
                VStack(alignment: .leading, spacing: 0) {
                    Text("On the machine itself:").type(.caption).foregroundStyle(Theme.secondary)
                    Text(verbatim: unbroken("ssh-keygen -lf /etc/ssh/ssh_host_\(kind)_key.pub"))
                        .type(.code).foregroundStyle(Theme.ink)
                }
                VStack(spacing: Space.x8) {
                    if changed {
                        Button("Cancel") { dismiss() }.buttonStyle(.pill(.primary))
                        Button("Trust the new key", action: agree).buttonStyle(.pill(.danger))
                    } else {
                        Button("Trust and connect", action: agree).buttonStyle(.pill(.primary))
                        Button("Cancel") { dismiss() }.buttonStyle(.pill)
                    }
                }
                .padding(.top, Space.x4)
            }
            .padding(.horizontal, Space.x16)
            .padding(.top, Space.x16)
            .padding(.bottom, Space.x12)
        }
        .scrollBounceBehavior(.basedOnSize)
        .sheetPage(detents: [.height(440), .large])
    }

    /// `ed25519`, as the machine's own file is called.
    private var kind: String {
        let type = hostKey.split(separator: " ").first.map(String.init) ?? ""
        return if type.contains("ed25519") {
            "ed25519"
        } else if type.contains("ecdsa") {
            "ecdsa"
        } else {
            "rsa"
        }
    }

    private func agree() {
        dismiss()
        trust()
    }
}

/// The phone is let in, but there is no hub it can talk to: how to get one,
/// and a terminal all the same.
private struct NoHubPage: View {
    let isOld: Bool
    let busy: Bool
    let failure: String?
    let tryAgain: () -> Void
    let openTerminal: () -> Void

    private static let command = "curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh"

    var body: some View {
        ScrollView {
            EmptyPage(
                symbol: .server,
                title: isOld ? "Miniphant there is too old" : "Miniphant is not on it yet",
                detail: isOld
                    ? String(
                        localized: "Update it with this line, then try again. Your sessions go on.")
                    : String(
                        localized:
                            "Install it there with this line, then try again. Your agents stay as they are."
                    )
            ) {
                VStack(spacing: Space.x16) {
                    HStack(alignment: .top, spacing: Space.x12) {
                        Text(verbatim: unbroken(Self.command)).type(.mono)
                            .foregroundStyle(Theme.ink)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        CopyIcon(text: Self.command, label: "Copy the command")
                    }
                    .padding(.horizontal, Space.x12)
                    .padding(.vertical, Space.x10)
                    .background(Theme.code, in: RoundedRectangle(cornerRadius: Radius.control))
                    if let failure { ErrorLine(text: failure) }
                    VStack(spacing: Space.x8) {
                        Button(action: tryAgain) {
                            HStack(spacing: Space.x8) {
                                if busy { Spinner() }
                                Text("Try again")
                            }
                        }
                        .buttonStyle(.pill(.primary))
                        .disabled(busy)
                        Button(action: openTerminal) {
                            HStack(spacing: Space.x8) {
                                Icon(.squareTerminal)
                                Text("Open a terminal over SSH")
                            }
                        }
                        .buttonStyle(.pill)
                    }
                }
            }
            .containerRelativeFrame(.vertical)
        }
        .scrollBounceBehavior(.basedOnSize)
    }
}

/// `text` so that it breaks at spaces and after slashes only, never inside a
/// word at a hyphen or a dot. For show: it is not the same text any more.
func unbroken(_ text: String) -> String {
    let joiner = "\u{2060}"
    return text.reduce(into: "") { shown, character in
        shown.append(character)
        if "-.?=&:".contains(character) { shown += joiner }
    }
}
