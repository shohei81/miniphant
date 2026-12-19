import AppKit
import HubSession
import MphantFFI
import NotificationRules
import SessionRules
import SwiftUI

/// The app's settings: a sheet over the window, on a scrim, with the pages
/// at the left and the chosen page at the right. The close button, Esc and
/// Cmd-W close it; what was on show under it stays as it was, and the
/// settings open again on the page they were left on.
struct SettingsView: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        let page = model.settings ?? .general
        let shape = RoundedRectangle(cornerRadius: Radius.sheet)
        ZStack {
            Color.black.opacity(theme.isDark ? Strength.scrimDark : Strength.scrim)
                .ignoresSafeArea()
                .accessibilityHidden(true)
            VStack(spacing: 0) {
                HStack {
                    Text(lang.localized("Settings"))
                        .font(.system(size: 15, weight: .semibold))
                        .accessibilityAddTraits(.isHeader)
                    Spacer(minLength: 0)
                    IconButton(symbol: "xmark", label: lang.localized("Close settings")) {
                        model.settings = nil
                    }
                    .keyboardShortcut(.cancelAction)
                }
                .padding(.leading, Space.x24)
                .padding(.trailing, Space.x16)
                .frame(height: Size.settingsHeader)
                HStack(alignment: .top, spacing: 0) {
                    VStack(spacing: Space.x2) {
                        ForEach(AppModel.SettingsPage.allCases) { item in
                            NavRow(title: item.title(in: lang), selected: item == page) {
                                model.settings = item
                            }
                        }
                        Spacer(minLength: 0)
                    }
                    .padding(.leading, Space.x12)
                    .frame(width: Size.settingsList)
                    ScrollView {
                        VStack(alignment: .leading, spacing: Space.x20) {
                            Text(page.title(in: lang))
                                .text(.title, .semibold)
                                .padding(.horizontal, Space.x4)
                                .accessibilityAddTraits(.isHeader)
                            VStack(alignment: .leading, spacing: Space.x24) {
                                switch page {
                                case .general: GeneralPage(model: model)
                                case .notifications: NotificationsPage(model: model)
                                case .voice: VoicePage(model: model)
                                case .devices: DevicesPage(model: model)
                                }
                            }
                        }
                        .padding(.leading, Space.x20)
                        .padding(.trailing, Space.x24)
                        .padding(.bottom, Space.x24)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .overlayScrollers()
                    }
                    .clipped()
                }
            }
            .frame(
                maxWidth: Size.settingsSheet.width, maxHeight: Size.settingsSheet.height
            )
            .background(theme.raised, in: shape)
            .overlay(
                shape.strokeBorder(
                    theme.isDark ? Color.white.opacity(0.12) : Color.black.opacity(0.10),
                    lineWidth: 0.5)
            )
            .clipShape(shape)
            .shadow(color: .black.opacity(theme.isDark ? 0.45 : 0.16), radius: 30, y: 16)
            .padding(Space.x24)
            .accessibilityElement(children: .contain)
            .accessibilityLabel(lang.localized("Settings"))
        }
        // Cmd-W closes the settings rather than the window. A shortcut in
        // the window comes before the menu's.
        .background {
            Button(lang.localized("Close settings")) { model.settings = nil }
                .keyboardShortcut("w")
                .opacity(0)
                .accessibilityHidden(true)
        }
        // Whatever had the keyboard under the settings lets go of it.
        .onAppear { NSApp.keyWindow?.makeFirstResponder(nil) }
    }
}

/// Light, Dark and System as tiles, each with a small picture of the window
/// in that theme.
private struct ThemeTiles: View {
    @Binding var choice: ThemeChoice

    var body: some View {
        HStack(spacing: Space.x8) {
            ForEach([ThemeChoice.light, .dark, .system]) { item in
                ThemeTile(item: item, selected: choice == item) { choice = item }
            }
        }
        .padding(Space.x12)
    }
}

private struct ThemeTile: View {
    @Environment(\.appLanguage) private var lang
    let item: ThemeChoice
    let selected: Bool
    let action: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.tile)
        Button(action: action) {
            VStack(spacing: Space.x8) {
                preview
                Text(item == .system ? lang.localized("System") : lang.localized(item.label))
                    .text(.body, selected ? .medium : .regular)
                    .foregroundStyle(theme.ink)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, Space.x14)
            .background(selected ? theme.fillPressed : theme.fill, in: shape)
            .overlay(shape.strokeBorder(selected ? theme.accent : .clear, lineWidth: Size.line))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(item == .system ? lang.localized("System") : lang.localized(item.label))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    /// The window in the theme: its sidebar and a message; System shows
    /// light and dark halves.
    @ViewBuilder
    private var preview: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.small)
        Group {
            switch item {
            case .light: WindowPicture(theme: .light)
            case .dark: WindowPicture(theme: .dark)
            case .system:
                HStack(spacing: 0) {
                    WindowPicture(theme: .light)
                        .frame(width: Size.themePreview.width / 2, alignment: .leading)
                        .clipped()
                    WindowPicture(theme: .dark)
                        .frame(width: Size.themePreview.width / 2, alignment: .trailing)
                        .clipped()
                }
            }
        }
        .frame(width: Size.themePreview.width, height: Size.themePreview.height)
        .clipShape(shape)
        .overlay(shape.strokeBorder(theme.line, lineWidth: Size.line))
        .accessibilityHidden(true)
    }
}

/// A window drawn small: the sidebar with two rows, a message and the
/// composer.
private struct WindowPicture: View {
    let theme: Theme

    var body: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 3) {
                ForEach(0..<3) { row in
                    Capsule().fill(row == 0 ? theme.fill : theme.line)
                        .frame(width: row == 0 ? 16 : 12, height: 3)
                }
                Spacer(minLength: 0)
            }
            .padding(4)
            .frame(width: 24, alignment: .leading)
            .frame(maxHeight: .infinity)
            .background(theme.sidebar)
            VStack(alignment: .trailing, spacing: 4) {
                Spacer(minLength: 0)
                Capsule().fill(theme.fill).frame(width: 22, height: 4)
                RoundedRectangle(cornerRadius: 3).fill(theme.raised)
                    .overlay(
                        RoundedRectangle(cornerRadius: 3).strokeBorder(theme.line, lineWidth: 0.5)
                    )
                    .frame(height: 8)
            }
            .padding(5)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(theme.background)
        }
        .frame(width: Size.themePreview.width, height: Size.themePreview.height)
    }
}

// MARK: - General

private struct GeneralPage: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var model: AppModel

    var body: some View {
        SettingsSection(label: lang.localized("Appearance")) {
            ThemeTiles(choice: $model.themeChoice)
            SettingsRow(
                label: lang.localized("Language"),
                detail: lang.localized("Interface language (applies immediately)")
            ) {
                Select(
                    label: lang.localized("Language"), selection: $model.language,
                    options: AppLanguage.allCases.map {
                        SelectOption(value: $0, title: $0.displayName(in: lang))
                    })
            }
            SettingsRow(
                label: lang.localized("Usage limits"),
                detail: lang.localized(
                    "How much of Claude’s and Codex’s usage windows is left, below the list")
            ) {
                Switch(label: lang.localized("Usage limits"), isOn: $model.showsUsage)
            }
        }
        if model.localHub.available {
            ThisMacSection(model: model)
        }
        SettingsSection(label: lang.localized("Machines")) {
            ForEach(model.machines) { machine in
                SettingsRow(label: machine.name, detail: detail(of: machine)) {
                    HStack(spacing: Space.x8) {
                        if !machine.isLocal {
                            Button(lang.localized("Check")) { model.checking = machine }
                                .buttonStyle(.pill(height: Size.smallButton))
                                .help(
                                    lang.t(
                                        "Check how this Mac reaches “\(machine.name)” from here",
                                        "このMacから「\(machine.name)」への接続を確認"))
                        }
                        Button(lang.localized("Remove")) { model.removing = machine }
                            .buttonStyle(.pill(height: Size.smallButton))
                    }
                }
            }
            SettingsRow(
                label: lang.localized("Add a machine"),
                detail: lang.localized("With the pairing link that “mphd pair” prints on it")
            ) {
                Button(lang.localized("Add")) { model.pairing = .add }
                    .buttonStyle(.pill(height: Size.smallButton))
            }
        }
        UpdatesSection(updates: model.updates)
    }

    /// Where the machine is, and what is the matter with it if anything is.
    private func detail(of machine: HubSession) -> String {
        let place =
            machine.isLocal
            ? lang.localized("This Mac") : machine.address ?? lang.localized("No pairing link")
        switch machine.state {
        case .connected:
            return machine.control ? place : lang.t("\(place) · read-only", "\(place) · 読み取り専用")
        case .connecting, .retrying: return lang.t("\(place) · offline", "\(place) · オフライン")
        case .rejected, .linkMissing:
            return lang.t("\(place) · must be paired again", "\(place) · 再ペアリングが必要です")
        case .untrusted:
            return lang.t("\(place) · not the hub it was paired with", "\(place) · ペアリングしたハブと異なります")
        }
    }
}

// MARK: - Notifications

/// A switch per kind of notification, kept on this Mac only, and what to
/// do when macOS does not let the app notify.
private struct NotificationsPage: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var model: AppModel

    var body: some View {
        switch model.notificationPermission {
        case .notAsked:
            SettingsSection(label: lang.localized("This Mac")) {
                SettingsRow(
                    label: lang.localized("Miniphant may not notify you yet"),
                    detail: lang.t("macOS asks you once.", "macOSが一度だけ許可を求めます。")
                ) {
                    Button(lang.localized("Allow")) { model.askNotificationPermission() }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
        case .denied:
            SettingsSection(label: lang.localized("This Mac")) {
                SettingsRow(
                    label: lang.localized("Notifications are off for Miniphant"),
                    detail: lang.localized("Turn them on in System Settings, under Notifications.")
                ) {
                    Button(lang.localized("Open System Settings")) {
                        NSWorkspace.shared.open(Self.systemSettings)
                    }
                    .buttonStyle(.pill(height: Size.smallButton))
                }
            }
        case .allowed, nil:
            EmptyView()
        }
        SettingsSection(label: lang.localized("Tell me about")) {
            ForEach(NotificationKind.allCases, id: \.self) { kind in
                SettingsRow(label: lang.localized(kind.title), detail: lang.localized(kind.detail))
                {
                    Switch(
                        label: lang.localized(kind.title),
                        isOn: Binding(
                            get: { model.notified.contains(kind) },
                            set: { model.setNotifies(kind, $0) }))
                }
            }
        }
        DetailText(
            lang.localized("These switches are for this Mac; your other devices keep their own.")
        )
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
    @Environment(\.appLanguage) private var lang
    @Bindable var model: AppModel
    /// What the machine choice is for, e.g. "Voice calls with bots on".
    let label: String
    @ViewBuilder let content: (HubSession) -> Content

    var body: some View {
        if let machine {
            if model.machines.count > 1 {
                SettingsSection(label: lang.localized("Machine")) {
                    SettingsRow(label: label) {
                        Select(
                            label: lang.localized("Machine"),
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
            DetailText(lang.localized("No machines yet"))
                .padding(.horizontal, Space.x4)
        }
    }

    /// The machine asked for, else the one in front of the user, else the
    /// first this device may change things on.
    private var machine: HubSession? {
        model.settingsMachine.flatMap(model.machine(id:))
            ?? model.selectedMachine
            ?? model.machines.first(where: \.canChangeVoice)
            ?? model.machines.first
    }
}

// MARK: - Voice

/// The speech-to-speech model a machine's hub uses for voice calls.
private struct VoicePage: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var model: AppModel

    var body: some View {
        MachinePage(model: model, label: lang.localized("Voice calls with bots on")) { machine in
            VoiceForm(machine: machine, forCall: model.voiceForCall)
        }
    }
}

private struct VoiceForm: View {
    @Environment(\.appLanguage) private var lang
    let machine: HubSession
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
            SettingsSection(label: lang.localized("Speech-to-speech model")) {
                SettingsRow(label: lang.localized("Provider")) {
                    Select(
                        label: lang.localized("Provider"), selection: $engine,
                        options: providerOptions)
                }
                if let custom, engine == custom.engine {
                    // Set up by hand on the hub, with an address this page
                    // does not know; it is only shown.
                    SettingsRow(label: lang.localized("Model")) { DetailText(custom.model) }
                    SettingsRow(label: lang.localized("Voice")) { DetailText(custom.voice) }
                } else {
                    SettingsRow(label: lang.localized("Model")) {
                        TextBox(
                            label: lang.localized("Model"),
                            prompt: lang.localized("The provider's name for it"), text: $modelName
                        )
                        .frame(width: Size.settingsField)
                    }
                    SettingsRow(label: lang.localized("Voice")) {
                        TextBox(
                            label: lang.localized("Voice"),
                            prompt: lang.localized("The provider's name for it"), text: $voice
                        )
                        .frame(width: Size.settingsField)
                    }
                    if isReady == false {
                        SettingsRow(
                            label: lang.localized("API key"),
                            detail: lang.localized("Goes to the hub's vault, not kept on this Mac")
                        ) {
                            TextBox(label: lang.localized("API key"), text: $apiKey, secure: true)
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
                Button(lang.localized("Turn off")) { store(nil) }
                    .buttonStyle(.pill)
                    .help(lang.localized("Choose no voice model; calls cannot be placed then"))
                    .disabled(busy || loading || saved == nil)
                Button(lang.localized("Save")) { store(edited) }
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
                    ? lang.localized("This device is paired read-only")
                    : lang.t("“\(machine.name)” is not connected", "「\(machine.name)」は未接続です"))
        } else if forCall, saved == nil, !loading {
            Text(
                lang.localized(
                    "No voice model is chosen for this machine yet. Choose one to call its bots.")
            )
            .text(.body)
        }
        DetailText(
            lang.localized(
                "A voice call connects this Mac's microphone and speaker to a speech-to-speech model. The hub holds the connection to the provider and keeps its key."
            )
        )
        .fixedSize(horizontal: false, vertical: true)
        if let custom, engine == custom.engine {
            DetailText(
                lang.t(
                    "“\(custom.engine)” was set up in the hub's voice.toml. Choosing another provider here replaces it.",
                    "「\(custom.engine)」はハブのvoice.tomlで設定されています。別のプロバイダーを選ぶと上書きされます。")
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
                SelectOption(
                    value: custom.engine, title: custom.engine, header: lang.localized("Custom")))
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
            ? lang.t("\(engine) — needs an API key", "\(engine) — APIキーが必要です") : engine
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

/// This device's pairings, and the devices of the hub on this Mac. Other
/// hubs' devices are managed on their machines, with `mphd`.
private struct DevicesPage: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel

    var body: some View {
        SettingsSection(label: lang.localized("This Mac is paired with")) {
            ForEach(model.machines) { machine in
                SettingsRow(label: machine.name, detail: pairing(of: machine)) {
                    Button(lang.localized("Pair again")) { model.pairAgain(machine) }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
        }
        if model.localHub.canPair {
            HubDevicesSection(model: model)
        }
        DetailText(
            lang.localized(
                "The devices of a hub on another machine are managed there: “mphd pair <name>” prints a pairing link for a new device, “mphd devices” lists the paired ones with when each was last connected, “mphd rename <name> <new-name>” renames one, and “mphd revoke <name>” removes one."
            )
        )
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, Space.x4)
    }

    /// What this Mac may do on the machine, or why it can do nothing.
    private func pairing(of machine: HubSession) -> String {
        switch machine.state {
        case .connected:
            machine.control ? lang.localized("Can control") : lang.localized("Read-only")
        case .connecting, .retrying: lang.localized("Not connected")
        case .rejected: lang.localized("The hub no longer knows this device")
        case .linkMissing: lang.localized("The pairing link is missing from the Keychain")
        case .untrusted: lang.localized("Not the hub it was paired with")
        }
    }
}
