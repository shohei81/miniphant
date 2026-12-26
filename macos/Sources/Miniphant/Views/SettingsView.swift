import AppKit
import DeviceRules
import HubSession
import MphantFFI
import NotificationRules
import SwiftUI

/// The app's settings: a sheet over the window, on a scrim, with the pages
/// at the left and the chosen page at the right. The arrow keys or `j` and
/// `k` move between the pages, `<C-d>` and `<C-u>` through a page, Tab from
/// one control to the next. The close button, Esc and Cmd-W close it; what
/// was on show under it stays as it was, and the settings open again on the
/// page they were left on.
struct SettingsView: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var model: AppModel
    @Environment(\.theme) private var theme
    @FocusState private var listFocused: Bool
    @ViewState private var scroller = Scroller()

    var body: some View {
        let page = model.settings ?? .general
        let shape = RoundedRectangle(cornerRadius: Radius.panel)
        ZStack {
            Scrim {}
            HStack(alignment: .top, spacing: 0) {
                VStack(spacing: 0) {
                    ForEach(AppModel.SettingsPage.allCases) { item in
                        NavRow(
                            icon: item.icon, title: item.title(in: lang), selected: item == page
                        ) {
                            model.settings = item
                        }
                        .focusable(false)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, Space.x10)
                .padding(.vertical, Space.x16)
                .frame(width: Size.settingsList)
                .focusable()
                .focusEffectDisabled()
                .focused($listFocused)
                .onMoveCommand { move($0 == .down ? 1 : $0 == .up ? -1 : 0) }
                .onKeyPress(phases: [.down, .repeat], action: press)
                Line(vertical: true)
                VStack(alignment: .leading, spacing: 0) {
                    HStack {
                        Text(page.title(in: lang))
                            .text(.title, .semibold)
                            .accessibilityAddTraits(.isHeader)
                        Spacer(minLength: 0)
                        Button {
                            model.settings = nil
                        } label: {
                            Icon(.x, size: Size.largeIcon)
                        }
                        .buttonStyle(IconButtonStyle(on: false))
                        .help(lang.t("Close settings", "設定を閉じる"))
                        .accessibilityLabel(lang.t("Close settings", "設定を閉じる"))
                        .keyboardShortcut(.cancelAction)
                        .padding(.trailing, -Space.x8)
                    }
                    .padding(.horizontal, Space.x24)
                    .padding(.top, Space.x18)
                    .padding(.bottom, Space.x10)
                    ScrollView {
                        VStack(alignment: .leading, spacing: Space.x24) {
                            switch page {
                            case .general: GeneralPage(model: model)
                            case .keys: KeysPage(desk: model.desk)
                            case .notifications: NotificationsPage(model: model)
                            case .machines: MachinesPage(model: model)
                            case .devices: DevicesPage(model: model)
                            case .relay: RelayPage(model: model)
                            case .about: AboutPage(updates: model.updates)
                            }
                        }
                        .padding(.horizontal, Space.x24)
                        .padding(.top, Space.x12)
                        .padding(.bottom, Space.x24)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .overlayScrollers()
                        .background(ScrollerProbe(scroller: scroller))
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
            .accessibilityLabel(lang.t("Settings", "設定"))
        }
        // Cmd-W closes the settings rather than the window. A shortcut in
        // the window comes before the menu's.
        .background {
            Button(lang.t("Close settings", "設定を閉じる")) { model.settings = nil }
                .keyboardShortcut("w")
                .opacity(0)
                .accessibilityHidden(true)
        }
        // Whatever had the keyboard under the settings lets go of it.
        .onAppear {
            NSApp.keyWindow?.makeFirstResponder(nil)
            listFocused = true
        }
    }

    /// Goes to the page `offset` further down the list.
    private func move(_ offset: Int) {
        let pages = AppModel.SettingsPage.allCases
        guard offset != 0, let page = model.settings, let index = pages.firstIndex(of: page)
        else { return }
        model.settings = pages[min(max(index + offset, 0), pages.count - 1)]
    }

    /// What moves through a text elsewhere moves through the pages here.
    private func press(_ press: KeyPress) -> KeyPress.Result {
        let control = press.modifiers.contains(.control)
        switch (LatinKeys.shared.text(of: NSApp.currentEvent) ?? press.characters, press.key) {
        case ("j", _) where !control: move(1)
        case ("k", _) where !control: move(-1)
        case ("d", _) where control, (_, .pageDown), (_, .space): scroller.scroll(by: scroller.half)
        case ("u", _) where control, (_, .pageUp): scroller.scroll(by: -scroller.half)
        default: return .ignored
        }
        return .handled
    }
}

/// Automatic, Light and Dark as tiles: letters on the ground of each.
private struct ThemeTiles: View {
    @Binding var choice: ThemeChoice

    var body: some View {
        HStack(spacing: Space.x8) {
            ForEach(ThemeChoice.allCases) { item in
                ThemeTile(item: item, selected: choice == item) { choice = item }
            }
        }
    }
}

private struct ThemeTile: View {
    @Environment(\.appLanguage) private var lang
    let item: ThemeChoice
    let selected: Bool
    let action: () -> Void
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Space.x12)
        Button(action: action) {
            VStack(spacing: Space.x6) {
                ZStack {
                    ground
                    Text("Aa")
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(letters)
                }
                .frame(height: Size.themeTile)
                .clipShape(shape)
                .overlay(
                    shape.strokeBorder(
                        selected ? theme.accent : theme.line,
                        lineWidth: selected ? 2 : Size.cardLine))
                Text(item.label(in: lang))
                    .text(.body, selected ? .medium : .regular)
                    .foregroundStyle(selected ? theme.ink : theme.secondary)
            }
            .frame(maxWidth: .infinity)
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .opacity(isEnabled ? 1 : Strength.dimmed)
        .accessibilityLabel(item.label(in: lang))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private var letters: Color {
        switch item {
        case .system: theme.accent
        case .light: Theme.light.ink
        case .dark: Theme.dark.ink
        }
    }

    /// Automatic is light, and dark beyond a slanted edge.
    @ViewBuilder private var ground: some View {
        switch item {
        case .light: Theme.light.background
        case .dark: Theme.dark.background
        case .system:
            Theme.light.background.overlay {
                GeometryReader { area in
                    let (width, height) = (area.size.width, area.size.height)
                    Path { path in
                        path.move(to: CGPoint(x: width / 2 + height * 0.23, y: 0))
                        path.addLine(to: CGPoint(x: width, y: 0))
                        path.addLine(to: CGPoint(x: width, y: height))
                        path.addLine(to: CGPoint(x: width / 2 - height * 0.23, y: height))
                    }
                    .fill(Theme.dark.background)
                }
            }
        }
    }
}

// MARK: - General

private struct GeneralPage: View {
    @Environment(\.appLanguage) private var lang
    @Bindable var model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x8) {
            DetailText(lang.t("Theme", "テーマ"), style: .label)
                .accessibilityAddTraits(.isHeader)
            ThemeTiles(choice: $model.themeChoice)
                .disabled(model.desk.options.theme != .system)
        }
        SettingsSection(label: lang.t("Colours and language", "配色と言語")) {
            SettingsRow(icon: .palette, label: lang.t("Colours", "配色"), detail: colours) {
                Button(lang.t("Change", "変更")) { model.desk.openConfig() }
                    .buttonStyle(.pill)
                    .help(lang.t("In the configuration file", "設定ファイルで変更"))
            }
            SettingsRow(icon: .languages, label: lang.t("Language", "言語")) {
                Select(
                    label: lang.t("Language", "言語"), selection: $model.language,
                    options: AppLanguage.allCases.map {
                        SelectOption(value: $0, title: $0.displayName(in: lang))
                    })
            }
            SettingsRow(
                icon: .gauge, label: lang.t("Usage limits", "利用上限"),
                detail: lang.t(
                    "What Claude and Codex have left, below the sessions",
                    "ClaudeとCodexの残量をセッションの下に表示")
            ) {
                Switch(label: lang.t("Usage limits", "利用上限"), isOn: $model.showsUsage)
            }
        }
        ConfigSection(
            desk: model.desk, label: lang.t("Keys, agents and sounds", "キー、エージェント、通知音"))
    }

    /// Where the colours come from, and what in the configuration file has
    /// a say in it.
    private var colours: String {
        let colours =
            Look.shared.themed
            ? lang.t("Those of your Ghostty theme", "Ghosttyのテーマの配色")
            : lang.t("Miniphant's own", "Miniphantの配色")
        guard model.desk.options.theme != .system else { return colours }
        return colours + " · "
            + lang.t(
                "light or dark is set in the configuration file", "ライトとダークは設定ファイルで指定されています")
    }
}

/// The configuration file: where it is, and what is wrong in it.
private struct ConfigSection: View {
    let desk: DeskModel
    let label: String
    @Environment(\.appLanguage) private var lang

    var body: some View {
        SettingsSection(label: lang.t("Configuration file", "設定ファイル")) {
            SettingsRow(icon: .fileText, label: label, detail: desk.config.name, isPath: true) {
                Button(lang.t("Open", "開く")) { desk.openConfig() }
                    .buttonStyle(.pill)
            }
            ForEach(desk.configProblems, id: \.self) { problem in
                ErrorLine(message: problem, style: .detail)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Space.x16)
                    .padding(.vertical, Space.x8)
            }
        }
    }
}

// MARK: - Keys

/// Every command with its keys, as the desk has them now. They are changed in
/// the configuration file, which this page opens.
private struct KeysPage: View {
    let desk: DeskModel
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        ConfigSection(
            desk: desk, label: lang.t("Your own keys", "キーの変更"))
        SettingsSection(label: lang.t("Commands", "コマンド")) {
            LazyVStack(spacing: 0) {
                ForEach(desk.commands, id: \.name) { command in
                    HStack(spacing: Space.x12) {
                        Icon(command.icon ?? "").foregroundStyle(theme.secondary)
                        VStack(alignment: .leading, spacing: 0) {
                            Text(command.title).text(.body)
                            Text(command.name)
                                .mono()
                                .foregroundStyle(theme.tertiary)
                                .textSelection(.enabled)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        HStack(spacing: Space.x6) {
                            ForEach(command.shown, id: \.self) { KeyLabel(keys: $0) }
                        }
                    }
                    .padding(.horizontal, Space.x16)
                    .padding(.vertical, Space.x6)
                    .accessibilityElement(children: .combine)
                    if command.name != desk.commands.last?.name {
                        Line().padding(.leading, Space.x16)
                    }
                }
            }
        }
    }
}

// MARK: - Machines

/// The machines the app has, each with how it is reached, and the hub on
/// this Mac.
private struct MachinesPage: View {
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @Bindable var model: AppModel

    var body: some View {
        SettingsSection(label: lang.t("Your machines", "登録したマシン")) {
            // Since when one is silent is said relative to today.
            ForEach(model.machines) { machine in
                TimelineView(.everyMinute) { _ in row(machine) }
            }
            ActRow(
                title: lang.t("Add a machine", "マシンを追加"), desk: model.desk, command: "machine.add"
            ) { model.settings = nil }
        }
        if model.localHub.available || model.localConnection != nil {
            ThisMacSection(model: model)
        }
    }

    private func row(_ machine: HubSession) -> some View {
        SettingsRow(
            icon: model.isThisMac(machine) ? .laptop : .server, label: machine.name,
            detail: model.trouble(of: machine, in: lang) ?? sessions(of: machine)
        ) {
            HStack(spacing: Space.x12) {
                if model.isSilent(machine) {
                    Button(lang.t("Check", "確認")) { model.checking = machine }
                        .buttonStyle(.pill)
                } else {
                    MachineRemedy(model: model, machine: machine)
                }
                if let route = route(of: machine) {
                    Text(route)
                        .text(.body)
                        .foregroundStyle(theme.secondary)
                        .fixedSize()
                }
                MoreMenu(
                    label: lang.t("More for “\(machine.name)”", "「\(machine.name)」の操作")
                ) {
                    MachineActions(model: model, machine: machine)
                }
            }
        }
    }

    private func sessions(of machine: HubSession) -> String {
        guard machine.state == .connected else { return lang.t("Connecting…", "接続中…") }
        let count = machine.sessions.count
        let sessions = lang.t(
            count == 1 ? "1 session" : "\(count) sessions", "\(count)セッション")
        return machine.control ? sessions : sessions + lang.t(" · only watches", " · 表示のみ")
    }

    private func route(of machine: HubSession) -> String? {
        if model.isThisMac(machine) { return lang.t("This Mac", "このMac") }
        if model.host(of: machine) != nil { return "SSH" }
        return machine.route?.name(in: lang)
    }
}

extension Route {
    func name(in lang: AppLanguage.ResolvedLanguage) -> String {
        switch self {
        case .local: lang.t("This Mac", "このMac")
        case .peer(let relayed):
            relayed ? lang.t("Through a relay", "中継経由") : lang.t("Direct", "直接")
        case .ssh: "SSH"
        }
    }
}

/// The last row of a list: adds one more, as its keys do.
private struct ActRow: View {
    let title: String
    let desk: DeskModel
    let command: String
    /// What it needs out of the way first.
    let before: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        Button {
            before()
            desk.run(command)
        } label: {
            HStack(spacing: Space.x12) {
                Icon(.plus)
                Text(title)
                    .font(TextStyle.name.font())
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let keys = desk.commands.first(where: { $0.name == command })?.shown.first {
                    KeyLabel(keys: keys)
                }
            }
            .foregroundStyle(theme.accent)
            .padding(.horizontal, Space.x16)
            .frame(minHeight: Size.settingsRow)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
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
            SettingsSection(label: lang.t("This Mac", "このMac")) {
                SettingsRow(
                    icon: .bell,
                    label: lang.t("Miniphant may not notify you yet", "Miniphantの通知はまだ許可されていません"),
                    detail: lang.t("macOS asks you once.", "macOSが一度だけ許可を求めます。")
                ) {
                    Button(lang.t("Allow", "許可")) { model.askNotificationPermission() }
                        .buttonStyle(.pill)
                }
            }
        case .denied:
            SettingsSection(label: lang.t("This Mac", "このMac")) {
                SettingsRow(
                    icon: .bellOff,
                    label: lang.t("Notifications are off for Miniphant", "Miniphantの通知はオフです"),
                    detail: lang.t(
                        "Turn them on in System Settings, under Notifications.",
                        "システム設定の「通知」でオンにしてください。")
                ) {
                    Button(lang.t("Open System Settings", "システム設定を開く")) {
                        NSWorkspace.shared.open(Self.systemSettings)
                    }
                    .buttonStyle(.pill)
                }
            }
        case .allowed, nil:
            EmptyView()
        }
        SettingsSection(label: lang.t("Tell me about", "通知する項目")) {
            ForEach(NotificationKind.allCases, id: \.self) { kind in
                SettingsRow(
                    icon: kind.icon, label: kind.title(in: lang), detail: kind.detail(in: lang)
                ) {
                    Switch(
                        label: kind.title(in: lang),
                        isOn: Binding(
                            get: { model.notified.contains(kind) },
                            set: { model.setNotifies(kind, $0) }))
                }
            }
        }
        DetailText(
            lang.t(
                "These switches are for this Mac; your other devices keep their own.",
                "この設定はこのMacのみに適用されます。他のデバイスの設定は変わりません。")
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

// MARK: - Devices

/// What may reach the user's machines, one list for all of them.
private struct DevicesPage: View {
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    let model: AppModel

    var body: some View {
        // The times read "5 minutes ago" from now.
        TimelineView(.periodic(from: .now, by: 30)) { timeline in
            SettingsSection(
                label: lang.t("What may reach your machines", "マシンに接続できるデバイス")
            ) {
                ForEach(model.pairedDevices) { row($0, now: timeline.date) }
                ActRow(
                    title: lang.t("Add a phone or computer", "スマートフォンやパソコンを追加"),
                    desk: model.desk, command: "device.add"
                ) { model.settings = nil }
            }
        }
        // Again now and then: a device that connects meanwhile was seen.
        .task {
            while !Task.isCancelled {
                await model.refreshDevices()
                try? await Task.sleep(for: .seconds(30))
            }
        }
    }

    private func row(_ device: PairedDevice, now: Date) -> some View {
        SettingsRow(
            icon: device.kind.icon, label: device.name,
            detail: device.reach(japanese: lang == .ja)
        ) {
            HStack(spacing: Space.x12) {
                Text(device.presence(now: now, japanese: lang == .ja))
                    .text(.body)
                    .foregroundStyle(theme.secondary)
                    .fixedSize()
                MoreMenu(label: lang.t("More for “\(device.name)”", "「\(device.name)」の操作")) {
                    MenuButton(.pencil, lang.t("Rename", "名前を変更")) {
                        model.renamingDevice = device
                    }
                    Divider()
                    ForEach(device.machines, id: \.id) { machine in
                        MenuButton(
                            .trash, lang.t("Remove from \(machine.name)", "\(machine.name)から削除")
                        ) {
                            model.revoking = .init(device: device, machines: [machine])
                        }
                    }
                    if device.machines.count > 1 {
                        MenuButton(.trash, lang.t("Remove everywhere", "すべてのマシンから削除")) {
                            model.revoking = .init(device: device, machines: device.machines)
                        }
                    }
                }
            }
        }
    }
}

// MARK: - Relay

/// What helps devices that cannot reach this Mac directly: everyone's relay,
/// one of the user's own, or nothing.
private struct RelayPage: View {
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    let model: AppModel
    /// The user chose a relay of their own and has not named it yet.
    @ViewState private var naming = false
    @FocusState private var typing: Bool
    @ViewState private var url = ""
    @ViewState private var token = ""

    var body: some View {
        let hub = model.localHub
        Text(
            lang.t(
                "Devices connect directly where they can. Where they cannot, from another network for example, a relay passes their data along. It is encrypted: no relay can read it.",
                "デバイスは、できるかぎり直接つながります。別のネットワークなどで直接つながらないときは、中継サーバーがデータを受け渡します。暗号化されているため、中継サーバーは中身を読めません。"
            )
        )
        .text(.name)
        .foregroundStyle(theme.secondary)
        .fixedSize(horizontal: false, vertical: true)
        .padding(.top, -Space.x12)
        // Again now and then: the hub may only be getting there.
        .task {
            while !Task.isCancelled {
                await hub.loadRelay()
                try? await Task.sleep(for: .seconds(3))
            }
        }
        if let relay = hub.relay {
            VStack(alignment: .leading, spacing: Space.x8) {
                SettingsSection(
                    label: lang.t(
                        "Relay of \(model.localConnection?.name ?? HubInstall.thisMac)",
                        "\(model.localConnection?.name ?? HubInstall.thisMac)の中継")
                ) {
                    choice(
                        lang.t("Public", "公開の中継"),
                        lang.t(
                            "Free, run by n0. It sees the addresses of your devices, when they talk and how much, never what.",
                            "無料。n0が運営しています。デバイスのアドレスと、通信の時刻と量は見えますが、中身は見えません。"),
                        on: relay.choice == .everyones && !naming
                    ) { model.setHubRelay(.everyones) }
                    VStack(alignment: .leading, spacing: 0) {
                        choice(
                            lang.t("My own", "自分の中継"),
                            lang.t(
                                "Only this one is used, and no public service is asked for the way",
                                "この中継だけを使い、公開サービスには問い合わせません"),
                            on: isOwn(relay)
                        ) {
                            naming = true
                        }
                        if isOwn(relay) { fields(relay) }
                    }
                    choice(
                        lang.t("Off", "使わない"),
                        lang.t(
                            "Only direct ways. From some networks your devices will not reach this Mac.",
                            "直接の接続だけを使います。ネットワークによっては、このMacにつながりません。"),
                        on: relay.choice == .off && !naming
                    ) { model.setHubRelay(.off) }
                }
                .disabled(hub.busy)
                if let failure = hub.failure {
                    ErrorLine(message: failure).padding(.horizontal, Space.x4)
                }
            }
        } else if !hub.canPair {
            DetailText(
                lang.t(
                    "There is no hub on this Mac. Set one up under Machines.",
                    "このMacにはハブがありません。「マシン」で設定できます。"))
        }
    }

    private func isOwn(_ relay: LocalHub.Relay) -> Bool {
        if case .own = relay.choice { return true }
        return naming
    }

    private func choice(
        _ title: String, _ detail: String, on: Bool, choose: @escaping () -> Void
    ) -> some View {
        Button {
            guard !on else { return }
            naming = false
            choose()
        } label: {
            HStack(spacing: Space.x12) {
                Circle()
                    .strokeBorder(on ? theme.accent : theme.tertiary, lineWidth: on ? 5 : 1.5)
                    .frame(width: Size.icon, height: Size.icon)
                VStack(alignment: .leading, spacing: 0) {
                    Text(title).font(TextStyle.name.font()).frame(minHeight: 20)
                    DetailText(detail)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, Space.x16)
            .padding(.vertical, Space.x8)
            .frame(minHeight: Size.settingsRow)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
    }

    private func fields(_ relay: LocalHub.Relay) -> some View {
        let typed = relayUrl(text: url)
        let known: String? = if case .own(let url) = relay.choice { url } else { nil }
        return VStack(alignment: .leading, spacing: Space.x8) {
            HStack(spacing: Space.x8) {
                TextBox(
                    label: lang.t("Address of the relay", "中継のアドレス"),
                    prompt: "https://relay.example.net", text: $url
                )
                .focused($typing)
                TextBox(
                    label: lang.t("Token, if it has one", "トークン（あれば）"),
                    prompt: relay.token && url == known
                        ? "••••••••" : lang.t("Token, if it has one", "トークン（あれば）"),
                    text: $token, secure: true
                )
                .frame(width: 150)
                Button(lang.t("Use", "使用")) { use(typed) }
                    .buttonStyle(.pill)
                    .disabled(typed == nil || typed == known && token.isEmpty)
            }
            .onSubmit { use(typed) }
            if !url.isEmpty, typed == nil {
                ErrorLine(
                    message: lang.t("This is no address of a relay", "中継のアドレスではありません"),
                    style: .detail)
            } else if !naming, let state = state(of: relay) {
                DetailText(state).fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.leading, Space.x16 + Size.icon + Space.x12)
        .padding(.trailing, Space.x16)
        .padding(.bottom, Space.x12)
        .onAppear {
            if let known { url = known }
            typing = naming
        }
    }

    private func use(_ url: String?) {
        guard let url else { return }
        model.setHubRelay(.own(url: url), token: token)
        self.url = url
        token = ""
        naming = false
    }

    /// Whether the hub is there; with the relay's own words when it does not
    /// let the hub in.
    private func state(of relay: LocalHub.Relay) -> String? {
        if let problem = relay.problem {
            let refused = "the relay does not let this machine in: "
            guard problem.hasPrefix(refused) else {
                return lang.t("The relay does not answer.", "中継が応答しません。")
            }
            let why = problem.dropFirst(refused.count)
            return lang.t(
                "The relay does not let this Mac in: \(why)", "中継がこのMacの接続を拒否しました: \(why)")
        }
        return switch relay.connected {
        case true?: lang.t("Connected", "接続中")
        case false?: lang.t("Connecting…", "接続中…")
        case nil: nil
        }
    }
}

// MARK: - About

/// Which version this is, and what it is made of.
private struct AboutPage: View {
    let updates: Updates
    @Environment(\.appLanguage) private var lang

    var body: some View {
        UpdatesSection(updates: updates)
        SettingsSection(label: "Miniphant") {
            SettingsRow(
                icon: .scale, label: lang.t("Licences", "ライセンス"),
                detail: lang.t("Of the software in this app", "このアプリに含まれるソフトウェア")
            ) {
                Button(lang.t("Show", "表示")) {
                    if let notices = Bundle.main.url(
                        forResource: "THIRD_PARTY_NOTICES", withExtension: "txt")
                    {
                        NSWorkspace.shared.open(notices)
                    }
                }
                .buttonStyle(.pill)
            }
            SettingsRow(
                icon: .code, label: lang.t("Source", "ソースコード"),
                detail: Updates.repository.absoluteString
            ) {
                Button(lang.t("Open", "開く")) { NSWorkspace.shared.open(Updates.repository) }
                    .buttonStyle(.pill)
            }
        }
    }
}

extension NotificationKind {
    var icon: Glyph {
        switch self {
        case .waiting: .question
        case .finished: .circleCheck
        case .notices: .bellRing
        }
    }

    func title(in lang: AppLanguage.ResolvedLanguage) -> String {
        switch self {
        case .waiting: lang.t("Sessions waiting for you", "回答待ちのセッション")
        case .finished: lang.t("Sessions that finished", "完了したセッション")
        case .notices: lang.t("Notices", "お知らせ")
        }
    }

    func detail(in lang: AppLanguage.ResolvedLanguage) -> String {
        switch self {
        case .waiting: lang.t("An agent needs your answer.", "エージェントが回答を待っています。")
        case .finished: lang.t("An agent finished its work.", "エージェントが作業を終えました。")
        case .notices:
            lang.t(
                "Something an agent or a device wants you to see now.",
                "エージェントやほかのデバイスが今すぐ伝えたいことです。")
        }
    }
}
