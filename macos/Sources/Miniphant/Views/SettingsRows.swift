import AppKit
import DeviceRules
import HubSession
import MphantFFI
import NotificationRules
import Observation
import UniformTypeIdentifiers

/// The settings of the configuration file as rows: what the desk tells of them,
/// and writing them.
@MainActor
struct FileRows {
    let model: AppModel
    private var desk: DeskModel { model.desk }
    private var lang: AppLanguage.ResolvedLanguage { model.language.resolved }

    func page(_ page: AppModel.SettingsPage) -> [RowSection] {
        (desk.settings.pages.first { $0.id == page.rawValue }?.groups ?? []).map { group in
            RowSection(id: "file.\(group.title)", title: group.title, rows: group.rows.map(row))
        }
    }

    func setting(_ key: String) -> DeskSetting? {
        desk.settings.pages.lazy.flatMap(\.groups).flatMap(\.rows).first { $0.key == key }
    }

    func row(_ key: String) -> PageRow? { setting(key).map(row) }

    private func row(_ setting: DeskSetting) -> PageRow {
        let key = setting.key
        var row = PageRow(
            id: key, icon: setting.icon, title: setting.title,
            detail: setting.problem ?? setting.detail,
            failed: setting.problem != nil, off: desk.settings.broken != nil,
            mayReset: true)
        if setting.set { row.reset = { desk.resetSetting(key) } }
        switch setting.kind {
        case .switch:
            row.control = .toggle(setting.value == .bool(true)) { desk.set(key, .bool($0)) }
        case .choice(let choices):
            let value = text(setting.value) ?? ""
            row.control = .choice(
                value, among: choices.map { RowChoice(value: $0.value, title: $0.title) }
            ) { desk.set(key, .text($0)) }
        case .slider(let least, let most, let step):
            row.control = .slider(number(setting, least, most, step)) { desk.set(key, .number($0)) }
        case .number(let least, let most, let step):
            row.control = .stepper(number(setting, least, most, step)) {
                desk.set(key, .number($0))
            }
        case .font:
            row.control = .list(
                shown: setting.shown,
                RowList(
                    items: MonoFonts.families.map { .init(value: $0, title: $0) },
                    chosen: text(setting.value)
                ) { desk.set(key, .text($0)) })
        case .theme(let choices):
            row.control = .list(
                shown: setting.shown,
                RowList(
                    items: choices.map(theme),
                    chosen: text(setting.value),
                    preview: { desk.preview(key, $0.map { .text($0) }) }
                ) { desk.set(key, .text($0)) })
        case .key:
            row.control = .key(setting.shown) { desk.set(key, .text(writtenKey(key: $0))) }
        case .sound:
            row.detail = setting.problem ?? setting.shown
            if let path = text(setting.value) { row.play = { play(path) } }
            row.control = .button(lang.t("Choose…", "選択…")) { chooseSound(for: key) }
        }
        return row
    }

    private func text(_ value: DeskSettingValue) -> String? {
        if case .text(let text) = value { text } else { nil }
    }

    private func number(
        _ setting: DeskSetting, _ least: Double, _ most: Double, _ step: Double
    ) -> RowNumber {
        var value = least
        if case .number(let now) = setting.value { value = now }
        return RowNumber(
            value: value, least: least, most: most, step: step, shown: setting.shown)
    }

    private func theme(_ choice: DeskThemeChoice) -> RowList.Item {
        let dark = Look.shared.theme.isDark
        let only =
            choice.light == nil
            ? lang.t("Dark only", "ダークのみ")
            : choice.dark == nil ? lang.t("Light only", "ライトのみ") : ""
        return .init(
            value: choice.value, title: choice.name,
            swatch: (dark ? choice.dark ?? choice.light : choice.light ?? choice.dark),
            detail: only, parted: choice.apart)
    }

    private func play(_ path: String) {
        SoundCheck.play(URL(fileURLWithPath: (path as NSString).expandingTildeInPath))
    }

    private func chooseSound(for key: String) {
        guard let window = MiniphantApp.window else { return }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.audio]
        panel.prompt = lang.t("Choose", "選択")
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let url = panel.url else { return }
            desk.set(key, .text((url.path as NSString).abbreviatingWithTildeInPath))
        }
    }
}

/// Plays a sound that was chosen, kept until the next one.
@MainActor
private enum SoundCheck {
    private static var playing: NSSound?

    static func play(_ file: URL) {
        playing?.stop()
        playing = NSSound(contentsOf: file, byReference: true)
        if playing?.play() != true { NSSound.beep() }
    }
}

/// The families of the system a terminal can use.
@MainActor
private enum MonoFonts {
    static let families: [String] = {
        let manager = NSFontManager.shared
        return manager.availableFontFamilies.filter { family in
            !family.hasPrefix(".")
                && manager.availableMembers(ofFontFamily: family)?.contains { member in
                    guard member.count > 3, let traits = member[3] as? NSNumber else {
                        return false
                    }
                    return NSFontTraitMask(rawValue: traits.uintValue)
                        .contains(.fixedPitchFontMask)
                } == true
        }
    }()
}

/// The rows of the settings page on show.
@MainActor
struct SettingsRows {
    /// The row that leads to how this Mac is reached.
    static let reach = "reach"
    /// The row that brings what is ticked.
    static let takeImport = "import.take"

    private let model: AppModel
    private var desk: DeskModel { model.desk }
    private var lang: AppLanguage.ResolvedLanguage { model.language.resolved }
    private var file: FileRows { FileRows(model: model) }

    init(_ model: AppModel) { self.model = model }

    var sections: [RowSection] {
        switch model.settingsDetail {
        case .importing?: return importing
        case .reach?: return reach
        case .device(let id)?:
            // It may be gone since.
            return model.devices.first { $0.id == id }.map(device) ?? []
        case nil: break
        }
        switch model.settings {
        case .general?: return general
        case .agents?: return agents + file.page(.agents)
        case .appearance?: return appearance
        case .keys?: return keys
        case .notifications?: return notifications
        case .devices?: return devices
        case .permissions?: return permissions
        case .about?: return about
        case nil: return []
        }
    }

    // MARK: - General, keys, look

    private var general: [RowSection] {
        let languages = AppLanguage.allCases.map {
            RowList.Item(value: $0.rawValue, title: $0.displayName(in: lang))
        }
        let hub = model.localHub
        return [
            RowSection(
                id: "app", title: lang.t("App", "アプリ"),
                rows: [
                    PageRow(
                        id: "language", icon: "languages", title: lang.t("Language", "言語"),
                        control: .list(
                            shown: model.language.displayName(in: lang),
                            RowList(items: languages, chosen: model.language.rawValue) {
                                if let language = AppLanguage(rawValue: $0) {
                                    model.language = language
                                }
                            })),
                    PageRow(
                        id: "usage", icon: "gauge", title: lang.t("Usage", "使用量"),
                        detail: lang.t(
                            "What is left of your limits and what is paid by key, below the sessions",
                            "上限までの残りと、APIキーでの支払いをセッションの下に表示"),
                        control: .toggle(model.showsUsage) { model.showsUsage = $0 }),
                ]),
            RowSection(
                id: "config", title: lang.t("Configuration file", "設定ファイル"),
                rows: [
                    PageRow(
                        id: "config", icon: "file-text",
                        title: lang.t("Colours, keys, agents and sounds", "配色、キー、エージェント、通知音"),
                        detail: desk.config.name, isPath: true,
                        control: .button(lang.t("Open", "開く")) { desk.openConfig() })
                ]),
            RowSection(
                id: "command", title: lang.t("Command line", "コマンドライン"),
                rows: [
                    PageRow(
                        id: "command", icon: "square-terminal", title: "mph, mphd",
                        detail: commandLine, off: !hub.available,
                        control: hub.commandLine == nil
                            ? .button(lang.t("Install", "インストール")) { model.installCommandLine() }
                            : .button(lang.t("Remove", "削除")) { model.removeCommandLine() },
                        busy: hub.busy)
                ], problem: hub.failure),
        ]
    }

    private var commandLine: String {
        let hub = model.localHub
        guard let directory = hub.commandLineName else {
            return lang.t("For any terminal", "どのターミナルでも使えます")
        }
        return hub.commandLineOnPath
            ? lang.t("In \(directory)", "\(directory)にあります")
            : lang.t(
                "Add \(directory) to the PATH of your shell to type them",
                "シェルのPATHに\(directory)を追加すると、入力して使えます")
    }

    private var appearance: [RowSection] {
        file.page(.appearance).map { section in
            var section = section
            // The theme has a card of its own: three tiles.
            if section.rows.count == 1, let row = section.rows.first,
                row.id == "appearance.theme", case .choice(let value, _, let set) = row.control
            {
                section.rows[0].control = .tiles(ThemeChoice(rawValue: value) ?? .system) {
                    set($0.rawValue)
                }
            }
            if section.rows.contains(where: { $0.id == "appearance.colors" }) {
                section.rows += importRows
            }
            return section
        }
    }

    /// The way to another terminal's look, and back from it.
    private var importRows: [PageRow] {
        var rows = [
            PageRow(
                id: "import", icon: "download",
                title: lang.t("Import from another terminal", "ほかのターミナルから取り込む"),
                detail: lang.t(
                    "Colours, font and keys, from Ghostty, iTerm2, Terminal and others",
                    "Ghostty、iTerm2、ターミナルなどの配色・フォント・キー"),
                control: .button(lang.t("Import…", "取り込む…")) {
                    model.settings = nil
                    desk.run("app.import")
                })
        ]
        if let source = desk.importToUndo {
            rows.append(
                PageRow(
                    id: "import.undo", icon: "undo-2",
                    title: lang.t("Imported from \(source)", "\(source)から取り込みました"),
                    control: .button(lang.t("Undo", "元に戻す")) { desk.takeImportBack() }))
        }
        return rows
    }

    /// What an import would bring, each with a switch.
    private var importing: [RowSection] {
        guard let sheet = desk.importSheet else { return [] }
        let parts = sheet.rows.map { row in
            PageRow(
                id: row.id, icon: row.icon, title: row.title, detail: row.detail,
                swatches: row.swatches,
                control: .toggle(row.on) { desk.turnImport(row.id, $0) })
        }
        return [
            RowSection(
                id: "parts", title: sheet.from, rows: parts,
                note: sheet.stays.isEmpty ? nil : sheet.stays),
            RowSection(
                id: "take",
                rows: [
                    PageRow(
                        id: Self.takeImport, icon: "download", title: sheet.button,
                        control: .keys("⏎") { desk.takeImport() })
                ]),
        ]
    }

    private var keys: [RowSection] {
        var sections = file.page(.keys)
        let more = [
            PageRow(
                id: "keys.all", icon: "list-filter", title: lang.t("All keys", "キーの一覧"),
                hint: desk.keys(of: "help.keys"),
                control: .button(lang.t("Show", "表示")) {
                    model.settings = nil
                    desk.run("help.keys")
                }),
            PageRow(
                id: "keys.own", icon: "file-text", title: lang.t("Your own keys", "キーの変更"),
                detail: lang.t(
                    "By mode, in the configuration file", "モードごとに、設定ファイルで変更します"),
                control: .button(lang.t("Open", "開く")) { desk.openConfig() }),
        ]
        if sections.isEmpty { return [RowSection(id: "keys", rows: more)] }
        sections[sections.count - 1].rows += more
        return sections
    }

    private var notifications: [RowSection] {
        [
            RowSection(
                id: "kinds", title: lang.t("Tell me about", "通知する項目"),
                rows: NotificationKind.allCases.map { kind in
                    PageRow(
                        id: kind.rawValue, icon: kind.icon, title: kind.title(in: lang),
                        detail: kind.detail(in: lang),
                        control: .toggle(model.notified.contains(kind)) {
                            model.setNotifies(kind, $0)
                        })
                },
                note: model.notifies
                    ? lang.t(
                        "These switches are for this Mac; your other devices keep their own.",
                        "このMacの通知の設定です。ほかのデバイスはそれぞれの設定を使います。")
                    : lang.t(
                        "Turn notifications on for this Mac in Permissions.",
                        "「権限」でこのMacの通知をオンにできます。"))
        ] + file.page(.notifications)
    }

    // MARK: - Agents

    /// The agents of every machine that can be worked from here: those that
    /// can be used, then the others Miniphant knows.
    private var agents: [RowSection] {
        model.machines.filter { $0.state == .connected && $0.control }.flatMap { machine in
            AgentRows(model: model).sections(on: machine)
        }
    }

    // MARK: - Permissions

    private var permissions: [RowSection] {
        let hub = model.localHub
        var rows = PermissionRows(model: model).rows
        rows.append(startsAtLogin)
        return [
            RowSection(
                id: "permissions", title: lang.t("This Mac", "このMac"),
                intro: lang.t(
                    "macOS asks you once you turn one of these on.",
                    "オンにすると、macOSの確認が表示されます。"),
                rows: rows, problem: hub.failure)
        ]
    }

    private var startsAtLogin: PageRow {
        let hub = model.localHub
        return PageRow(
            id: "login", icon: "power", title: lang.t("Start at login", "ログイン時に起動"),
            detail: lang.t(
                "The sessions are there again after a restart", "再起動後もセッションが戻ります"),
            off: !hub.isInstalled,
            control: .toggle(hub.startsAtLogin) { model.setHubStartsAtLogin($0) }, busy: hub.busy)
    }

    /// When its hub keeps this Mac awake, once it has said so.
    private var staysAwake: PageRow? {
        guard let machine = model.localConnection, machine.state == .connected,
            let awake = machine.awake
        else { return nil }
        let row = awakeRow(awake: awake, japanese: lang == .ja)
        return PageRow(
            id: "awake", icon: "clock", title: row.title, detail: row.detail,
            control: .choice(
                "\(awake.when)",
                among: row.choices.map { RowChoice(value: "\($0.when)", title: $0.title) }
            ) { chosen in
                let choice = row.choices.first { "\($0.when)" == chosen }
                Task { await machine.refreshAwake(when: choice?.when) }
            })
    }

    // MARK: - Devices

    private var devices: [RowSection] {
        let hub = model.localHub
        var here = [ThisMacRow(model: model).row(detail: hereDetail)]
        if let staysAwake { here.append(staysAwake) }
        if hub.isInstalled { here.append(startsAtLogin) }
        if hub.canPair {
            here.append(
                PageRow(
                    id: Self.reach, icon: "waypoints", title: lang.t("Use from anywhere", "どこからでも使う"),
                    detail: reached,
                    control: .leads(nil) { model.showSettings(detail: .reach) }))
        }
        if let machine = model.localConnection {
            here.append(diagnostics(of: machine))
            // It is taken from all of them by leaving.
            here += circleRows(desk.circleRows(machine: machine.machineId).filter { !$0.danger })
        }
        here += circleRows(desk.circleRows())
        let now = Date()
        var known = model.devices.map { device in
            PageRow(
                id: device.id, icon: icon(of: device), title: device.name,
                detail: device.rights(shows: model.shows(device), japanese: lang == .ja),
                control: .leads(state(of: device, now: now)) {
                    model.showSettings(detail: .device(device.id))
                })
        }
        known.append(
            PageRow(
                id: "add", icon: "plus",
                title: lang.t("Add a phone or computer", "スマートフォンやパソコンを追加"), adds: true,
                control: .list(
                    shown: "",
                    RowList(
                        items: [
                            .init(
                                value: "device.add", title: lang.t("It uses this Mac", "このMacにつなぐ"),
                                icon: "smartphone", keys: desk.keys(of: "device.add")),
                            .init(
                                value: "machine.add",
                                title: lang.t("Its sessions show here", "セッションをここに表示"),
                                icon: "server", keys: desk.keys(of: "machine.add")),
                        ], chosen: nil
                    ) { command in
                        model.settings = nil
                        desk.run(command)
                    })))
        return [
            RowSection(
                id: "here", title: lang.t("This Mac", "このMac"), rows: here, problem: hub.failure),
            RowSection(id: "known", title: lang.t("Your devices", "登録したデバイス"), rows: known),
        ]
    }

    private var hereDetail: String {
        let name = model.localConnection?.name ?? HubInstall.thisMac
        guard let machine = model.localConnection, machine.state == .connected,
            !machine.sessions.isEmpty
        else { return name }
        let count = machine.sessions.count
        return name + " · "
            + lang.t(count == 1 ? "1 session" : "\(count) sessions", "\(count)セッション")
    }

    private var reached: String? {
        guard let reach = model.localHub.reach else { return nil }
        if reach.isOffline { return lang.t("Connect to a network", "ネットワークに接続してください") }
        return guide.state
    }

    private func icon(of device: KnownDevice) -> String {
        device.machine == nil ? device.kind.icon.rawValue : Glyph.server.rawValue
    }

    /// How it is connected now, or since when it is not.
    private func state(of device: KnownDevice, now: Date) -> String {
        if let machine = device.machine.flatMap({ model.machine(id: $0.id) }) {
            if machine.state == .connected {
                return model.host(of: machine) == nil ? machine.route?.name(in: lang) ?? "" : "SSH"
            }
            return switch machine.state {
            case .connecting: lang.t("Connecting…", "接続中…")
            case .retrying: lang.t("Reconnecting…", "再接続中…")
            default: ""
            }
        }
        return device.presence(now: now, japanese: lang == .ja)
    }

    /// What can be done for all of the user's devices.
    private func circleRows(_ rows: [DeskCircleRow]) -> [PageRow] {
        rows.map { row in
            PageRow(
                id: "circle.\(row.icon)", icon: row.icon, title: row.title, detail: row.detail,
                control: .button(row.button, danger: row.danger) { model.act(row.act) })
        }
    }

    private func device(_ device: KnownDevice) -> [RowSection] {
        let machine = device.machine.flatMap { model.machine(id: $0.id) }
        let shows = model.shows(device)
        let circle = desk.circleRows(
            machine: device.machine?.identity, device: device.member?.id)
        var first: [PageRow] = []
        // No machine that this app has knows it by a name.
        if device.machine != nil || !device.uses.isEmpty {
            first.append(
                PageRow(
                    id: "name", icon: "pencil", title: lang.t("Name", "名前"),
                    control: .button(lang.t("Rename", "名前を変更")) {
                        model.renaming = .device(device)
                    }))
        }
        if let machine {
            if let trouble = model.trouble(of: machine, in: lang) {
                first.insert(
                    PageRow(
                        id: "trouble", icon: "circle-alert", title: trouble,
                        control: remedy(of: machine) ?? .none,
                        busy: model.bringingOver.contains(machine.id)), at: 0)
            }
            first.append(
                PageRow(
                    id: "way", icon: "waypoints", title: lang.t("How it is reached", "接続方法"),
                    control: .both(state(of: device, now: Date()), lang.t("Check", "確認")) {
                        model.checking = machine
                    }))
            if shows { first.append(diagnostics(of: machine)) }
        } else {
            first.append(
                PageRow(
                    id: "way", icon: "clock", title: lang.t("Last connected", "最後の接続"),
                    control: .value(device.presence(now: Date(), japanese: lang == .ja))))
        }
        if let member = device.member, let by = member.letInBy {
            first.append(
                PageRow(
                    id: "letIn", icon: "link", title: lang.t("Added by \(by)", "\(by)が追加"),
                    control: .value(
                        member.since.map { agoText($0, now: Date(), japanese: lang == .ja) } ?? ""))
            )
        }
        var sections = [RowSection(id: "device", rows: first)]
        if device.kind == .computer {
            let count = machine?.sessions.count ?? 0
            sections.append(
                RowSection(
                    id: "shown", title: lang.t("Here", "このアプリ"),
                    rows: [
                        PageRow(
                            id: "shows", icon: "message-square",
                            title: lang.t("Its sessions show here", "セッションをここに表示"),
                            detail: machine?.state == .connected && count > 0
                                ? lang.t(
                                    count == 1 ? "1 session" : "\(count) sessions",
                                    "\(count)セッション") : nil,
                            control: .toggle(shows) { on in
                                if let id = device.machine?.id {
                                    model.setShows(id, on)
                                } else if on {
                                    // It has not let this Mac in yet.
                                    model.settings = nil
                                    desk.run("machine.add")
                                }
                            })
                    ]))
        }
        if !device.uses.isEmpty {
            sections.append(
                RowSection(
                    id: "uses", title: lang.t("It may use", "使えるマシン"),
                    rows: device.uses.map { use in
                        PageRow(
                            id: "use.\(use.machine.id)",
                            icon: use.machine.isHere ? "laptop" : "server",
                            title: use.machine.name,
                            detail: use.control
                                ? lang.t("May type in the sessions", "セッションを操作可能")
                                : lang.t("May only watch", "表示のみ"),
                            // One of the user's own has them all, or goes from
                            // everywhere.
                            control: device.member != nil
                                ? .none
                                : .button(lang.t("Take away", "許可を取り消す")) {
                                    model.revoking = .init(device: device, use: use)
                                })
                    }))
        }
        let gives = circleRows(circle.filter { !$0.danger })
        if !gives.isEmpty { sections.append(RowSection(id: "gives", rows: gives)) }
        var ends = circleRows(circle.filter(\.danger))
        if device.member == nil || device.machine != nil {
            let stays = device.staysWithOthers
            ends.insert(
                PageRow(
                    id: "remove", icon: stays ? "x" : "trash-2",
                    title: stays
                        ? lang.t("Remove from this Mac", "このMacから外す") : lang.t("Remove", "削除"),
                    detail: device.removal(shows: shows, japanese: lang == .ja),
                    control: .button(
                        stays ? lang.t("Remove", "外す") : lang.t("Remove", "削除"), danger: true
                    ) {
                        model.removing = device
                    }), at: 0)
        }
        sections.append(RowSection(id: "end", rows: ends))
        return sections
    }

    /// Leads to the text that tells what may be wrong with a machine.
    private func diagnostics(of machine: HubSession) -> PageRow {
        PageRow(
            id: "doctor", icon: "info", title: lang.t("Diagnostics", "診断"),
            detail: lang.t(
                "How things are with it, as a text to copy", "状態をまとめたテキスト。コピーできます"),
            control: .button(lang.t("Open", "開く")) { desk.diagnose(machine) })
    }

    /// What can be done here about a machine out of reach.
    private func remedy(of machine: HubSession) -> RowControl? {
        switch machine.state {
        case .connecting where model.kept[machine.id] == .denied,
            .retrying where model.kept[machine.id] == .denied:
            .button(lang.t("Open System Settings", "システム設定を開く")) {
                LocalNetwork.openSettings()
            }
        case .loginMissing where model.mayBringOver(machine):
            .button(lang.t("Bring its login over", "接続情報を引き継ぐ")) { model.bringOver(machine) }
        case .rejected, .loginMissing, .loginOutdated:
            .button(lang.t("Connect again", "もう一度接続")) { model.connectAgain(machine) }
        case .needsPerson(let command):
            .button(lang.t("Open a terminal", "ターミナルを開く")) {
                model.settings = nil
                desk.signIn(to: machine, with: command)
            }
        case .hubStopped:
            .button(lang.t("Start it", "起動")) { desk.start(machine) }
        case .connecting, .connected, .retrying, .outdated, .untrusted, .hostKeyChanged,
            .signInRefused, .hostRefused:
            nil
        }
    }

    // MARK: - From anywhere

    /// The way to use this Mac from anywhere, as far as it is done.
    private var guide: Anywhere {
        let phones = (model.localConnection?.devices ?? []).filter { $0.kind != .computer }
        let came = phones.filter { $0.fromAnywhere != nil }
            .max { ($0.fromAnywhere ?? 0) < ($1.fromAnywhere ?? 0) }
        return anywhere(
            facts: AnywhereFacts(
                mac: true, installed: tailscale != nil,
                on: model.localHub.reach?.tailscale != nil,
                phone: !phones.isEmpty, came: came?.name),
            japanese: lang == .ja)
    }

    private func row(of step: AnywhereStep, at index: Int) -> PageRow {
        let control: RowControl =
            switch step.help {
            case nil: .none
            case .code: .code(tailscalePage())
            case .some(let help):
                .button(anywhereButton(help: help, japanese: lang == .ja)) { act(on: help) }
            }
        return PageRow(
            id: "step.\(index)", icon: step.done ? "circle-check" : "circle",
            title: step.title, detail: step.detail.isEmpty ? nil : step.detail, control: control)
    }

    private func act(on help: AnywhereHelp) {
        switch help {
        case .install:
            NSWorkspace.shared.open(
                URL(string: "https://apps.apple.com/app/tailscale/id1475387142")!)
        case .signIn:
            if let tailscale { NSWorkspace.shared.open(tailscale) }
        case .addPhone:
            model.settings = nil
            desk.addPhoneForGuide()
        case .code: break
        }
    }

    private var reach: [RowSection] {
        let guide = guide
        guard let reach = model.localHub.reach else {
            return [RowSection(id: "steps", intro: guide.about, rows: [])]
        }
        let steps = RowSection(
            id: "steps", title: guide.state, intro: guide.about,
            rows: guide.steps.enumerated().map { row(of: $1, at: $0) })
        var network = reach.ips.map { ip in
            PageRow(
                id: "ip." + ip, icon: "globe", title: ip,
                detail: ip == reach.ips.first ? reach.name : nil,
                control: .value(lang.t("Port \(reach.port)", "ポート \(reach.port)")))
        }
        if network.isEmpty {
            network.append(
                PageRow(
                    id: "offline", icon: "wifi-off",
                    title: lang.t("Connect this Mac to a network", "このMacをネットワークに接続してください"),
                    off: true))
        }
        let addresses = reach.tailscale.map { ip in
            RowSection(
                id: "tailscale", title: "Tailscale",
                rows: [
                    PageRow(
                        id: "tailscale", icon: "waypoints", title: ip,
                        control: .value(lang.t("Port \(reach.port)", "ポート \(reach.port)")))
                ])
        }
        return [
            steps,
            RowSection(
                id: "network", title: lang.t("On this network", "このネットワーク"),
                rows: network,
                problem: reach.isBlocked
                    ? lang.t(
                        "The firewall of this Mac keeps other machines out. Allow incoming connections for mphd in System Settings › Network › Firewall › Options.",
                        "このMacのファイアウォールが、ほかのマシンからの接続を拒否しています。「システム設定」›「ネットワーク」›「ファイアウォール」›「オプション」で、mphdへの接続を許可してください。"
                    ) : nil),
        ] + [addresses].compactMap { $0 }
    }

    /// The app, by either way it is installed.
    private var tailscale: URL? {
        ["io.tailscale.ipn.macsys", "io.tailscale.ipn.macos"].lazy.compactMap {
            NSWorkspace.shared.urlForApplication(withBundleIdentifier: $0)
        }.first
    }

    // MARK: - About

    private var about: [RowSection] {
        let updates = model.updates
        let news: String =
            switch updates.state {
            case .unknown:
                lang.t("Asks GitHub for the newest version", "GitHubで最新バージョンを確認します")
            case .checking: lang.t("Asking GitHub", "GitHubに問い合わせ中")
            case .current: lang.t("This is the newest version", "最新バージョンです")
            case .available(let version, _):
                lang.t(
                    "Version \(version) is out, on its page at GitHub",
                    "GitHubでバージョン\(version)が公開されました")
            case .failed:
                lang.t("Check once more: GitHub was silent", "もう一度確認してください（GitHubから応答なし）")
            }
        var isNew = false
        if case .available = updates.state { isNew = true }
        return [
            RowSection(
                id: "about",
                hero: lang.t("Version \(Updates.current)", "バージョン\(Updates.current)"),
                rows: [
                    PageRow(
                        id: "welcome", icon: "app-window", title: lang.t("First start", "初期設定"),
                        detail: lang.t(
                            "Agents, colours and permissions on one page", "エージェント、配色、権限をまとめて設定"),
                        control: .button(lang.t("Open", "開く")) { desk.run("app.welcome") }),
                    PageRow(
                        id: "licences", icon: "scale", title: lang.t("Licences", "ライセンス"),
                        detail: lang.t("Of the software in this app", "このアプリに含まれるソフトウェア"),
                        control: .button(lang.t("Show", "表示")) {
                            if let notices = Bundle.main.url(
                                forResource: "THIRD_PARTY_NOTICES", withExtension: "txt")
                            {
                                NSWorkspace.shared.open(notices)
                            }
                        }),
                    PageRow(
                        id: "source", icon: "code-xml", title: lang.t("Source", "ソースコード"),
                        detail: "github.com" + Updates.repository.path,
                        control: .button(lang.t("Open", "開く")) {
                            NSWorkspace.shared.open(Updates.repository)
                        }),
                ]),
            RowSection(
                id: "updates", title: lang.t("Updates", "アップデート"),
                rows: [
                    PageRow(
                        id: "newest", icon: "download", title: lang.t("Newest version", "最新バージョン"),
                        detail: news,
                        control: isNew
                            ? .button(lang.t("Download", "ダウンロード")) { updates.open() }
                            : .button(lang.t("Check now", "今すぐ確認")) {
                                Task { await updates.check() }
                            }, busy: updates.state == .checking),
                    PageRow(
                        id: "automatic", icon: "clock",
                        title: lang.t("Check automatically", "自動で確認"),
                        detail: lang.t(
                            "Asks GitHub for the newest release once a day",
                            "最新リリースを毎日GitHubで確認します"),
                        control: .toggle(updates.automatic) { updates.automatic = $0 }),
                ]),
        ]
    }
}

/// Whether this Mac runs agents: its hub.
@MainActor
struct ThisMacRow {
    let model: AppModel

    /// `detail`: what is said while it does.
    func row(detail: String) -> PageRow {
        let hub = model.localHub
        let lang = model.language.resolved
        var row = PageRow(
            id: "hub", icon: "laptop",
            title: lang.t("Run agents on this Mac", "このMacでエージェントを動かす"),
            off: !hub.available && model.localConnection == nil, busy: hub.busy)
        let runs: Bool
        switch hub.state {
        case .absent, .stopped:
            runs = false
            row.detail =
                hub.available
                ? lang.t("They go on when Miniphant is closed", "Miniphantを閉じても動き続けます")
                : lang.t(
                    "Download Miniphant again to turn this on: this copy came without its hub.",
                    "Miniphantをもう一度ダウンロードするとオンにできます。このアプリにはハブが入っていません。")
        case .foreign:
            runs = model.localConnection != nil
            row.detail = lang.t("Runs already, started outside Miniphant", "Miniphantの外で起動済みです")
        case .starting where !hub.busy:
            runs = true
            row.detail = lang.t(
                "Look into \(hub.logName): it was started and is silent",
                "\(hub.logName) を確認してください。起動しましたが応答がありません")
            row.failed = true
        case .starting, .running:
            runs = model.localConnection != nil
            row.detail = detail
        }
        if hub.busy, !runs { row.detail = lang.t("Setting up…", "準備中…") }
        row.control = .toggle(runs) { on in
            if on {
                model.setUpThisMac()
            } else if hub.isInstalled {
                model.uninstallingHub = true
            } else if let machine = model.localConnection {
                // The user's own hub goes on without this app.
                model.forget(machine.id)
            }
        }
        return row
    }
}

/// The agents a machine can run, and what has to be done for the others.
@MainActor
struct AgentRows {
    let model: AppModel

    /// What stands there until a hub says what there is.
    private static let usual = [
        ("claude", "Claude Code"), ("codex", "Codex"), ("omp", "omp"), ("pi", "pi"),
        ("opencode", "opencode"), ("grok", "Grok Build"), ("agy", "Antigravity"),
    ]

    /// All of them, under what they are good for now.
    func sections(on machine: HubSession) -> [RowSection] {
        let harnesses = harnesses(on: machine)
        guard !harnesses.isEmpty else {
            return [
                RowSection(
                    id: "agents.\(machine.id)", title: machine.name,
                    rows: Self.placeholders(on: machine))
            ]
        }
        return Dictionary(grouping: harnesses.indices) { harnesses[$0].group }
            .sorted { $0.value[0] < $1.value[0] }
            .map { group, members in
                RowSection(
                    id: "agents.\(machine.id).\(group)", title: "\(machine.name) · \(group)",
                    rows: members.map { row(harnesses[$0], on: machine) })
            }
    }

    /// Those that can be used, or be made so from here.
    func rows(on machine: HubSession?) -> [PageRow] {
        guard let machine else { return Self.placeholders(on: nil) }
        let harnesses = harnesses(on: machine)
        guard !harnesses.isEmpty else { return Self.placeholders(on: machine) }
        return harnesses.filter { $0.ready || $0.setUp != nil }.map { row($0, on: machine) }
    }

    private static func placeholders(on machine: HubSession?) -> [PageRow] {
        usual.map { name, title in
            PageRow(
                id: id(name, on: machine), icon: agentIcon(harness: name) ?? "", title: title,
                off: true)
        }
    }

    /// The same before and after the hub said what there is: the cursor stays on it.
    private static func id(_ name: String, on machine: HubSession?) -> String {
        machine.map { "agent.\($0.id).\(name)" } ?? "agent.\(name)"
    }

    private func harnesses(on machine: HubSession) -> [DeskHarnessRow] {
        // The desk hears the same, and says it in the user's language.
        guard model.agents.options[machine.id] != nil else { return [] }
        return model.desk.harnesses(on: machine.id)
    }

    private func row(_ harness: DeskHarnessRow, on machine: HubSession) -> PageRow {
        var row = PageRow(
            id: Self.id(harness.name, on: machine), icon: harness.icon, title: harness.title,
            detail: harness.detail)
        if let step = harness.setUp, let action = harness.action {
            row.control = .button(action) {
                model.agents.setUp(harness.name, title: harness.title, step, on: machine)
            }
        } else if let account = harness.account {
            row.control = .value(account)
        }
        return row
    }
}

/// What macOS asks about once one of them is turned on.
@MainActor
struct PermissionRows {
    let model: AppModel

    var rows: [PageRow] {
        let lang = model.language.resolved
        let denied = model.notificationPermission == .denied
        return [
            PageRow(
                id: "notifications", icon: "bell", title: lang.t("Notifications", "通知"),
                detail: denied
                    ? lang.t("Allow them for Miniphant in macOS", "macOSでMiniphantの通知を許可してください")
                    : lang.t("When an agent waits for you or is done", "回答待ちと完了をお知らせします"),
                control: denied
                    ? .button(lang.t("Open System Settings", "システム設定を開く")) {
                        NSWorkspace.shared.open(UserNotifier.systemSettings)
                    } : .toggle(model.notifies) { model.setNotifies($0) }),
            PageRow(
                id: "nearby", icon: "radio", title: lang.t("Find devices nearby", "近くのデバイスを探す"),
                detail: lang.t(
                    "Computers on the same network see each other and may ask to connect",
                    "同じネットワークのパソコンと互いに見つけ、接続を求められます"),
                control: .toggle(model.findsNearby) { model.findsNearby = $0 }),
        ]
    }
}

/// The page of the first start: the same rows as in the settings, on one page.
@MainActor
struct WelcomeRows {
    private let model: AppModel

    init(_ model: AppModel) { self.model = model }

    /// The machine whose agents are listed.
    private var machine: HubSession? {
        let usable = model.machines.filter { $0.state == .connected && $0.control }
        return usable.first(where: model.isThisMac) ?? usable.first
    }

    var sections: [RowSection] {
        let lang = model.language.resolved
        let desk = model.desk
        let file = FileRows(model: model)
        let usable = machine != nil
        return [
            RowSection(
                id: "keys", title: lang.t("Keys", "キー"),
                rows: ["keyboard", "leader"].compactMap(file.row).map(plain)),
            RowSection(
                id: "here", title: lang.t("This Mac", "このMac"),
                rows: [
                    ThisMacRow(model: model).row(
                        detail: lang.t(
                            "They go on when Miniphant is closed", "Miniphantを閉じても動き続けます"))
                ], problem: model.localHub.failure),
            RowSection(
                id: "agents", title: lang.t("Agents", "エージェント"),
                rows: AgentRows(model: model).rows(on: machine)),
            RowSection(
                id: "look", title: lang.t("Appearance", "外観"),
                rows: ["appearance.colors", "appearance.theme"].compactMap(file.row).map(plain)
                    + [desk.importOffer].compactMap { $0 }.map { offer in
                        PageRow(
                            id: "import", icon: "download", title: offer.title,
                            detail: offer.detail,
                            control: .button(lang.t("Import…", "取り込む…")) {
                                desk.takeImportOffer()
                            })
                    }),
            RowSection(
                id: "permissions", title: lang.t("Permissions", "権限"),
                rows: PermissionRows(model: model).rows),
            RowSection(
                id: "others", title: lang.t("Other devices", "ほかのデバイス"),
                rows: [
                    PageRow(
                        id: "phone", icon: "smartphone", title: lang.t("Add a phone", "スマートフォンを追加"),
                        detail: lang.t(
                            "Go on with your sessions from there", "セッションの続きをスマートフォンで"),
                        off: !usable,
                        control: .keys(desk.keys(of: "device.add") ?? "") {
                            desk.run("device.add")
                        }),
                    PageRow(
                        id: "machine", icon: "server", title: lang.t("Add a machine", "マシンを追加"),
                        detail: lang.t(
                            "A computer whose sessions show here", "ほかのパソコンのセッションをここに表示"),
                        control: .keys(desk.keys(of: "machine.add") ?? "") {
                            desk.run("machine.add")
                        }),
                ]),
        ]
    }

    /// Nothing is taken back here.
    private func plain(_ row: PageRow) -> PageRow {
        var row = row
        row.reset = nil
        row.mayReset = false
        return row
    }
}

extension NotificationKind {
    fileprivate var icon: String {
        switch self {
        case .waiting: "bell-ring"
        case .finished: "circle-check"
        case .notices: "info"
        }
    }

    fileprivate func title(in lang: AppLanguage.ResolvedLanguage) -> String {
        switch self {
        case .waiting: lang.t("Sessions waiting for you", "回答待ちのセッション")
        case .finished: lang.t("Sessions that finished", "完了したセッション")
        case .notices: lang.t("Notices", "お知らせ")
        }
    }

    fileprivate func detail(in lang: AppLanguage.ResolvedLanguage) -> String {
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

extension Route {
    func name(in lang: AppLanguage.ResolvedLanguage) -> String {
        switch self {
        case .local: lang.t("This Mac", "このMac")
        case .peer(let tailscale):
            tailscale
                ? lang.t("Over Tailscale", "Tailscale経由")
                : lang.t("On the same network", "同じネットワーク")
        case .ssh: "SSH"
        }
    }
}
