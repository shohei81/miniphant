import AppKit
import MphantFFI
import SwiftUI

extension Connector {
    /// A secret that has to be typed in before the connector can work.
    var lacksSecret: Bool {
        secrets.contains { !$0.optional && !$0.set }
    }

    /// Where it stands, as a row's second line; `nil` while it fails, which
    /// `failure` says in red instead.
    var standing: String? {
        switch state {
        case .notAdded: description
        case .needsSignIn: lacksSecret ? "Needs a key" : "Needs signing in"
        case .ready: oauth && signedIn ? "Signed in" : "Ready"
        case .failing: nil
        case .unknown: "Added"
        }
    }

    /// Why it does not work, in the hub's words, while it does not.
    var failure: String? {
        state == .failing ? problem ?? "The last attempt to use it failed" : nil
    }
}

/// A connector of a machine, for the sheet that sets it up.
struct ConnectorRef: Identifiable, Hashable {
    let name: String
    var id: String { name }
}

// MARK: - A machine's connectors

/// The connectors of a machine's hub, opened from a bot's page: every bot
/// on the machine may reach services with them.
struct ConnectorsSheet: View {
    let machine: MachineConnection
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SheetFrame(title: "Connectors on “\(machine.name)”", width: Size.wideSheet) {
            ConnectorsForm(machine: machine)
        } actions: {
            Button("Close") { dismiss() }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
        }
    }
}

/// The catalogue of one machine's hub: what is added and how it stands,
/// then what can be added. Each opens its own sheet to set it up.
private struct ConnectorsForm: View {
    let machine: MachineConnection

    @ViewState private var open: ConnectorRef?
    @ViewState private var adding: String?
    @ViewState private var failure: String?

    var body: some View {
        let connected = machine.state == .connected
        VStack(alignment: .leading, spacing: Space.x24) {
            if let connectors = machine.connectors {
                let added = connectors.filter { $0.state != .notAdded }
                let more = connectors.filter { $0.state == .notAdded }
                SettingsSection(label: "Added") {
                    if added.isEmpty {
                        SettingsRow(label: "Nothing yet")
                    }
                    ForEach(added, id: \.name) { connector in
                        SettingsRow(
                            label: connector.title, detail: connector.standing,
                            failure: connector.failure
                        ) {
                            if canChange {
                                Button(connector.state == .needsSignIn ? "Set up" : "Manage") {
                                    open = ConnectorRef(name: connector.name)
                                }
                                .buttonStyle(.pill(height: Size.smallButton))
                                .accessibilityLabel("Manage \(connector.title)")
                            }
                        }
                    }
                }
                if !more.isEmpty {
                    SettingsSection(label: "Can be added") {
                        ForEach(more, id: \.name) { connector in
                            SettingsRow(label: connector.title, detail: connector.description) {
                                if canChange {
                                    Button("Add") { add(connector) }
                                        .buttonStyle(.pill(height: Size.smallButton))
                                        .disabled(adding != nil)
                                        .accessibilityLabel("Add \(connector.title)")
                                }
                            }
                        }
                    }
                }
            } else if connected, failure == nil {
                LoadingLine(text: "Asking “\(machine.name)” for its connectors")
                    .padding(.horizontal, Space.x4)
            }
            VStack(alignment: .leading, spacing: Space.x8) {
                if let failure {
                    ErrorLine(message: failure)
                }
                if !connected {
                    DetailText("“\(machine.name)” is not connected")
                } else if !machine.control {
                    DetailText("This device is paired read-only")
                }
                DetailText(
                    "Connectors let bots reach your mail, calendar, notes and other services. Keys and sign-ins are kept in the hub's vault on “\(machine.name)”, never on this Mac."
                )
                .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, Space.x4)
        }
        // Again when the connection comes back: the page may be opened
        // before the hub is reached.
        .task(id: connected) {
            guard connected else { return }
            do {
                try await machine.loadConnectors()
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
        .sheet(item: $open) { ref in
            ConnectorSheet(machine: machine, name: ref.name)
        }
    }

    private var canChange: Bool {
        machine.state == .connected && machine.control
    }

    /// Adds it, then opens it when it needs something typed in or a sign-in.
    private func add(_ connector: Connector) {
        adding = connector.name
        Task {
            do {
                try await machine.addConnector(connector.name)
                failure = nil
                if machine.connector(named: connector.name)?.state != .ready {
                    open = ConnectorRef(name: connector.name)
                }
            } catch {
                failure = error.userMessage
            }
            adding = nil
        }
    }
}

// MARK: - One connector

/// Sets up one connector of a machine: adds it, takes its keys, signs in to
/// it in the browser, checks it, and removes it. The same sheet serves a
/// machine's connectors, a new bot's first run and the bot page.
struct ConnectorSheet: View {
    let machine: MachineConnection
    let name: String

    @Environment(\.dismiss) private var dismiss
    /// What was typed for each secret, by key, until it is stored.
    @ViewState private var typed: [String: String] = [:]
    @ViewState private var busy: Work?
    @ViewState private var failure: String?
    /// The sign-in under way.
    @ViewState private var signIn: SignIn?
    /// Counts sign-ins, so the end of one the user stopped waiting for is
    /// not taken for the end of the next.
    @ViewState private var attempt = 0
    @ViewState private var pasted = ""
    @ViewState private var confirmingRemoval = false
    @ViewState private var forget = false

    private enum Work {
        case adding, saving, signingIn, checking, removing
    }

    var body: some View {
        if let connector = machine.connector(named: name) {
            sheet(connector)
        } else {
            SheetFrame(title: name, message: nil) {
                if let failure {
                    ErrorLine(message: failure)
                } else {
                    LoadingLine(text: "Asking “\(machine.name)” about it")
                }
            } actions: {
                Button("Close") { dismiss() }
                    .buttonStyle(.pill)
                    .keyboardShortcut(.cancelAction)
            }
            .task { await load() }
        }
    }

    private func sheet(_ connector: Connector) -> some View {
        SheetFrame(title: connector.title, message: connector.description, width: Size.wideSheet) {
            SettingsGroup {
                SettingsRow(
                    label: "On “\(machine.name)”",
                    detail: connector.state == .notAdded ? "Not added" : connector.standing,
                    failure: connector.failure)
            }
            if let requires = connector.requires {
                // The catalogue marks commands as code; here they are words.
                DetailText("Needs \(requires.replacing("`", with: "")) on “\(machine.name)”")
                    .fixedSize(horizontal: false, vertical: true)
            }
            if connector.custom {
                DetailText("Set up by hand in the hub's apps.toml, and changed there.")
                    .fixedSize(horizontal: false, vertical: true)
            } else if connector.state != .notAdded, canChange {
                ForEach(connector.secrets, id: \.key) { secret in
                    secretField(secret)
                }
                if connector.oauth {
                    signInGroup(connector)
                }
            }
            if confirmingRemoval {
                SettingsGroup {
                    SettingsRow(
                        label: "Also forget its keys and sign-in",
                        detail: "Otherwise they stay in the vault for when it is added again"
                    ) {
                        Switch(label: "Also forget its keys and sign-in", isOn: $forget)
                    }
                }
            }
            if busy == .checking {
                LoadingLine(text: "Checking. The first time may take minutes.")
            }
            // A failed check is said once, by the state above.
            if let failure, failure != connector.failure {
                ErrorLine(message: failure)
            }
        } actions: {
            actions(connector)
        }
    }

    @ViewBuilder
    private func secretField(_ secret: ConnectorSecret) -> some View {
        Field(
            label: secret.optional ? "\(secret.label) (optional)" : secret.label, note: secret.help
        ) {
            HStack(spacing: Space.x8) {
                TextBox(
                    label: secret.label,
                    prompt: secret.set ? "Stored; type to replace it" : "",
                    text: Binding(
                        get: { typed[secret.key] ?? "" },
                        set: { typed[secret.key] = $0 }),
                    secure: true)
                if let link = secret.link.flatMap(URL.init(string:)) {
                    Button("Get one") { NSWorkspace.shared.open(link) }
                        .buttonStyle(.pill(.plain))
                        .help(link.absoluteString)
                }
            }
        }
        .disabled(busy != nil)
    }

    @ViewBuilder
    private func signInGroup(_ connector: Connector) -> some View {
        SettingsGroup {
            SettingsRow(
                label: "Sign-in",
                detail: signIn != nil
                    ? "Waiting for the browser" : connector.signedIn ? "Signed in" : "Not signed in"
            ) {
                if signIn != nil {
                    HStack(spacing: Space.x8) {
                        Spinner()
                        Button("Stop waiting") { stopWaiting() }
                            .buttonStyle(.pill(height: Size.smallButton))
                    }
                } else {
                    Button(connector.signedIn ? "Sign in again" : "Sign in") { startSignIn() }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .disabled(busy != nil || (connector.lacksSecret && !typedAll(connector)))
                }
            }
        }
        if let signIn {
            if let code = signIn.code {
                Field(label: "Code", note: "The page in the browser asks for it") {
                    Well(text: code, maxLines: 1)
                }
            } else if !machine.isLocal, signIn.redirect != nil {
                // The service sends the browser back to the hub's machine,
                // where this Mac's browser finds nothing.
                Field(
                    label: "The address the browser ended on",
                    note:
                        "After you sign in, the browser lands on a page of “\(machine.name)” that does not open here. Copy that page's whole address and paste it."
                ) {
                    HStack(spacing: Space.x8) {
                        TextBox(label: "The address the browser ended on", text: $pasted)
                        Button("Finish") { finishSignIn() }
                            .buttonStyle(.pill)
                            .disabled(pasted.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func actions(_ connector: Connector) -> some View {
        // Signing in and checking say so where they show.
        if busy == .adding || busy == .saving || busy == .removing {
            Spinner()
        }
        if !canChange {
            Button("Done") { dismiss() }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
        } else if connector.state == .notAdded {
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button("Add") { run(.adding) { try await machine.addConnector(name) } }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(busy != nil)
        } else if confirmingRemoval {
            Button("Keep it") { confirmingRemoval = false }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button("Remove") { remove() }
                .buttonStyle(.pill(.danger))
                .disabled(busy != nil)
        } else {
            if !connector.custom {
                Button("Remove…") { confirmingRemoval = true }
                    .buttonStyle(.pill)
                    .disabled(busy != nil)
                Spacer(minLength: 0)
            }
            Button("Check") { run(.checking) { try await machine.checkConnector(name) } }
                .buttonStyle(.pill)
                .help("Start it and ask for its tools; the first time may take minutes")
                .disabled(busy != nil || connector.lacksSecret)
            if hasTyped {
                Button("Save") { run(.saving) { try await saveTyped() } }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
                    .disabled(busy != nil)
            } else {
                Button("Done") { dismiss() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
            }
        }
    }

    // MARK: State

    private var canChange: Bool {
        machine.state == .connected && machine.control
    }

    private var hasTyped: Bool {
        typed.values.contains { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    /// Whether every secret it still lacks has been typed in here.
    private func typedAll(_ connector: Connector) -> Bool {
        connector.secrets.allSatisfy { secret in
            secret.optional || secret.set
                || !(typed[secret.key] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                    .isEmpty
        }
    }

    private func load() async {
        do {
            try await machine.loadConnectors()
            if machine.connector(named: name) == nil {
                failure = "“\(machine.name)” does not know this connector"
            }
        } catch {
            failure = error.userMessage
        }
    }

    /// Runs one change; the hub's refusal is shown in its own words.
    private func run(_ work: Work, _ change: @escaping () async throws -> Void) {
        busy = work
        Task {
            do {
                try await change()
                failure = nil
            } catch {
                failure = error.userMessage
            }
            busy = nil
        }
    }

    /// Stores what was typed, and forgets it here.
    private func saveTyped() async throws {
        for (key, value) in typed {
            let secret = value.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !secret.isEmpty else { continue }
            try await machine.setConnectorSecret(secret, key: key, of: name)
            typed[key] = nil
        }
    }

    /// Opens the service's sign-in page in this Mac's browser and waits for
    /// the hub to hear how it ended.
    private func startSignIn() {
        attempt += 1
        let attempt = attempt
        busy = .signingIn
        pasted = ""
        Task {
            do {
                try await saveTyped()
                let started = try await machine.signIn(name)
                guard attempt == self.attempt else { return }
                signIn = started
                if let url = URL(string: started.url) { NSWorkspace.shared.open(url) }
                try await machine.awaitSignIn(name)
                guard attempt == self.attempt else { return }
                failure = nil
            } catch {
                guard attempt == self.attempt else { return }
                failure = error.userMessage
            }
            signIn = nil
            busy = nil
        }
    }

    private func finishSignIn() {
        let address = pasted.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            do {
                try await machine.finishSignIn(name, redirect: address)
            } catch {
                failure = error.userMessage
            }
        }
    }

    /// The hub gives up on the sign-in by itself in a while.
    private func stopWaiting() {
        attempt += 1
        signIn = nil
        busy = nil
    }

    private func remove() {
        busy = .removing
        Task {
            do {
                try await machine.removeConnector(name, forget: forget)
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = nil
        }
    }
}

// MARK: - A bot's connectors

/// What a bot may touch, as one settings group: one switch for every
/// connector of its machine, now and later, and when that is off, a switch
/// per connector, those allowed first and the rest under Others. A
/// connector not added on the machine offers `add` instead of a switch,
/// where it is given.
struct BotConnectorsGroup: View {
    let machine: MachineConnection
    /// The connectors allowed by name; `nil` for every one.
    @Binding var allowed: [String]?
    var editable = true
    var add: ((String) -> Void)?

    var body: some View {
        let catalogue = machine.connectors ?? []
        let added = catalogue.filter { $0.state != .notAdded }
        SettingsGroup {
            SettingsRow(
                label: "Everything connected on “\(machine.name)”",
                detail: allowed == nil ? summary(of: added) : nil
            ) {
                if editable {
                    Switch(
                        label: "Everything connected on “\(machine.name)”",
                        isOn: Binding(
                            get: { allowed == nil },
                            set: { allowed = $0 ? nil : added.map(\.name) }))
                }
            }
            if let allowed {
                rows(allowed, catalogue: catalogue)
            }
        }
    }

    /// Rows, not a view of its own, so the group draws its lines between them.
    @ViewBuilder
    private func rows(_ allowed: [String], catalogue: [Connector]) -> some View {
        // A name the catalogue no longer has is still shown, to be switched off.
        let unknown = allowed.filter { name in !catalogue.contains { $0.name == name } }
        let others = catalogue.filter { !allowed.contains($0.name) }
        Group {
            ForEach(catalogue.filter { allowed.contains($0.name) }, id: \.name) { connector in
                row(connector)
            }
            ForEach(unknown, id: \.self) { name in
                SettingsRow(label: name, detail: "Not on “\(machine.name)”") {
                    toggle(name, label: name)
                }
            }
            if !others.isEmpty {
                SettingsRow(label: "Others", detail: "It may not use these")
                ForEach(others, id: \.name) { connector in
                    row(connector)
                }
            }
        }
    }

    @ViewBuilder
    private func row(_ connector: Connector) -> some View {
        if connector.state == .notAdded, let add, editable {
            SettingsRow(label: connector.title, detail: "Not added on “\(machine.name)”") {
                Button("Add") { add(connector.name) }
                    .buttonStyle(.pill(height: Size.smallButton))
                    .accessibilityLabel("Add \(connector.title)")
            }
        } else {
            SettingsRow(
                label: connector.title,
                detail: connector.state == .notAdded
                    ? "Not added on “\(machine.name)”" : connector.standing,
                failure: connector.failure
            ) {
                toggle(connector.name, label: connector.title)
            }
        }
    }

    @ViewBuilder
    private func toggle(_ name: String, label: String) -> some View {
        if editable {
            Switch(
                label: label,
                isOn: Binding(
                    get: { allowed?.contains(name) ?? true },
                    set: { on in
                        var names = allowed ?? []
                        names.removeAll { $0 == name }
                        if on { names.append(name) }
                        allowed = names
                    }))
        }
    }

    private func summary(of added: [Connector]) -> String {
        added.isEmpty ? "Nothing is connected yet" : added.map(\.title).joined(separator: ", ")
    }
}
