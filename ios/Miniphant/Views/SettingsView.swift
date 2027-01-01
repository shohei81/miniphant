import HubSession
import MphantFFI
import NotificationRules
import SwiftUI
import UIKit
import UserNotifications

/// One page of Settings. Changes apply at once.
struct SettingsPageView: View {
    let model: AppModel
    let page: SettingsPage

    var body: some View {
        switch page {
        case .root: SettingsRoot(model: model)
        case .appearance: AppearancePage(model: model)
        case .colours: ColoursPage(preferences: model.preferences)
        case .agents: AgentsPage(model: model)
        case .quickPrompts: QuickPromptsPage(preferences: model.preferences)
        case .conversation: ConversationSettings(preferences: model.preferences)
        case .terminal: TerminalSettings(model: model)
        case .keys: KeysPage(preferences: model.preferences)
        case .notifications: NotificationsPage(model: model)
        case .devices: DevicesPage(model: model)
        case .device(let id): DevicePage(model: model, id: id)
        case .security: SecurityPage(model: model)
        case .sshKeys: SshKeysPage(model: model)
        case .sshKey(let id):
            if let key = model.keys.key(id) { SshKeyPage(model: model, key: key) }
        case .about: AboutPage(model: model)
        case .licences: LicencesPage()
        case .log: LogPage(log: model.log)
        }
    }
}

/// The version, as it stands in the app's own description.
let appVersion =
    Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "–"

/// The pages, each with what is chosen there.
private struct SettingsRoot: View {
    let model: AppModel

    private var preferences: Preferences { model.preferences }

    var body: some View {
        CardPage {
            CardGroup {
                row(.palette, String(localized: "Appearance"), look, .appearance)
                row(.bot, String(localized: "Agents"), agents, .agents)
                row(.messageSquare, String(localized: "Conversation"), conversation, .conversation)
                row(.squareTerminal, String(localized: "Terminal"), terminal, .terminal)
            }
            CardGroup {
                row(.bell, String(localized: "Notifications"), notifications, .notifications)
                row(.monitorSmartphone, String(localized: "Your devices"), devices, .devices)
                row(.lock, String(localized: "Security"), security, .security)
            }
            CardGroup {
                Button {
                    model.path.append(.settings(.about))
                } label: {
                    CardRow(
                        symbol: .info, title: String(localized: "About"),
                        value: RowValue(text: appVersion)
                    ) { Leads() }
                }
            }
        }
        .buttonStyle(.cardRow)
        .page(String(localized: "Settings"))
    }

    private func row(_ symbol: Symbol, _ title: String, _ detail: String, _ page: SettingsPage)
        -> some View
    {
        Button {
            model.path.append(.settings(page))
        } label: {
            CardRow(symbol: symbol, title: title, detail: detail) { Leads() }
        }
    }

    private var look: String {
        let look = preferences.look
        guard let family = look.family else {
            return String(
                localized: "\(preferences.theme.title), \(look.light.title) and \(look.dark.title)")
        }
        return [preferences.theme.title, family.name]
            .joined(separator: String(localized: "list.separator", defaultValue: ", "))
    }

    private var agents: String {
        preferences.defaultFolder.map { String(localized: "New sessions in \(shortenedPath($0))") }
            ?? String(localized: "New sessions in the folder used last")
    }

    private var conversation: String {
        preferences.opensSteps ? String(localized: "Steps open") : String(localized: "Steps folded")
    }

    private var terminal: String {
        String(
            localized:
                "\(Int(preferences.terminalFontSize)) points, \(preferences.keyRow.flatMap(\.caps).count) keys in the row"
        )
    }

    private var notifications: String {
        let on = preferences.notified
        return switch (on.contains(.waiting), on.contains(.finished)) {
        case (true, true): String(localized: "When one waits or is finished")
        case (true, false): String(localized: "When one waits")
        case (false, true): String(localized: "When one is finished")
        case (false, false):
            on.contains(.notices) ? String(localized: "Notices only") : String(localized: "Off")
        }
    }

    private var devices: String {
        let others = model.devices.others.map(\.name)
        return others.isEmpty ? String(localized: "Only this phone") : listed(others)
    }

    private var security: String {
        [
            preferences.locksApp ? AppLock.name : String(localized: "Not locked"),
            String(localized: "\(model.keys.keys.count) SSH keys"),
        ].joined(separator: String(localized: "list.separator", defaultValue: ", "))
    }
}

// MARK: - Appearance

private struct AppearancePage: View {
    let model: AppModel
    @Environment(\.openURL) private var openURL

    private var preferences: Preferences { model.preferences }

    var body: some View {
        @Bindable var preferences = preferences
        CardPage {
            CardSection(title: String(localized: "Theme")) {
                tiles(ThemeChoice.allCases, chosen: preferences.theme, title: \.title) {
                    preferences.theme = $0
                } sample: { choice in
                    let look = preferences.look
                    switch choice {
                    case .system: BothGrounds(look: look)
                    case .light: GroundSample(ground: look.ground(.light))
                    case .dark: GroundSample(ground: look.ground(.dark))
                    }
                }
            }
            CardGroup {
                Button {
                    model.path.append(.settings(.colours))
                } label: {
                    CardRow(
                        symbol: .palette, title: String(localized: "Colours"),
                        value: RowValue(text: preferences.look.family?.name ?? "Miniphant")
                    ) { Leads() }
                }
                .buttonStyle(.cardRow)
            }
            if preferences.look.family == nil {
                CardSection(title: String(localized: "Light background")) {
                    tiles(Ground.light, chosen: preferences.look.light, title: \.title) {
                        preferences.look.light = $0
                    } sample: {
                        GroundSample(ground: $0)
                    }
                }
                CardSection(
                    title: String(localized: "Dark background"),
                    footer: String(localized: "Terminals have the same background.")
                ) {
                    tiles(Ground.dark, chosen: preferences.look.dark, title: \.title) {
                        preferences.look.dark = $0
                    } sample: {
                        GroundSample(ground: $0)
                    }
                }
            }
            CardSection(title: String(localized: "Text and language")) {
                CardGroup {
                    SizeRow(
                        size: $preferences.textSize, range: TextScale.points, usual: TextScale.usual
                    )
                    Button {
                        if let url = URL(string: UIApplication.openSettingsURLString) {
                            openURL(url)
                        }
                    } label: {
                        CardRow(
                            symbol: .languages, title: String(localized: "Language"),
                            value: RowValue(text: speaksJapanese ? "日本語" : "English")
                        ) { Icon(.externalLink, size: 16).foregroundStyle(Theme.tertiary) }
                    }
                    .buttonStyle(.cardRow)
                    .accessibilityHint("Opens the system’s settings")
                }
            }
        }
        .page(String(localized: "Appearance"))
    }

    private func tiles<Value: Hashable, Sample: View>(
        _ values: [Value], chosen: Value, title: KeyPath<Value, String>,
        choose: @escaping (Value) -> Void, @ViewBuilder sample: @escaping (Value) -> Sample
    ) -> some View {
        HStack(alignment: .top, spacing: Space.x8) {
            ForEach(values, id: \.self) { value in
                let selected = value == chosen
                Button {
                    choose(value)
                } label: {
                    VStack(spacing: Space.x6) {
                        sample(value)
                            .frame(height: 64)
                            .clipShape(RoundedRectangle(cornerRadius: Radius.field))
                            .overlay(
                                RoundedRectangle(cornerRadius: Radius.field).strokeBorder(
                                    selected ? Theme.accent : Theme.line,
                                    lineWidth: selected ? 2 : 1))
                        Text(verbatim: value[keyPath: title])
                            .type(selected ? .controlStrong : .control)
                            .foregroundStyle(selected ? Theme.ink : Theme.secondary)
                    }
                    .frame(maxWidth: .infinity)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .sensoryFeedback(.selection, trigger: chosen)
    }
}

/// Miniphant's own colours and the themes that come with it. A tap colours
/// the whole app, terminals too, and stays on the page.
private struct ColoursPage: View {
    @Bindable var preferences: Preferences

    var body: some View {
        CardPage {
            CardGroup {
                row(nil)
                ForEach(ColorFamily.all, id: \.self) { row($0) }
            }
            .buttonStyle(.cardRow)
            .sensoryFeedback(.selection, trigger: preferences.look.family)
        }
        .page(String(localized: "Colours"))
    }

    private func row(_ family: ColorFamily?) -> some View {
        let selected = preferences.look.family == family
        return Button {
            preferences.look.family = family
        } label: {
            FamilyRow(family: family, look: preferences.look, chosen: selected)
        }
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private struct FamilyRow: View {
        let family: ColorFamily?
        let look: Look
        let chosen: Bool
        @Environment(\.colorScheme) private var scheme

        private var only: String? {
            guard let family else { return nil }
            if family.light == nil { return String(localized: "Dark only") }
            return family.dark == nil ? String(localized: "Light only") : nil
        }

        var body: some View {
            HStack(spacing: Space.x14) {
                Swatch(
                    ground: Look(light: look.light, dark: look.dark, family: family).ground(scheme))
                CardRow(title: family?.name ?? "Miniphant", detail: only) { Chosen(chosen: chosen) }
                    .padding(.leading, -Space.x16)
            }
            .padding(.leading, Space.x16)
        }
    }
}

/// A theme's ground with six of its colours.
private struct Swatch: View {
    let ground: Ground

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.control)
        HStack(spacing: 3) {
            // Red, yellow, green, cyan, blue and magenta.
            ForEach([1, 3, 2, 6, 4, 5], id: \.self) { index in
                Circle().fill(Color(hex: ground.terminal.ansi[index])).frame(width: 6, height: 6)
            }
        }
        .frame(width: 64, height: 28)
        .background(Color(hex: ground.terminal.background), in: shape)
        .overlay(shape.strokeBorder(Theme.line, lineWidth: Size.hairline))
        .accessibilityHidden(true)
    }
}

/// `Aa` as it stands on a background.
private struct GroundSample: View {
    let ground: Ground
    var ink: UInt32?

    var body: some View {
        Color(hex: ground.palette.background)
            .overlay {
                Text(verbatim: "Aa").type(.title)
                    .foregroundStyle(Color(hex: ink ?? ground.palette.ink))
            }
    }
}

/// The light and the dark one, cut across.
private struct BothGrounds: View {
    let look: Look

    var body: some View {
        ZStack {
            Color(hex: look.ground(.light).palette.background)
            GeometryReader { proxy in
                let (width, height) = (proxy.size.width, proxy.size.height)
                Path { path in
                    path.move(to: CGPoint(x: width * 0.62, y: 0))
                    path.addLine(to: CGPoint(x: width, y: 0))
                    path.addLine(to: CGPoint(x: width, y: height))
                    path.addLine(to: CGPoint(x: width * 0.38, y: height))
                }
                .fill(Color(hex: look.ground(.dark).palette.background))
            }
            Text(verbatim: "Aa").type(.title).foregroundStyle(Theme.accent)
        }
    }
}

/// How large text is, on a slider.
private struct SizeRow: View {
    @Binding var size: CGFloat
    let range: ClosedRange<CGFloat>
    let usual: CGFloat
    @Environment(\.palette) private var palette

    var body: some View {
        HStack(spacing: Space.x14) {
            Icon(.aLargeSmall).foregroundStyle(Theme.secondary)
            Text("Text size").type(.content).foregroundStyle(Theme.ink).fixedSize()
            // Whole points; with steps of its own the slider draws a dot for each.
            Slider(
                value: Binding(
                    get: { size }, set: { if size != $0.rounded() { size = $0.rounded() } }),
                in: range
            ) { Text("Text size") }
            .tint(Color(hex: palette.accent))
            .accessibilityValue(Text(verbatim: "\(Int(size))"))
            Text(verbatim: "\(Int(size))").type(.detail).monospacedDigit()
                .foregroundStyle(size == usual ? Theme.secondary : Theme.ink)
                .frame(minWidth: 20, alignment: .trailing)
        }
        .padding(.leading, Space.x16)
        .padding(.trailing, Space.x14)
        .frame(minHeight: Size.row)
        .overlay(alignment: .bottom) { Hairline().padding(.leading, 20 + Space.x14 + Space.x16) }
        .contextMenu {
            Button("Reset text size", symbol: .reset) { size = usual }
        }
        .sensoryFeedback(.selection, trigger: size)
    }
}

/// A row with a switch.
struct SwitchRow: View {
    var symbol: Symbol?
    let title: String
    var detail: String?
    @Binding var isOn: Bool

    var body: some View {
        CardRow(symbol: symbol, title: title, detail: detail) { Switch(label: title, isOn: $isOn) }
            .accessibilityElement(children: .combine)
            .sensoryFeedback(.selection, trigger: isOn)
    }
}

// MARK: - Agents

private struct AgentsPage: View {
    @Bindable var model: AppModel
    @ViewState private var setsFolder = false
    @ViewState private var folder = ""

    var body: some View {
        @Bindable var preferences = model.preferences
        CardPage {
            CardSection(title: String(localized: "A new session begins with")) {
                CardGroup {
                    Button {
                        folder = preferences.defaultFolder ?? ""
                        setsFolder = true
                    } label: {
                        CardRow(
                            symbol: .folder, title: String(localized: "Folder"),
                            value: RowValue(
                                text: preferences.defaultFolder.map(shortenedPath)
                                    ?? String(localized: "The folder used last"))
                        ) { Leads() }
                    }
                }
            }
            CardSection(title: String(localized: "In the agents")) {
                CardGroup {
                    SwitchRow(
                        symbol: .textCursorInput, title: String(localized: "Vim mode"),
                        detail: String(
                            localized:
                                "In the agents’ own text fields, for sessions this phone starts"),
                        isOn: $preferences.startsInVim)
                }
            }
            CardSection(title: String(localized: "Writing")) {
                CardGroup {
                    Button {
                        model.path.append(.settings(.quickPrompts))
                    } label: {
                        CardRow(
                            symbol: .zap, title: String(localized: "Quick prompts"),
                            detail: String(localized: "What you ask often, one tap away"),
                            value: RowValue(text: "\(preferences.quickPrompts.count)")
                        ) { Leads() }
                    }
                }
            }
        }
        .buttonStyle(.cardRow)
        .page(String(localized: "Agents"))
        .alert("Folder", isPresented: $setsFolder) {
            TextField(text: $folder) { Text(verbatim: "~/src") }
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("Cancel", role: .cancel) {}
            Button("The folder used last") { preferences.defaultFolder = nil }
            Button("Save") {
                let path = folder.trimmingCharacters(in: .whitespaces)
                preferences.defaultFolder = path.isEmpty ? nil : path
            }
        } message: {
            Text("A path such as ~/src")
        }
    }
}

/// The prompts under `+` in a session: to change, to put in order, to add to.
private struct QuickPromptsPage: View {
    @Bindable var preferences: Preferences
    @ViewState private var edited: QuickPrompt?

    var body: some View {
        CardList {
            Section {
                if preferences.quickPrompts.isEmpty {
                    Button {
                        edited = QuickPrompt(name: "", text: "")
                    } label: {
                        ListRow(
                            symbol: .plus, title: String(localized: "Add your first prompt")
                        ) { EmptyView() }
                    }
                    .cardListRow()
                }
                ForEach(preferences.quickPrompts) { prompt in
                    Button {
                        edited = prompt
                    } label: {
                        ListRow(
                            symbol: .zap, title: prompt.name,
                            detail: prompt.text
                        ) { Icon(.gripVertical, size: 18) }
                    }
                    .cardListRow()
                }
                .onDelete { preferences.quickPrompts.remove(atOffsets: $0) }
                .onMove { preferences.quickPrompts.move(fromOffsets: $0, toOffset: $1) }
            } footer: {
                if !preferences.quickPrompts.isEmpty {
                    Text(
                        "Tap one to change it, swipe to delete it, hold and drag to put it elsewhere."
                    )
                    .type(.caption).foregroundStyle(Theme.secondary)
                }
            }
        }
        .page(String(localized: "Quick prompts"))
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules {
                    IconButton(.plus, "New prompt") { edited = QuickPrompt(name: "", text: "") }
                }
            }
        }
        .sheet(item: $edited) { prompt in
            PromptSheet(prompt: prompt) { changed in
                if let index = preferences.quickPrompts.firstIndex(where: { $0.id == changed.id }) {
                    preferences.quickPrompts[index] = changed
                } else {
                    preferences.quickPrompts.append(changed)
                }
            }
        }
    }

    private struct PromptSheet: View {
        @ViewState var prompt: QuickPrompt
        let save: (QuickPrompt) -> Void
        @Environment(\.dismiss) private var dismiss

        init(prompt: QuickPrompt, save: @escaping (QuickPrompt) -> Void) {
            _prompt = ViewState(initialValue: prompt)
            self.save = save
        }

        var body: some View {
            VStack(spacing: Space.x14) {
                SheetHeader(title: String(localized: "Prompt"), close: { dismiss() }) {
                    Icon(.zap).foregroundStyle(Theme.secondary)
                }
                VStack(spacing: Space.x14) {
                    LabelledField(label: "Name") {
                        TextField(text: $prompt.name) { Text(verbatim: "") }
                    }
                    LabelledField(label: "Text") {
                        TextField(text: $prompt.text, axis: .vertical) { Text(verbatim: "") }
                            .lineLimit(3...8)
                            .padding(.vertical, Space.x10)
                    }
                    Button("Save") {
                        var kept = prompt
                        kept.name = kept.name.trimmingCharacters(in: .whitespacesAndNewlines)
                        if kept.name.isEmpty {
                            kept.name =
                                kept.text.split(separator: "\n").first.map(String.init) ?? ""
                        }
                        save(kept)
                        dismiss()
                    }
                    .buttonStyle(.pill(.primary))
                    .disabled(prompt.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                .padding(.horizontal, Space.x16)
            }
            .sheetPage(detents: [.medium, .large])
        }
    }
}

/// A list that looks like cards, for what is swiped away or put in order.
private struct CardList<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        List { content }
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .contentMargins(.horizontal, Space.x16, for: .scrollContent)
            .contentMargins(.top, Space.x8, for: .scrollContent)
            .listSectionSpacing(Space.x20)
            .environment(\.defaultMinListRowHeight, Size.row)
            .measured(Size.form + 2 * Space.x16)
    }
}

/// A `CardRow` without its own hairline and insets, which a list has.
private struct ListRow<Control: View>: View {
    let symbol: Symbol
    var tint = Theme.secondary
    let title: String
    var detail: String?
    var mono = false
    @ViewBuilder let control: Control

    var body: some View {
        HStack(spacing: Space.x14) {
            Icon(symbol).foregroundStyle(tint)
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: title).type(mono ? .mono : .content).foregroundStyle(Theme.ink)
                if let detail {
                    Text(verbatim: detail).type(.caption).foregroundStyle(Theme.secondary)
                        .lineLimit(1)
                }
            }
            .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
            Spacer(minLength: 0)
            control.foregroundStyle(Theme.tertiary)
        }
        .contentShape(Rectangle())
    }
}

private struct CardListRow: ViewModifier {
    @Environment(\.palette) private var palette

    func body(content: Content) -> some View {
        content
            .buttonStyle(.plain)
            .listRowBackground(Rectangle().fill(Theme.card))
            .listRowSeparatorTint(Color(hex: palette.line))
            .listRowInsets(
                EdgeInsets(top: 9, leading: Space.x16, bottom: 9, trailing: Space.x14))
    }
}

extension View {
    fileprivate func cardListRow() -> some View { modifier(CardListRow()) }
}

// MARK: - Conversation

private struct ConversationSettings: View {
    @Bindable var preferences: Preferences

    var body: some View {
        CardPage {
            CardSection(
                title: String(localized: "Steps"),
                footer: String(
                    localized:
                        "Folded, one line says what was done, and what runs now stands below it. A tap opens it."
                )
            ) {
                Segments(
                    options: [
                        (false, String(localized: "Folded")), (true, String(localized: "Open")),
                    ],
                    selection: $preferences.opensSteps)
            }
            CardSection(title: String(localized: "Keyboard")) {
                CardGroup {
                    SwitchRow(
                        symbol: .cornerDownLeft, title: String(localized: "Return sends"),
                        detail: String(localized: "Otherwise it begins a new line"),
                        isOn: $preferences.returnSends)
                }
            }
        }
        .page(String(localized: "Conversation"))
    }
}

// MARK: - Terminal

private struct TerminalSettings: View {
    let model: AppModel
    @Environment(\.ground) private var ground

    var body: some View {
        @Bindable var preferences = model.preferences
        CardPage {
            VStack(spacing: Space.x12) {
                sample
                CardGroup {
                    SizeRow(
                        size: $preferences.terminalFontSize, range: TerminalView.sizes,
                        usual: TerminalView.defaultSize)
                }
            }
            CardSection(title: String(localized: "Typing")) {
                CardGroup {
                    Button {
                        model.path.append(.settings(.keys))
                    } label: {
                        CardRow(
                            symbol: .keyboard, title: String(localized: "Keys in the row"),
                            detail: keys(preferences.keyRow)
                        ) { Leads() }
                    }
                    .buttonStyle(.cardRow)
                    SwitchRow(
                        symbol: .sun, title: String(localized: "Keep the screen on"),
                        detail: String(localized: "While a terminal is open"),
                        isOn: $preferences.keepsScreenOn)
                }
            }
        }
        .page(String(localized: "Terminal"))
    }

    private var sample: some View {
        let font = Font.system(size: model.preferences.terminalFontSize, design: .monospaced)
        return VStack(alignment: .leading, spacing: Space.x2) {
            Text(verbatim: "~/src/miniphant ").foregroundStyle(Color(hex: ground.terminal.ansi[4]))
                + Text(verbatim: "main*").foregroundStyle(Theme.tertiary)
            HStack(spacing: 0) {
                Text(verbatim: "❯ cargo test")
                Rectangle().fill(Theme.ink).frame(width: model.preferences.terminalFontSize * 0.6)
            }
            .fixedSize(horizontal: false, vertical: true)
        }
        .font(font)
        .foregroundStyle(Theme.ink)
        .padding(Space.x12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .panel(Theme.background)
        .accessibilityHidden(true)
    }

    private func keys(_ row: [RowKey]) -> String {
        let names = row.prefix(4).map(\.name).joined(separator: ", ")
        let more = row.flatMap(\.caps).count - row.prefix(4).flatMap(\.caps).count
        return more > 0 ? String(localized: "\(names) and \(more) more") : names
    }
}

/// Which keys the row has, and in what order.
private struct KeysPage: View {
    @Bindable var preferences: Preferences

    var body: some View {
        let more = RowKey.all.filter { !preferences.keyRow.contains($0) }
        VStack(spacing: 0) {
            KeyRow(live: LiveTerminal(), keys: preferences.keyRow).allowsHitTesting(false)
                .accessibilityHidden(true)
            CardList {
                Section {
                    ForEach(preferences.keyRow) { key in
                        Button {
                            withAnimation { preferences.keyRow.removeAll { $0 == key } }
                        } label: {
                            row(key, .circleMinus, tint: Theme.secondary) {
                                Icon(.gripVertical, size: 18)
                            }
                        }
                        .cardListRow()
                        .accessibilityHint("Takes it out of the row")
                    }
                    .onDelete { preferences.keyRow.remove(atOffsets: $0) }
                    .onMove { preferences.keyRow.move(fromOffsets: $0, toOffset: $1) }
                } header: {
                    SectionHeader(String(localized: "In the row"))
                }
                if !more.isEmpty {
                    Section {
                        ForEach(more) { key in
                            Button {
                                withAnimation { preferences.keyRow.append(key) }
                            } label: {
                                row(key, .circlePlus, tint: Theme.accent) { EmptyView() }
                            }
                            .cardListRow()
                            .accessibilityHint("Puts it into the row")
                        }
                    } header: {
                        SectionHeader(String(localized: "More keys"))
                    }
                }
            }
            .textCase(nil)
        }
        .page(String(localized: "Keys in the row"))
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules {
                    IconButton(.reset, "Reset", size: 20) {
                        withAnimation { preferences.keyRow = RowKey.usual }
                    }
                }
            }
        }
        .sensoryFeedback(.selection, trigger: preferences.keyRow)
    }

    private func row<Control: View>(
        _ key: RowKey, _ symbol: Symbol, tint: Theme.Token, @ViewBuilder control: () -> Control
    ) -> some View {
        ListRow(
            symbol: symbol, tint: tint, title: key.name,
            detail: key.holds ? String(localized: "Holds for the next key") : nil,
            mono: key.name.count == 1, control: control)
    }
}

// MARK: - Notifications

private struct NotificationsPage: View {
    let model: AppModel
    @ViewState private var permission: UNAuthorizationStatus?

    var body: some View {
        CardPage {
            if permission == .denied {
                VStack(alignment: .leading, spacing: Space.x12) {
                    Text("Turn notifications on to hear what waits for you.")
                        .type(.detail).foregroundStyle(Theme.secondary)
                    Button("Open settings") {
                        if let url = URL(string: UIApplication.openNotificationSettingsURLString) {
                            UIApplication.shared.open(url)
                        }
                    }
                    .buttonStyle(.pill)
                }
            }
            CardSection(
                title: String(localized: "Tell me when"),
                footer: String(
                    localized:
                        "Notifications come while Miniphant runs. When iOS suspends it, they wait until it is opened again."
                )
            ) {
                CardGroup {
                    toggle(
                        .waiting, .bellRing, String(localized: "Waiting"),
                        String(localized: "An agent asks something; answer from the notification"))
                    toggle(
                        .finished, .circleCheck, String(localized: "Finished"),
                        String(localized: "A turn has ended"))
                    toggle(
                        .notices, .info, String(localized: "Notices"),
                        String(localized: "Something an agent or a device wants you to see"))
                }
            }
            if !model.machines.isEmpty {
                CardSection(title: String(localized: "From")) {
                    CardGroup {
                        ForEach(model.machines) { machine in
                            SwitchRow(
                                symbol: model.ssh(of: machine) == nil ? .laptop : .server,
                                title: model.name(of: machine),
                                isOn: Binding(
                                    get: { !model.preferences.mutedMachines.contains(machine.id) },
                                    set: { model.setNotifies(machine, $0) }))
                        }
                    }
                }
            }
            CardGroup {
                Button {
                    Task {
                        await model.testNotification()
                        permission = await model.notificationAuthorization()
                    }
                } label: {
                    HStack(spacing: Space.x14) {
                        Icon(.send)
                        Text("Send a test").type(.content)
                        Spacer(minLength: 0)
                    }
                    .foregroundStyle(Theme.accent)
                    .padding(.horizontal, Space.x16)
                    .frame(minHeight: Size.row)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.cardRow)
            }
        }
        .page(String(localized: "Notifications"))
        .task { permission = await model.notificationAuthorization() }
    }

    private func toggle(
        _ kind: NotificationKind, _ symbol: Symbol, _ title: String, _ detail: String
    )
        -> some View
    {
        SwitchRow(
            symbol: symbol, title: title, detail: detail,
            isOn: Binding(
                get: { model.preferences.notified.contains(kind) },
                set: { model.setNotified(kind, $0) }))
    }
}

// MARK: - Security

private struct SecurityPage: View {
    let model: AppModel
    @ViewState private var failure: String?

    var body: some View {
        @Bindable var preferences = model.preferences
        CardPage {
            CardSection(title: String(localized: "This phone")) {
                CardGroup {
                    // A closure, because the compiler of Xcode 26.6 crashes on
                    // `set: setLock`.
                    SwitchRow(
                        symbol: AppLock.symbol, title: String(localized: "Lock the app"),
                        detail: String(localized: "Opens with \(AppLock.name) or the passcode"),
                        isOn: Binding(get: { preferences.locksApp }, set: { setLock($0) }))
                    SwitchRow(
                        symbol: .eyeOff, title: String(localized: "Hide content in notifications"),
                        detail: String(localized: "Only which session it is, not what it asks"),
                        isOn: $preferences.hidesContent)
                }
                if let failure { ErrorLine(text: failure).padding(.horizontal, Space.x16) }
            }
            CardSection(title: String(localized: "Connections")) {
                CardGroup {
                    Button {
                        model.path.append(.settings(.sshKeys))
                    } label: {
                        CardRow(
                            symbol: .keyRound, title: String(localized: "SSH keys"),
                            detail: String(localized: "Kept in the Keychain"),
                            value: RowValue(text: "\(model.keys.keys.count)")
                        ) { Leads() }
                    }
                    .buttonStyle(.cardRow)
                }
            }
        }
        .page(String(localized: "Security"))
    }

    /// Only who can open the lock may put it on or take it off.
    private func setLock(_ on: Bool) {
        Task {
            switch await AppLock.ask() {
            case .opened:
                model.preferences.locksApp = on
                failure = nil
            case .refused: failure = nil
            case .unavailable:
                failure = String(localized: "Set a passcode in Settings first, then turn this on.")
            }
        }
    }
}

private struct SshKeysPage: View {
    let model: AppModel
    @ViewState private var imports = false
    @ViewState private var failure: String?

    var body: some View {
        let made = model.keys.keys.filter(\.made)
        let imported = model.keys.keys.filter { !$0.made }
        CardPage {
            if let failure { ErrorLine(text: failure) }
            if model.keys.keys.isEmpty {
                Text("Sign in to servers with a key of this phone").type(.control)
                    .foregroundStyle(Theme.secondary)
                Button("Make a new key", action: make).buttonStyle(.pill(.primary))
            }
            if !made.isEmpty {
                CardSection(
                    title: String(localized: "Made on this phone"),
                    footer: String(
                        localized:
                            "Add this line to ~/.ssh/authorized_keys on a machine. The private half never leaves the phone."
                    )
                ) {
                    ForEach(made) { key in
                        CardGroup {
                            row(key)
                            KeyLine(key: key).padding(.horizontal, Space.x16).padding(
                                .bottom, Space.x14)
                        }
                    }
                }
            }
            if !imported.isEmpty {
                CardSection(title: String(localized: "Imported")) {
                    CardGroup { ForEach(imported) { row($0) } }
                }
            }
        }
        .page(String(localized: "SSH keys"))
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules {
                    Menu {
                        Button("Make a new key", symbol: .plus, action: make)
                        Button("Import a key", symbol: .file) { imports = true }
                    } label: {
                        IconSpot(symbol: .plus)
                    }
                    .plainMenu()
                    .accessibilityLabel("Add a key")
                }
            }
        }
        .sheet(isPresented: $imports) { ImportKeySheet(keys: model.keys) { _ in } }
    }

    private func make() {
        do {
            try model.keys.make(for: model.preferences.deviceName)
            failure = nil
        } catch {
            failure = error.userMessage
        }
    }

    private func row(_ key: SshKey) -> some View {
        let opens = model.machines(with: key).map(model.name(of:))
        return Button {
            model.path.append(.settings(.sshKey(key.id)))
        } label: {
            HStack(spacing: Space.x14) {
                Icon(.keyRound).foregroundStyle(Theme.secondary)
                HStack(spacing: Space.x6) {
                    TitleAndValue {
                        Text(verbatim: key.name).type(.content).foregroundStyle(Theme.ink)
                        RowValue(
                            text: opens.isEmpty
                                ? String(localized: "Not used") : opens.joined(separator: ", "))
                        Text(verbatim: key.shortFingerprint).type(.code)
                            .foregroundStyle(Theme.secondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Leads()
                }
            }
            .padding(.leading, Space.x16)
            .padding(.trailing, Space.x14)
            .padding(.vertical, 7)
            .frame(minHeight: Size.row)
            .contentShape(Rectangle())
        }
        .buttonStyle(.cardRow)
    }
}

/// The public half of a key, to be taken to a machine.
private struct KeyLine: View {
    let key: SshKey
    @ViewState private var copied = 0

    var body: some View {
        VStack(spacing: Space.x10) {
            Text(verbatim: key.line).type(.code).foregroundStyle(Theme.ink)
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
                .padding(.horizontal, Space.x12)
                .padding(.vertical, Space.x10)
                .background(Theme.code, in: RoundedRectangle(cornerRadius: Radius.control))
            HStack(spacing: Space.x8) {
                Button {
                    UIPasteboard.general.string = key.line
                    copied += 1
                } label: {
                    HStack(spacing: Space.x8) {
                        Icon(copied > 0 ? .check : .copy, size: 18)
                        Text(copied > 0 ? "Copied" : "Copy")
                    }
                }
                .buttonStyle(.pill(.standard, height: Size.smallButton))
                .sensoryFeedback(.success, trigger: copied)
                ShareLink(item: key.line) {
                    HStack(spacing: Space.x8) {
                        Icon(.share, size: 18)
                        Text("Share")
                    }
                }
                .buttonStyle(.pill(.standard, height: Size.smallButton))
            }
        }
    }
}

/// One key: its public half, what it opens, and forgetting it.
private struct SshKeyPage: View {
    let model: AppModel
    let key: SshKey
    @ViewState private var deletes = false

    var body: some View {
        let opens = model.machines(with: key)
        CardPage {
            CardGroup {
                VStack(alignment: .leading, spacing: Space.x12) {
                    Text(verbatim: key.fingerprint).type(.code).foregroundStyle(Theme.secondary)
                        .textSelection(.enabled)
                    KeyLine(key: key)
                }
                .padding(Space.x16)
            }
            if !opens.isEmpty {
                CardSection(title: String(localized: "Machines")) {
                    CardGroup {
                        ForEach(opens) { CardRow(symbol: .server, title: model.name(of: $0)) }
                    }
                }
            }
            CardGroup {
                Button {
                    deletes = true
                } label: {
                    CardRow(
                        symbol: .trash, title: String(localized: "Delete this key"),
                        destructive: true)
                }
                .buttonStyle(.cardRow)
                .modifier(asksToDelete(at: true))
            }
        }
        .page(key.name)
        .modifier(asksToDelete(at: false))
    }

    private func asksToDelete(at control: Bool) -> AsksToDelete {
        AsksToDelete(isAsked: $deletes, at: control) {
            model.path.removeAll { $0 == .settings(.sshKey(key.id)) }
            model.keys.remove(key)
        }
    }
}

private struct AsksToDelete: ViewModifier {
    @Binding var isAsked: Bool
    let at: Bool
    let delete: () -> Void

    func body(content: Content) -> some View {
        content.asks("Delete this key", isPresented: $isAsked, at: at) {
            Button("Delete this key", role: .destructive, action: delete)
        } message: {
            Text("Machines that know only this key no longer let this phone in.")
        }
    }
}

/// Takes a private key from a file or the clipboard.
struct ImportKeySheet: View {
    let keys: KeyRing
    let imported: (SshKey) -> Void
    @Environment(\.dismiss) private var dismiss
    @ViewState private var name = ""
    @ViewState private var key = ""
    @ViewState private var passphrase = ""
    @ViewState private var isLocked = false
    @ViewState private var picks = false
    @ViewState private var busy = false
    @ViewState private var failure: String?

    var body: some View {
        VStack(spacing: Space.x14) {
            SheetHeader(title: String(localized: "Import a key"), close: { dismiss() }) {
                Icon(.keyRound).foregroundStyle(Theme.secondary)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x14) {
                    LabelledField(label: "Name") { TextField(text: $name) { Text(verbatim: "") } }
                    LabelledField(label: "Private key") {
                        HStack(spacing: 0) {
                            // Never shown: only whether there is one.
                            SecureField(text: $key) {
                                Text(verbatim: "-----BEGIN…").foregroundStyle(Theme.tertiary)
                            }
                            IconButton(.clipboardPaste, "Paste", size: 20) {
                                if let text = UIPasteboard.general.string { key = text }
                            }
                            .padding(.trailing, -Space.x12)
                        }
                    }
                    Button("Choose a file") { picks = true }.buttonStyle(.pill)
                    if isLocked {
                        LabelledField(label: "Passphrase") {
                            SecureField(text: $passphrase) { Text(verbatim: "") }
                        }
                    }
                    if let failure { ErrorLine(text: failure) }
                    Button("Import", action: take).buttonStyle(.pill(.primary))
                        .disabled(key.isEmpty || busy || isLocked && passphrase.isEmpty)
                }
                .padding(.horizontal, Space.x16)
                .padding(.bottom, Space.x16)
            }
        }
        .sheetPage(detents: [.large])
        .fileImporter(isPresented: $picks, allowedContentTypes: [.item, .data, .text]) { result in
            guard case .success(let url) = result else { return }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            // No key is anywhere near that long.
            guard let data = try? Data(contentsOf: url), data.count < 64 * 1024,
                let text = String(data: data, encoding: .utf8)
            else {
                failure = SshKeyError.NotAKey.sentence
                return
            }
            key = text
            if name.isEmpty { name = url.deletingPathExtension().lastPathComponent }
        }
        .onChange(of: key) {
            isLocked = false
            failure = nil
        }
    }

    private func take() {
        busy = true
        Task {
            defer { busy = false }
            do {
                let written = name.trimmingCharacters(in: .whitespacesAndNewlines)
                let added = try await keys.add(
                    named: written.isEmpty ? String(localized: "Key") : written, key: key,
                    passphrase: isLocked ? passphrase : nil)
                key = ""
                passphrase = ""
                imported(added)
                dismiss()
            } catch let error as SshKeyError {
                if error == .Locked { isLocked = true }
                failure = error.sentence
            } catch {
                failure = error.userMessage
            }
        }
    }
}

// MARK: - About

private struct AboutPage: View {
    let model: AppModel
    @Environment(\.openURL) private var openURL

    var body: some View {
        CardPage {
            VStack(spacing: 0) {
                Icon(.miniphant, size: 72).foregroundStyle(Theme.ink).padding(.bottom, Space.x12)
                Text(verbatim: "Miniphant").type(.headline).foregroundStyle(Theme.ink)
                Text("\(appVersion) · protocol \(String(protocolVersion()))").type(.control)
                    .monospacedDigit().foregroundStyle(Theme.secondary)
            }
            .frame(maxWidth: .infinity)
            .padding(.top, Space.x20)
            .accessibilityElement(children: .combine)
            CardSection(
                footer: String(localized: "The marks of the agents belong to their owners.")
            ) {
                CardGroup {
                    Button {
                        openURL(URL(string: "https://github.com/shohei81/miniphant")!)
                    } label: {
                        CardRow(symbol: .codeXml, title: String(localized: "Source code")) {
                            Icon(.externalLink, size: 18).foregroundStyle(Theme.tertiary)
                        }
                    }
                    Button {
                        model.path.append(.settings(.licences))
                    } label: {
                        CardRow(symbol: .scale, title: String(localized: "Licences")) { Leads() }
                    }
                    Button {
                        model.path.append(.settings(.log))
                    } label: {
                        CardRow(
                            symbol: .logs, title: String(localized: "Connection log"),
                            detail: String(localized: "What to send along when something fails")
                        ) { Leads() }
                    }
                }
                .buttonStyle(.cardRow)
            }
        }
        .page(String(localized: "About"))
    }
}

private struct LogPage: View {
    let log: ConnectionLog

    var body: some View {
        VStack(spacing: 0) {
            if log.entries.isEmpty { EmptyLine(text: "No entries") }
            RowList(rows: log.entries.reversed(), most: Size.form) { entry in
                VStack(alignment: .leading, spacing: 0) {
                    HStack {
                        Text(verbatim: entry.machine).type(.captionStrong).foregroundStyle(
                            Theme.ink)
                        Spacer(minLength: 0)
                        Text(entry.at, format: .dateTime.hour().minute().second())
                            .type(.caption).monospacedDigit().foregroundStyle(Theme.tertiary)
                    }
                    Text(verbatim: entry.text).type(.caption).foregroundStyle(Theme.secondary)
                        .textSelection(.enabled)
                }
                .padding(.vertical, Space.x4)
            }
        }
        .page(String(localized: "Connection log"))
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules {
                    CopyIcon(text: log.text, label: "Copy the log")
                        .frame(width: Size.iconButton, height: Size.iconButton)
                }
                .opacity(log.entries.isEmpty ? 0 : 1)
            }
        }
    }
}
