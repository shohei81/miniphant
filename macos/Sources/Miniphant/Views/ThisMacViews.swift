import AppKit
import DeviceRules
import HubSession
import MphantFFI
import SwiftUI

// MARK: - First run

/// What the pane shows while no machine is paired: the offer to run a hub
/// on this Mac, said in one sentence.
struct FirstRunView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        let hub = model.localHub
        VStack(spacing: Space.x16) {
            VStack(spacing: Space.x4) {
                Text(title)
                    .text(.header, .semibold)
                    .accessibilityAddTraits(.isHeader)
                Text(sentence)
                    .text(.body)
                    .foregroundStyle(theme.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: Space.x8) {
                Button(lang.localized("Add another machine")) { model.pairing = .add }
                    .buttonStyle(.pill)
                Button(action) { model.setUpThisMac() }
                    .buttonStyle(.pill(.primary))
                    .disabled(hub.busy)
            }
            // A line's room is kept, so what is said in it moves nothing.
            Group {
                if hub.busy {
                    LoadingLine(text: lang.localized("Starting the hub"))
                } else if let failure = hub.failure {
                    ErrorLine(message: failure)
                        .multilineTextAlignment(.center)
                }
            }
            .frame(minHeight: TextStyle.body.lineHeight)
        }
        .frame(maxWidth: Size.sheet)
        .padding(Space.x24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task { await hub.poll() }
    }

    private var title: String {
        switch model.localHub.state {
        case .absent: lang.localized("Run Miniphant on this Mac")
        case .foreign: lang.localized("A hub runs on this Mac")
        case .stopped, .starting, .running: lang.localized("A hub is set up on this Mac")
        }
    }

    private var sentence: String {
        switch model.localHub.state {
        case .absent:
            lang.localized(
                "Your bots and sessions live in a hub: a small program that keeps running in the background on this Mac and starts when you log in."
            )
        case .foreign(let address):
            lang.t(
                "It answers at \(address) and was started outside Miniphant. The app pairs with it and leaves it as it is.",
                "\(address) で応答しています。Miniphantの外で起動されたため、アプリは設定を変更せずにペアリングします。")
        case .stopped, .starting, .running:
            lang.localized("The app pairs with it, and starts it if it is stopped.")
        }
    }

    private var action: String {
        model.localHub.state == .absent
            ? lang.localized("Run the hub") : lang.localized("Pair with it")
    }
}

/// What the pane shows while nothing has been made yet: the two things to
/// do next.
struct NextStepsView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel

    var body: some View {
        SettingsGroup {
            SettingsRow(
                label: lang.localized("Import a bot"),
                detail: lang.localized("Connect an external bot or harness you chat with or call")
            ) {
                Button(lang.localized("Import bot")) { model.botSheet = .create }
                    .buttonStyle(.pill(height: Size.smallButton))
                    .disabled(model.machinesForNewBot.isEmpty)
            }
            if model.localHub.canPair {
                SettingsRow(
                    label: lang.localized("Pair a phone"),
                    detail: lang.localized("Shows a code for the Android app to scan")
                ) {
                    Button(lang.localized("Pair")) { model.pairingPhone = true }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
        }
        .frame(maxWidth: Size.sheet)
        .padding(Space.x24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

// MARK: - Settings › General

/// The hub on this Mac: whether it runs, whether it starts at login, where
/// it listens, and the way to take it off again.
struct ThisMacSection: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel

    var body: some View {
        let hub = model.localHub
        VStack(alignment: .leading, spacing: Space.x8) {
            SettingsSection(label: lang.localized("This Mac")) {
                switch hub.state {
                case .absent:
                    SettingsRow(
                        label: lang.localized("Hub"),
                        detail: lang.localized(
                            "Not set up. It keeps your bots and sessions, in the background")
                    ) {
                        HubButton(title: lang.localized("Set up"), hub: hub) {
                            model.setUpThisMac()
                        }
                    }
                case .foreign(let address):
                    SettingsRow(
                        label: lang.localized("Hub"),
                        detail: lang.t(
                            "Running at \(address), started outside Miniphant",
                            "\(address) で実行中（Miniphantの外で起動）")
                    ) {
                        if model.localConnection == nil {
                            HubButton(title: lang.localized("Pair"), hub: hub) {
                                model.setUpThisMac()
                            }
                        }
                    }
                case .stopped, .starting, .running:
                    SettingsRow(label: lang.localized("Hub"), detail: status) {
                        if hub.state == .stopped {
                            HubButton(title: lang.localized("Start"), hub: hub) { model.startHub() }
                        } else {
                            HubButton(title: lang.localized("Stop"), hub: hub) { model.stopHub() }
                        }
                    }
                    SettingsRow(
                        label: lang.localized("Start at login"),
                        detail: lang.localized(
                            "Bots and routines then work while Miniphant is closed")
                    ) {
                        Switch(
                            label: lang.localized("Start at login"),
                            isOn: Binding(
                                get: { hub.startsAtLogin },
                                set: { model.setHubStartsAtLogin($0) }))
                    }
                    SettingsRow(label: lang.localized("Address"), detail: addressDetail) {
                        Select(
                            label: lang.localized("Address"),
                            selection: Binding(
                                get: { hub.listen }, set: { model.setHubListen($0) }),
                            options: addresses)
                    }
                    SettingsRow(label: lang.localized("Relay"), detail: relayDetail) {
                        Button(lang.localized("Change")) { model.changingHubRelay = true }
                            .buttonStyle(.pill(height: Size.smallButton))
                    }
                    SettingsRow(
                        label: lang.localized("Uninstall hub"),
                        detail: lang.t(
                            "Bots and everything else in \(hub.homeName) stay",
                            "ボットを含む \(hub.homeName) の内容は残ります")
                    ) {
                        Button(lang.localized("Uninstall")) { model.uninstallingHub = true }
                            .buttonStyle(.pill(height: Size.smallButton))
                    }
                }
                SettingsRow(label: lang.localized("Command line"), detail: commandLineDetail) {
                    if hub.commandLine == nil {
                        Button(lang.localized("Install")) { model.installCommandLine() }
                            .buttonStyle(.pill(height: Size.smallButton))
                    } else {
                        Button(lang.localized("Remove")) { model.removeCommandLine() }
                            .buttonStyle(.pill(height: Size.smallButton))
                    }
                }
            }
            .disabled(hub.busy)
            if let failure = hub.failure {
                ErrorLine(message: failure)
                    .padding(.horizontal, Space.x4)
            }
        }
        // What launchd and the network say changes without the app.
        .task {
            while !Task.isCancelled {
                await hub.poll()
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    private var status: String {
        let hub = model.localHub
        switch hub.state {
        case .running: return lang.localized("Running")
        case .stopped: return lang.localized("Stopped")
        case .starting:
            return hub.busy
                ? lang.localized("Starting")
                : lang.t(
                    "Started, and not answering. Its log is \(hub.logName)",
                    "起動しましたが応答がありません。ログは \(hub.logName) にあります")
        case .absent, .foreign: return ""
        }
    }

    private var addresses: [SelectOption<String>] {
        let hub = model.localHub
        var options = [
            SelectOption(value: hub.loopbackListen, title: lang.localized("This Mac only"))
        ]
        if let tailscale = hub.tailscaleListen {
            options.append(SelectOption(value: tailscale, title: "Tailscale"))
        }
        if !options.contains(where: { $0.value == hub.listen }) {
            options.append(SelectOption(value: hub.listen, title: hub.listen))
        }
        return options
    }

    private var addressDetail: String {
        let hub = model.localHub
        if hub.listen == hub.loopbackListen {
            return lang.t(
                "\(hub.listen) · other devices cannot reach it", "\(hub.listen) · 他のデバイスからは接続できません")
        }
        if hub.listen == hub.tailscaleListen {
            return lang.t(
                "\(hub.listen) · your tailnet reaches it, while Tailscale is on",
                "\(hub.listen) · Tailscaleがオンの間はtailnetから接続できます")
        }
        return hub.listen
    }

    private var commandLineDetail: String {
        let hub = model.localHub
        guard let directory = hub.commandLineName else {
            return lang.t("mph and mphd, for the terminal", "ターミナル用のmphとmphd")
        }
        return hub.commandLineOnPath
            ? lang.t("mph and mphd are in \(directory)", "mphとmphdは \(directory) にあります")
            : lang.t(
                "mph and mphd are in \(directory), which your shell does not search yet",
                "mphとmphdは \(directory) にあります。シェルの検索パスに追加してください")
    }
}

/// The button of the hub's row, with the spinner of what it started in a
/// slot of its own beside it.
private struct HubButton: View {
    let title: String
    let hub: LocalHub
    let action: () -> Void

    var body: some View {
        HStack(spacing: Space.x8) {
            Spinner()
                .opacity(hub.busy ? 1 : 0)
                .accessibilityHidden(!hub.busy)
            Button(title, action: action)
                .buttonStyle(.pill(height: Size.smallButton))
        }
    }
}

/// Whether a newer version has been released, and whether the app asks.
struct UpdatesSection: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var updates: Updates

    var body: some View {
        SettingsSection(label: lang.localized("Updates")) {
            SettingsRow(label: "Miniphant \(updates.version)", detail: status) {
                HStack(spacing: Space.x8) {
                    Spinner()
                        .opacity(updates.state == .checking ? 1 : 0)
                        .accessibilityHidden(updates.state != .checking)
                    if case .available = updates.state {
                        Button(lang.localized("Download")) { updates.open() }
                            .buttonStyle(.pill(height: Size.smallButton))
                    } else {
                        Button(lang.localized("Check now")) {
                            Task { await updates.check() }
                        }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .disabled(updates.state == .checking)
                    }
                }
            }
            SettingsRow(
                label: lang.localized("Check automatically"),
                detail: lang.localized("Asks GitHub for the newest release once a day")
            ) {
                Switch(label: lang.localized("Check automatically"), isOn: $updates.automatic)
            }
        }
    }

    private var status: String {
        switch updates.state {
        case .unknown: lang.localized("Not checked yet")
        case .checking: lang.localized("Asking GitHub")
        case .current: lang.localized("This is the newest version")
        case .available(let version, _):
            lang.t(
                "Version \(version) is out, on its page at GitHub",
                "GitHubでバージョン \(version) が公開されました")
        case .failed: lang.localized("GitHub could not be asked")
        }
    }
}

// MARK: - Settings › Devices

/// The devices paired with the hub on this Mac, each with what it may do
/// and when it was last connected, to rename or revoke; and the way to pair
/// one more.
struct HubDevicesSection: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel

    var body: some View {
        let hub = model.localHub
        // A bot reaches the hub as a device of its own, which goes with
        // the bot.
        let devices = hub.devices.filter { !$0.isBot }
        // The times read "5 minutes ago" from now.
        TimelineView(.periodic(from: .now, by: 30)) { timeline in
            SettingsSection(label: lang.localized("Devices of the hub on this Mac")) {
                ForEach(devices) { device in
                    row(device, now: timeline.date)
                }
                SettingsRow(
                    label: devices.contains { $0.name != HubInstall.device }
                        ? lang.localized("Pair another phone") : lang.localized("Pair a phone"),
                    detail: lang.localized("Shows a code for the Android app to scan")
                ) {
                    Button(lang.localized("Pair")) { model.pairingPhone = true }
                        .buttonStyle(.pill(height: Size.smallButton))
                }
            }
        }
        // Again now and then: a device that connects meanwhile was seen.
        .task {
            while !Task.isCancelled {
                await hub.loadDevices()
                try? await Task.sleep(for: .seconds(30))
            }
        }
        if let failure = hub.failure {
            ErrorLine(message: failure)
                .padding(.horizontal, Space.x4)
        }
    }

    @ViewBuilder
    private func row(_ device: PairedDevice, now: Date) -> some View {
        let access = device.control ? lang.localized("Can control") : lang.localized("Read-only")
        // Without its own device the app could not reach the hub; removing
        // the machine is the way to let go of it.
        if device.name == HubInstall.device {
            SettingsRow(
                label: device.name, detail: lang.t("\(access) · This app", "\(access) · このアプリ"))
        } else {
            SettingsRow(
                label: device.name, detail: "\(access) · \(lastSeenText(device.lastSeen, now: now))"
            ) {
                HStack(spacing: Space.x8) {
                    Button(lang.localized("Rename")) { model.renamingDevice = device }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .accessibilityLabel(
                            lang.t("Rename “\(device.name)”", "「\(device.name)」の名前を変更"))
                    Button(lang.localized("Revoke")) { model.revoking = device }
                        .buttonStyle(.pill(height: Size.smallButton))
                        .accessibilityLabel(
                            lang.t("Revoke “\(device.name)”", "「\(device.name)」のペアリングを解除"))
                }
                .disabled(model.localHub.busy)
            }
        }
    }
}

/// Gives a device of the hub on this Mac another name. Its pairing link
/// keeps working; the name is what the hub and this list call it.
struct RenameDeviceSheet: View {
    let model: AppModel
    let device: PairedDevice

    @Environment(\.dismiss) private var dismiss
    @ViewState private var name = ""
    @FocusState private var focused: Bool

    var body: some View {
        let problem = deviceNameProblem(newName, taken: taken)
        SheetFrame(
            title: "Rename “\(device.name)”",
            message:
                "The device stays paired; only the name the hub and this list call it changes.",
            width: Size.dialog
        ) {
            Field(label: "Name") {
                TextBox(label: "Name", text: $name)
                    .focused($focused)
            }
            if let problem, newName != device.name, !newName.isEmpty {
                ErrorLine(message: problem)
            }
        } actions: {
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button("Rename") {
                model.rename(device, to: newName)
                dismiss()
            }
            .buttonStyle(.pill(.primary))
            .keyboardShortcut(.defaultAction)
            .disabled(problem != nil || newName == device.name)
        }
        .onAppear {
            name = device.name
            focused = true
        }
    }

    private var newName: String {
        name.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The names of the other devices.
    private var taken: Set<String> {
        Set(model.localHub.devices.map(\.name).filter { $0 != device.name })
    }
}

/// Pairs a phone with the hub on this Mac: a name, the address the phone
/// is to reach, then the code to scan.
struct PhoneSheet: View {
    let model: AppModel

    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    @ViewState private var name = "phone"
    @ViewState private var control = true
    /// The pairing link, once the hub has made it.
    @ViewState private var link: String?
    @ViewState private var busy = false
    @ViewState private var failure: String?

    var body: some View {
        let hub = model.localHub
        SheetFrame(
            title: "Pair a phone",
            message:
                "The Android app scans a code once and then talks to the hub on this Mac directly."
        ) {
            if let link {
                code(link)
            } else {
                form
            }
            if let failure = failure ?? hub.failure {
                ErrorLine(message: failure)
            }
        } actions: {
            if link == nil {
                Button("Cancel") { dismiss() }
                    .buttonStyle(.pill)
                    .keyboardShortcut(.cancelAction)
                Button("Show code", action: pair)
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
                    .disabled(
                        busy || hub.busy || hub.addressForDevices == nil || deviceName.isEmpty)
            } else {
                Button("Done") { dismiss() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
            }
        }
        // Tailscale may be switched on while the sheet is open.
        .task {
            await hub.loadDevices()
            name = freeName
            while !Task.isCancelled {
                await hub.poll()
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    @ViewBuilder
    private var form: some View {
        let hub = model.localHub
        VStack(alignment: .leading, spacing: Space.x12) {
            Field(label: "Name", note: "What the hub calls the device, here and when you revoke it")
            {
                TextBox(label: "Name", text: $name)
            }
            Field(label: "Access") {
                Select(
                    label: "Access", selection: $control,
                    options: [
                        SelectOption(value: true, title: "Can control"),
                        SelectOption(value: false, title: "Read-only"),
                    ], wide: true)
            }
            Field(label: "Address") {
                if let address = hub.addressForDevices {
                    Text(address)
                        .text(.body)
                        .textSelection(.enabled)
                    DetailText(
                        address == hub.tailscaleListen
                            ? "This Mac's Tailscale address. The phone reaches it while it is signed in to the same tailnet."
                            : "Where the phone reaches the hub. It has to be on a network that leads there."
                    )
                    .fixedSize(horizontal: false, vertical: true)
                } else {
                    unreachable
                }
            }
        }
    }

    /// Why a phone cannot reach the hub as it listens now, and what
    /// changes that.
    @ViewBuilder
    private var unreachable: some View {
        let hub = model.localHub
        let only = "The hub listens on \(hub.ownAddress), which only this Mac can reach."
        if hub.isInstalled, let tailscale = hub.tailscaleListen {
            Text(
                "\(only) This Mac is on Tailscale: the hub can listen on its address there, and a phone on your tailnet reaches it."
            )
            .text(.body)
            .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: Space.x8) {
                Button("Listen on \(tailscale)") { model.setHubListen(tailscale) }
                    .buttonStyle(.pill)
                    .disabled(hub.busy)
                Spinner()
                    .opacity(hub.busy ? 1 : 0)
                    .accessibilityHidden(!hub.busy)
            }
            .padding(.vertical, Space.x4)
            DetailText(
                "The hub starts again. While Tailscale is off nothing reaches it then, this Mac included; Settings › General changes it back."
            )
            .fixedSize(horizontal: false, vertical: true)
        } else if hub.isInstalled {
            Text(
                "\(only) Install Tailscale on this Mac and on the phone and sign in on both. This sheet then offers the address the phone can use."
            )
            .text(.body)
            .fixedSize(horizontal: false, vertical: true)
        } else {
            Text(
                "\(only) Start it with MPHANT_LISTEN set to an address the phone reaches\(hub.tailscale.map { ", such as this Mac's Tailscale address \($0)" } ?? ""), and open this sheet again."
            )
            .text(.body)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func code(_ link: String) -> some View {
        VStack(alignment: .leading, spacing: Space.x12) {
            QRCode(text: link)
                .frame(maxWidth: .infinity)
            Well(text: link)
            Button("Copy link") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(link, forType: .string)
            }
            .buttonStyle(.pill)
            Text(
                "This code pairs “\(deviceName)”, \(control ? "which can control sessions and bots" : "read-only: it can watch and read, not type"). Revoke it in Settings › Devices."
            )
            .text(.body)
            .fixedSize(horizontal: false, vertical: true)
            DetailText(
                "Scan the code in the Android app, or paste the link there. The link is a credential like an SSH key: whoever has it can use the hub on this Mac until you revoke “\(deviceName)”. It cannot be shown again."
            )
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var deviceName: String {
        name.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// "phone", or "phone-2" and so on when that name is taken.
    private var freeName: String {
        let taken = Set(model.localHub.devices.map(\.name))
        return (1...).lazy.map { $0 == 1 ? "phone" : "phone-\($0)" }.first { !taken.contains($0) }!
    }

    private func pair() {
        guard let address = model.localHub.addressForDevices else { return }
        busy = true
        failure = nil
        Task {
            do {
                link = try await model.localHub.pair(
                    device: deviceName, control: control, address: address)
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}

extension ThisMacSection {
    fileprivate var relayDetail: String {
        let hub = model.localHub
        guard let relay = hub.relay else {
            return lang.t(
                "Off. Devices reach this Mac at its address only", "オフ。このMacのアドレスに直接接続する必要があります")
        }
        return hub.relayRegistered
            ? lang.t(
                "\(relay), for devices that cannot reach this Mac's address",
                "\(relay)（このMacに直接接続できないデバイス用）")
            : lang.t("\(relay), not registered there yet", "\(relay)（未登録）")
    }
}

/// The relay the hub on this Mac uses for devices that cannot reach its
/// address. Devices paired with it are told when it changes.
struct HubRelaySheet: View {
    /// The relay Miniphant runs, once it is deployed; offered when the hub
    /// has none.
    static let hosted: String? = nil

    let model: AppModel
    @Environment(\.dismiss) private var dismiss
    @ViewState private var host = ""
    @ViewState private var failure: String?
    @FocusState private var focused: Bool

    var body: some View {
        SheetFrame(
            title: "Relay",
            message:
                "A relay joins this Mac and a device that cannot reach its address, and carries only what they encrypt for each other. Use one you deployed (relay/README.md) that lists this hub. Devices paired with this Mac are told when it changes.",
            width: Size.dialog
        ) {
            Field(label: "Relay host") {
                TextBox(
                    label: "Relay host", prompt: "miniphant-relay.your-subdomain.workers.dev",
                    text: $host
                )
                .focused($focused)
            }
            if let failure { ErrorLine(message: failure) }
        } actions: {
            if model.localHub.relay != nil {
                Button("Turn off") { save(nil) }
                    .buttonStyle(.pill)
            }
            Spacer()
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button("Use") { save(host) }
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(host.trimmingCharacters(in: .whitespaces).isEmpty)
        }
        .onAppear {
            host = model.localHub.relay ?? Self.hosted ?? ""
            focused = true
        }
    }

    private func save(_ typed: String?) {
        var chosen: String?
        if let typed {
            guard let clean = relayHost(text: typed) else {
                failure = "“\(typed)” is not a relay host."
                return
            }
            chosen = clean
        }
        model.setHubRelay(chosen)
        dismiss()
    }
}
