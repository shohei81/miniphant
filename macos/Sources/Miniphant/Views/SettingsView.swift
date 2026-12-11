import AppKit
import MphantFFI
import NotificationRules
import SwiftUI

/// The app's settings, in the place of the pane beside the sidebar: the
/// pages at the left, the chosen page in one column at the right. Back, Esc
/// and Cmd-W lead back to what was on show, as anything chosen in the
/// sidebar does.
struct SettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        let page = model.settings ?? .general
        HStack(spacing: 0) {
            VStack(spacing: Space.x2) {
                // Below the strip of the window's title bar, which takes the
                // clicks on it.
                Button {
                    model.settings = nil
                } label: {
                    Label("Back", systemImage: "chevron.backward")
                }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
                .help("Back to \(model.tab.title)")
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.bottom, Space.x10)
                ForEach(AppModel.SettingsPage.allCases) { item in
                    NavRow(title: item.title, selected: item == page) {
                        model.settings = item
                    }
                }
                Spacer(minLength: 0)
            }
            // The window's buttons sit over the top of the list.
            .padding(.top, Size.header)
            .padding(.horizontal, Space.x10)
            .padding(.bottom, Space.x10)
            .frame(width: Size.settingsList)
            Line(vertical: true)
            VStack(spacing: 0) {
                Color.clear.frame(height: Size.header)
                ScrollView {
                    VStack(alignment: .leading, spacing: Space.x20) {
                        Text(page.title)
                            .text(.title, .semibold)
                            .padding(.horizontal, Space.x4)
                            .accessibilityAddTraits(.isHeader)
                        VStack(alignment: .leading, spacing: Space.x24) {
                            switch page {
                            case .general: GeneralPage(model: model)
                            case .notifications: NotificationsPage(model: model)
                            case .connectors: ConnectorsPage(model: model)
                            case .voice: VoicePage(model: model)
                            case .aboutYou: AboutYouPage(model: model)
                            case .devices: DevicesPage(model: model)
                            }
                        }
                    }
                    .padding(.horizontal, Space.x48)
                    .padding(.bottom, Space.x24)
                    .frame(maxWidth: Size.settingsColumn, alignment: .leading)
                    .frame(maxWidth: .infinity)
                    .overlayScrollers()
                }
                .clipped()
            }
        }
        .background(theme.background)
        // Cmd-W closes the settings rather than the window. A shortcut in
        // the window comes before the menu's.
        .background {
            Button("Close settings") { model.settings = nil }
                .keyboardShortcut("w")
                .opacity(0)
                .accessibilityHidden(true)
        }
        // Whatever had the keyboard under the settings lets go of it.
        .onAppear { NSApp.keyWindow?.makeFirstResponder(nil) }
    }
}

// MARK: - General

private struct GeneralPage: View {
    @Bindable var model: AppModel

    var body: some View {
        SettingsSection(label: "Appearance") {
            SettingsRow(label: "Theme") {
                Select(
                    label: "Theme", selection: $model.themeChoice,
                    options: ThemeChoice.allCases.map { SelectOption(value: $0, title: $0.label) })
            }
        }
        if model.localHub.available {
            ThisMacSection(model: model)
        }
        SettingsSection(label: "Machines") {
            ForEach(model.machines) { machine in
                SettingsRow(label: machine.name, detail: detail(of: machine)) {
                    Button("Remove") { model.removing = machine }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
            SettingsRow(
                label: "Add a machine",
                detail: "With the pairing link that “mphd pair” prints on it"
            ) {
                Button("Add") { model.pairing = .add }
                    .buttonStyle(.pill(height: Size.smallButton))
            }
        }
        UpdatesSection(updates: model.updates)
    }

    /// Where the machine is, and what is the matter with it if anything is.
    private func detail(of machine: MachineConnection) -> String {
        let place = machine.isLocal ? "This Mac" : machine.address ?? "No pairing link"
        switch machine.state {
        case .connected: return machine.control ? place : "\(place) · read-only"
        case .connecting, .retrying: return "\(place) · offline"
        case .rejected, .linkMissing: return "\(place) · must be paired again"
        case .untrusted: return "\(place) · not the hub it was paired with"
        }
    }
}

// MARK: - Notifications

/// A switch per kind of notification, kept on this Mac only, and what to
/// do when macOS does not let the app notify.
private struct NotificationsPage: View {
    @Bindable var model: AppModel

    var body: some View {
        switch model.notificationPermission {
        case .notAsked:
            SettingsSection(label: "This Mac") {
                SettingsRow(
                    label: "Miniphant may not notify you yet",
                    detail: "macOS asks you once."
                ) {
                    Button("Allow") { model.askNotificationPermission() }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
        case .denied:
            SettingsSection(label: "This Mac") {
                SettingsRow(
                    label: "Notifications are off for Miniphant",
                    detail: "Turn them on in System Settings, under Notifications."
                ) {
                    Button("Open System Settings") { NSWorkspace.shared.open(Self.systemSettings) }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
        case .allowed, nil:
            EmptyView()
        }
        SettingsSection(label: "Tell me about") {
            ForEach(NotificationKind.allCases, id: \.self) { kind in
                SettingsRow(label: kind.title, detail: kind.detail) {
                    Switch(
                        label: kind.title,
                        isOn: Binding(
                            get: { model.notified.contains(kind) },
                            set: { model.setNotifies(kind, $0) }))
                }
            }
        }
        DetailText("These switches are for this Mac; your other devices keep their own.")
            .padding(.horizontal, Space.x4)
            .task { await model.refreshNotificationPermission() }
            .onReceive(
                NotificationCenter.default.publisher(
                    for: NSApplication.didBecomeActiveNotification)
            ) { _ in
                Task { await model.refreshNotificationPermission() }
            }
    }

    /// Miniphant's own page of the Notifications settings.
    private static var systemSettings: URL {
        let page = "x-apple.systempreferences:com.apple.Notifications-Settings.extension"
        guard let id = Bundle.main.bundleIdentifier else { return URL(string: page)! }
        return URL(string: "\(page)?id=\(id)")!
    }
}

// MARK: - Pages of one machine

/// A page about one machine's hub: which machine, when there are several,
/// then what the page shows for it.
private struct MachinePage<Content: View>: View {
    @Bindable var model: AppModel
    /// What the machine choice is for, e.g. "Voice calls with bots on".
    let label: String
    @ViewBuilder let content: (MachineConnection) -> Content

    var body: some View {
        if let machine {
            if model.machines.count > 1 {
                SettingsSection(label: "Machine") {
                    SettingsRow(label: label) {
                        Select(
                            label: "Machine",
                            selection: Binding(
                                get: { machine.id },
                                set: {
                                    model.settingsMachine = $0
                                    model.voiceForCall = false
                                }),
                            options: model.machines.map {
                                SelectOption(value: $0.id, title: $0.name)
                            })
                    }
                }
            }
            content(machine)
                // A fresh page per machine: each has its own settings.
                .id(machine.id)
        } else {
            DetailText("No machines yet")
                .padding(.horizontal, Space.x4)
        }
    }

    /// The machine asked for, else the one in front of the user, else the
    /// first this device may change things on.
    private var machine: MachineConnection? {
        model.settingsMachine.flatMap(model.machine(id:))
            ?? model.selectedMachine
            ?? model.machines.first(where: \.canChangeVoice)
            ?? model.machines.first
    }
}

// MARK: - Connectors

/// The connectors of a machine's hub, which its bots reach services with.
private struct ConnectorsPage: View {
    @Bindable var model: AppModel

    var body: some View {
        MachinePage(model: model, label: "Connectors on") { machine in
            ConnectorsForm(machine: machine)
        }
    }
}

// MARK: - About you

/// What every bot on a machine is told about the user: its hub's `USER.md`.
private struct AboutYouPage: View {
    @Bindable var model: AppModel

    var body: some View {
        MachinePage(model: model, label: "For the bots on") { machine in
            UserNotesForm(machine: machine)
        }
    }
}

private struct UserNotesForm: View {
    let machine: MachineConnection
    @ViewState private var notes = NotesEditor()

    var body: some View {
        let connected = machine.state == .connected
        let canEdit = connected && machine.control
        VStack(alignment: .leading, spacing: Space.x12) {
            VStack(alignment: .leading, spacing: Space.x8) {
                DetailText("What every bot on “\(machine.name)” knows about you", style: .label)
                    .padding(.horizontal, Space.x4)
                    .accessibilityAddTraits(.isHeader)
                NotesField(
                    label: "About you", notes: notes, editable: canEdit,
                    readOnly: connected && !machine.control)
            }
            DetailText(
                "Your name, how you like to be answered, what you work on. Bots read it with every conversation; it stays on the machine."
            )
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, Space.x4)
            if !connected {
                DetailText("“\(machine.name)” is not connected")
                    .padding(.horizontal, Space.x4)
            }
            if canEdit {
                HStack(spacing: Space.x8) {
                    if notes.loading || notes.saving {
                        Spinner()
                    }
                    Spacer(minLength: 0)
                    Button(notes.conflict ? "Save anyway" : "Save") {
                        Task { await notes.save() }
                    }
                    .buttonStyle(.pill(.primary))
                    .disabled(!notes.canSave)
                }
            }
        }
        // Again when the connection comes back: the page may be opened
        // before the hub is reached.
        .task(id: connected) {
            guard connected else { return }
            notes.bind(
                read: { try await machine.userNotes() },
                write: { try await machine.setUserNotes($0) })
            await notes.load()
        }
    }
}

// MARK: - Voice

/// The speech-to-speech model a machine's hub uses for voice calls.
private struct VoicePage: View {
    @Bindable var model: AppModel

    var body: some View {
        MachinePage(model: model, label: "Voice calls with bots on") { machine in
            VoiceForm(machine: machine, forCall: model.voiceForCall)
        }
    }
}

private struct VoiceForm: View {
    let machine: MachineConnection
    /// A call the hub has no voice model for led here.
    let forCall: Bool

    /// The providers a hub knows by name, each with a model and a voice of
    /// its own to start from.
    private static let known = [
        VoiceSettings(engine: "xai", model: "grok-voice-latest", voice: "eve"),
        VoiceSettings(engine: "openai", model: "gpt-realtime-2.1", voice: "marin"),
    ]

    @ViewState private var engine = VoiceForm.known[0].engine
    @ViewState private var modelName = VoiceForm.known[0].model
    @ViewState private var voice = VoiceForm.known[0].voice
    @ViewState private var apiKey = ""
    /// What the hub has now; `nil` while no voice model is chosen.
    @ViewState private var saved: VoiceSettings?
    @ViewState private var providers: [EngineChoice] = []
    @ViewState private var loading = true
    @ViewState private var busy = false
    @ViewState private var failure: String?
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x12) {
            SettingsSection(label: "Speech-to-speech model") {
                SettingsRow(label: "Provider") {
                    Select(label: "Provider", selection: $engine, options: providerOptions)
                }
                if let custom, engine == custom.engine {
                    // Set up by hand on the hub, with an address this page
                    // does not know; it is only shown.
                    SettingsRow(label: "Model") { DetailText(custom.model) }
                    SettingsRow(label: "Voice") { DetailText(custom.voice) }
                } else {
                    SettingsRow(label: "Model") {
                        TextBox(
                            label: "Model", prompt: "The provider's name for it", text: $modelName
                        )
                        .frame(width: Size.settingsField)
                    }
                    SettingsRow(label: "Voice") {
                        TextBox(
                            label: "Voice", prompt: "The provider's name for it", text: $voice
                        )
                        .frame(width: Size.settingsField)
                    }
                    if isReady == false {
                        SettingsRow(
                            label: "API key",
                            detail: "Goes to the hub's vault, not kept on this Mac"
                        ) {
                            TextBox(label: "API key", text: $apiKey, secure: true)
                                .frame(width: Size.settingsField)
                        }
                    }
                }
            }
            .disabled(loading || busy || !machine.canChangeVoice)
            // A provider's models and voices are its own.
            .onChange(of: engine) { suggest() }

            notes
                .padding(.horizontal, Space.x4)

            HStack(spacing: Space.x8) {
                if machine.canChangeVoice, loading || busy {
                    Spinner()
                }
                Spacer(minLength: 0)
                Button("Turn off") { store(nil) }
                    .buttonStyle(.pill)
                    .help("Choose no voice model; calls cannot be placed then")
                    .disabled(busy || loading || saved == nil)
                Button("Save") { store(edited) }
                    .buttonStyle(.pill(.primary))
                    .disabled(busy || loading || !isComplete || !isChanged)
            }
            .disabled(!machine.canChangeVoice)
        }
        // Again when the connection comes back: the page may be opened
        // before the hub is reached.
        .task(id: machine.canChangeVoice) { await load() }
    }

    @ViewBuilder
    private var notes: some View {
        if !machine.canChangeVoice {
            DetailText(
                machine.state == .connected
                    ? "This device is paired read-only"
                    : "“\(machine.name)” is not connected")
        } else if forCall, saved == nil, !loading {
            Text("No voice model is chosen for this machine yet. Choose one to call its bots.")
                .text(.body)
        }
        DetailText(
            "A voice call connects this Mac's microphone and speaker to a speech-to-speech model. The hub holds the connection to the provider and keeps its key."
        )
        .fixedSize(horizontal: false, vertical: true)
        if let custom, engine == custom.engine {
            DetailText(
                "“\(custom.engine)” was set up in the hub's voice.toml. Choosing another provider here replaces it."
            )
            .fixedSize(horizontal: false, vertical: true)
        }
        if let failure {
            ErrorLine(message: failure)
        }
    }

    // MARK: State

    private var providerOptions: [SelectOption<String>] {
        var options = Self.known.map { SelectOption(value: $0.engine, title: label($0.engine)) }
        if let custom {
            options.append(
                SelectOption(value: custom.engine, title: custom.engine, header: "Custom"))
        }
        return options
    }

    /// What the hub has, when it is a provider it does not know by name.
    private var custom: VoiceSettings? {
        guard let saved, !Self.known.contains(where: { $0.engine == saved.engine }) else {
            return nil
        }
        return saved
    }

    /// Whether the provider's key is stored; `nil` when the hub does not say.
    private var isReady: Bool? {
        providers.first { $0.name == engine }?.ready
    }

    private func label(_ engine: String) -> String {
        providers.first { $0.name == engine }?.ready == false
            ? "\(engine) — needs an API key" : engine
    }

    private var edited: VoiceSettings {
        if let custom, engine == custom.engine { return custom }
        return VoiceSettings(
            engine: engine, model: modelName.trimmingCharacters(in: .whitespaces),
            voice: voice.trimmingCharacters(in: .whitespaces))
    }

    private var isComplete: Bool {
        !edited.model.isEmpty && !edited.voice.isEmpty
    }

    /// Nothing is sent to the hub unless something here differs from what it has.
    private var isChanged: Bool {
        edited != saved || !typedKey.isEmpty
    }

    private var typedKey: String {
        apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func suggest() {
        let fitting = saved?.engine == engine ? saved : Self.known.first { $0.engine == engine }
        guard let fitting else { return }
        modelName = fitting.model
        voice = fitting.voice
        apiKey = ""
    }

    private func load() async {
        guard machine.canChangeVoice else { return }
        loading = true
        do {
            providers = try await machine.engines().filter(\.provider)
            saved = try await machine.voice()
            if let saved {
                engine = saved.engine
                modelName = saved.model
                voice = saved.voice
            }
            failure = nil
        } catch {
            failure = error.userMessage
        }
        loading = false
    }

    /// Stores a key typed here, then the choice; `nil` turns voice off. The
    /// hub's refusal is shown in its own words.
    private func store(_ choice: VoiceSettings?) {
        busy = true
        Task {
            do {
                if let choice {
                    if isReady == false, !typedKey.isEmpty {
                        // The provider's key is the vault secret named like it.
                        try await machine.setSecret(typedKey, named: choice.engine)
                        apiKey = ""
                    }
                    if choice != saved { try await machine.setVoice(choice) }
                } else {
                    try await machine.setVoice(nil)
                }
                // What the hub has now, and whether its providers have keys.
                await load()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}

// MARK: - Devices

/// This device's pairings. Other devices are paired, listed and revoked on
/// the hub's machine, with `mphd`.
private struct DevicesPage: View {
    let model: AppModel

    var body: some View {
        SettingsSection(label: "This Mac is paired with") {
            ForEach(model.machines) { machine in
                SettingsRow(label: machine.name, detail: pairing(of: machine)) {
                    Button("Pair again") { model.pairAgain(machine) }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
        }
        if model.localHub.canPair {
            HubDevicesSection(model: model)
        }
        DetailText(
            "The devices of a hub on another machine are managed there: “mphd pair <name>” prints a pairing link for a new device, “mphd devices” lists the paired ones, and “mphd revoke <name>” removes one."
        )
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, Space.x4)
    }

    /// What this Mac may do on the machine, or why it can do nothing.
    private func pairing(of machine: MachineConnection) -> String {
        switch machine.state {
        case .connected: machine.control ? "Can control" : "Read-only"
        case .connecting, .retrying: "Not connected"
        case .rejected: "The hub no longer knows this device"
        case .linkMissing: "The pairing link is missing from the Keychain"
        case .untrusted: "Not the hub it was paired with"
        }
    }
}
