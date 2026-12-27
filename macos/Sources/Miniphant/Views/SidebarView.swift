import DeviceRules
import HubSession
import LayoutRules
import MphantFFI
import SwiftUI
import UsageRules

/// The sessions by machine, as the desk lists them; below them what agents
/// wanted the user to see and what is left of the engines' usage windows.
struct SidebarView: View {
    let model: AppModel
    @Environment(\.appLanguage) private var lang

    var body: some View {
        let right = model.desk.shown.sidebar.right
        let usable = model.machines.contains { $0.state == .connected && $0.control }
        VStack(spacing: Space.x10) {
            VStack(spacing: 0) {
                CommandRow(
                    model: model, icon: .plus, title: lang.t("New session", "新規セッション"),
                    command: "agent.new", usable: usable)
                CommandRow(
                    model: model, icon: .history,
                    title: lang.t("Earlier conversations", "以前の会話"), command: "session.resume",
                    usable: usable)
            }
            SessionList(model: model)
            if !model.notices.isEmpty { NoticeList(model: model) }
            if model.showsUsage { UsageFooter(model: model) }
            VStack(spacing: 0) {
                if model.desk.shown.sidebar.addPhone {
                    CommandRow(
                        model: model, icon: .smartphone,
                        title: lang.t("Add a phone", "スマートフォンを追加"), command: "device.add")
                }
                CommandRow(
                    model: model, icon: .settings, title: lang.t("Settings", "設定"),
                    command: "app.settings")
            }
        }
        .padding(.horizontal, Space.x10)
        .padding(.top, Size.strip - Size.titleBar)
        .padding(.bottom, Space.x10)
        .contentShape(Rectangle())
        .onTapGesture { model.desk.click(.sidebar) }
        .contextMenu {
            MenuButton(.sidebar, lang.t("Hide sidebar", "サイドバーを隠す")) {
                model.desk.run("sidebar.toggle")
            }
            MenuButton(
                right ? .sidebar : .sidebarRight,
                right
                    ? lang.t("Move the sidebar to the left", "サイドバーを左に移す")
                    : lang.t("Move the sidebar to the right", "サイドバーを右に移す")
            ) { model.desk.run("sidebar.side") }
        }
        // At the end that is nearer to the windows.
        .overlay(alignment: right ? .topLeading : .topTrailing) {
            IconButton(
                icon: right ? .sidebarRight : .sidebar,
                label: lang.t("Hide sidebar", "サイドバーを隠す")
            ) {
                model.desk.run("sidebar.toggle")
            }
            .focusable(false)
            .padding(.horizontal, Space.x12)
            .frame(height: Size.strip)
            .offset(y: -Size.titleBar)
        }
    }
}

/// A row that does something, with its keys at the right.
private struct CommandRow: View {
    let model: AppModel
    let icon: Glyph
    let title: String
    let command: String
    var usable = true
    @Environment(\.theme) private var theme

    var body: some View {
        let keys = model.desk.commands.first { $0.name == command }?.shown.first
        Button {
            model.desk.run(command)
        } label: {
            HStack(spacing: Space.x8) {
                Icon(icon)
                    .foregroundStyle(theme.secondary)
                    .frame(width: Size.iconSlot)
                Text(title)
                    .text(.name)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let keys { KeyLabel(keys: keys) }
            }
        }
        .buttonStyle(RowStyle())
        .focusable(false)
        .disabled(!usable)
        .opacity(usable ? 1 : Strength.dimmed)
        .accessibilityLabel(title)
    }
}

private struct SessionList: View {
    let model: AppModel
    @Environment(\.appLanguage) private var lang

    var body: some View {
        let sidebar = model.desk.shown.sidebar
        let listed = Dictionary(grouping: sidebar.listed, by: \.session.machine)
        let front = model.desk.shown.windows.first(where: \.focused).flatMap {
            $0.view.session
        }
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(model.machines) { machine in
                        let rows = listed[machine.id.uuidString] ?? []
                        // A filter hides machines without a match.
                        if sidebar.filter.isEmpty || !rows.isEmpty {
                            header(machine)
                            MachineNotice(model: model, machine: machine)
                            if machine.state == .connected, machine.sessions.isEmpty {
                                ListNote(lang.t("No sessions", "セッションがありません"))
                            }
                            ForEach(rows, id: \.session) { row in
                                let ref = row.session
                                if let session = machine.session(id: ref.session) {
                                    SessionRow(
                                        model: model, session: session, row: row,
                                        selected: ref == front,
                                        here: sidebar.focused && ref == sidebar.cursor,
                                        dimmed: machine.state != .connected,
                                        end: machine.state == .connected && machine.control
                                            ? { model.desk.click(.end(session: ref)) } : nil
                                    ) { split in
                                        model.desk.click(.session(session: ref, split: split))
                                    }
                                    .contextMenu { menu(row, on: machine) }
                                    .id(ref)
                                }
                            }
                        }
                    }
                    if !sidebar.filter.isEmpty, sidebar.listed.isEmpty {
                        ListNote(lang.t("No matching sessions", "一致するセッションがありません"))
                    }
                }
                .overlayScrollers()
            }
            .clipped()
            .focusable(false)
            .onChange(of: sidebar.cursor) { _, cursor in
                if sidebar.focused, let cursor { proxy.scrollTo(cursor) }
            }
        }
        .accessibilityLabel(lang.t("Sessions", "セッション"))
    }

    @ViewBuilder
    private func menu(_ row: DeskListed, on machine: HubSession) -> some View {
        let ref = row.session
        MenuButton(.columns, lang.t("Open Beside", "横に開く")) {
            model.desk.click(.session(session: ref, split: true))
        }
        Divider()
        MenuButton(.pencil, lang.t("Rename…", "名前を変更…")) {
            model.desk.click(.session(session: ref, split: false))
            model.desk.run("session.rename")
        }
        .disabled(!machine.control)
        MenuButton(.pin, row.pinned ? lang.t("Unpin", "ピンを外す") : lang.t("Pin", "ピン留め")) {
            model.desk.click(.pin(session: ref))
        }
        .disabled(!machine.control)
        MenuButton(.x, lang.t("End Session", "セッションを終了")) {
            model.desk.click(.end(session: ref))
        }
        .disabled(!machine.control)
        MenuButton(.undo, lang.t("Open What Ended Last Again", "最後に終了したものを開き直す")) {
            model.desk.run("session.reopen")
        }
    }

    /// The machine's name above its rows, only when there is more than one
    /// machine to tell apart or this one cannot be reached.
    @ViewBuilder
    private func header(_ machine: HubSession) -> some View {
        if model.machines.count > 1 || machine.state != .connected {
            MachineHeader(model: model, machine: machine)
                .contextMenu { MachineActions(model: model, machine: machine) }
        }
    }
}

/// The name of a machine over its sessions and, when it cannot be reached,
/// since when.
private struct MachineHeader: View {
    let model: AppModel
    let machine: HubSession
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        let here = model.isThisMac(machine)
        HStack(spacing: Space.x8) {
            Icon(
                here ? .laptop : .server,
                label: here
                    ? lang.t("This Mac", "このMac") : lang.t("Another machine", "別のマシン")
            )
            .frame(width: Size.iconSlot)
            HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                Text(machine.name)
                    .text(.label)
                    .lineLimit(1)
                    .layoutPriority(1)
                if model.isSilent(machine), let silent = model.trouble(of: machine, in: lang) {
                    Text(silent)
                        .text(.detail)
                        .foregroundStyle(theme.secondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if model.trouble(of: machine, in: lang) != nil {
                Icon(.wifiOff, size: Size.smallIcon, label: lang.t("Not reachable", "接続できません"))
            }
        }
        .foregroundStyle(theme.tertiary)
        .padding(.horizontal, Space.x10)
        .padding(.top, Space.x10)
        .frame(height: 36)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// What can be done with a machine, in its menu and in the menu bar.
struct MachineActions: View {
    let model: AppModel
    let machine: HubSession

    var body: some View {
        // The menu bar has no environment of the window's.
        let lang = model.language.resolved
        MenuButton(.activity, lang.t("Check Connection…", "接続を確認…")) {
            model.checking = machine
        }
        let device = model.device(of: machine)
        MenuButton(.pencil, lang.t("Rename…", "名前を変更…")) {
            model.renaming = device.map { .device($0) } ?? .machine(machine)
        }
        if let device {
            Divider()
            MenuButton(.trash, lang.t("Remove…", "削除…")) { model.removing = device }
        }
    }
}

/// A session: the mark of its agent, its name, quietly what it is called, a
/// pin when it is pinned, and one trailing mark or the age of what it last
/// did. A second line only for what matters now: what it asks, or what it
/// does.
private struct SessionRow: View {
    let model: AppModel
    let session: Session
    let row: DeskListed
    /// The focused window shows it.
    let selected: Bool
    /// The sidebar's cursor is on it.
    let here: Bool
    /// Its machine cannot be reached.
    let dimmed: Bool
    /// Ends it; nil where this Mac may not.
    let end: (() -> Void)?
    let open: (_ split: Bool) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme
    @ViewState private var hovered = false

    var body: some View {
        HStack(alignment: .top, spacing: Space.x8) {
            AgentMark(icon: row.icon)
                .foregroundStyle(selected || here ? theme.ink : theme.secondary)
                .frame(width: Size.iconSlot, height: TextStyle.name.lineHeight)
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Space.x8) {
                    HStack(alignment: .firstTextBaseline, spacing: Space.x8) {
                        Text(session.name)
                            .text(.name)
                            .lineLimit(1)
                            .layoutPriority(1)
                        Text(detail)
                            .text(.detail)
                            .foregroundStyle(theme.tertiary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    if row.pinned {
                        Icon(.pin, size: Size.smallIcon)
                            .foregroundStyle(theme.tertiary)
                    }
                    if row.subagents > 0 {
                        HStack(spacing: Space.x2) {
                            Icon(.bot, size: Size.smallIcon)
                            Text("\(row.subagents)").text(.detail).monospacedDigit()
                        }
                        .foregroundStyle(theme.tertiary)
                        .fixedSize()
                    }
                    trailing
                        .frame(width: Size.rowSlot, alignment: .trailing)
                }
                if let note = row.note {
                    Text(note)
                        .text(.detail)
                        .monospacedDigit()
                        .foregroundStyle(theme.secondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
        }
        .padding(.top, 5)
        .padding(.bottom, row.note == nil ? 5 : 6)
        .rowFace(selected: selected, chosen: here)
        .opacity(dimmed ? Strength.dimmed : 1)
        .onTapGesture { open(NSEvent.modifierFlags.contains(.command)) }
        .onHover { hovered = $0 }
        .help(
            [session.title, session.cwd, session.branch, changes].compactMap { $0 }
                .joined(separator: "\n")
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            [session.id, session.name, session.agent ?? lang.t("shell", "シェル"), detail]
                .filter { !$0.isEmpty }.joined(separator: ", ")
        )
        .accessibilityValue(
            [
                row.pinned ? lang.t("pinned", "ピン留め") : "",
                Mark(session.status).label(in: lang), crew, row.note ?? "",
            ].filter { !$0.isEmpty }
                .joined(separator: ", ")
        )
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { open(false) }
        .accessibilityAction(named: endWords) { end?() }
    }

    private var endWords: String { lang.t("End session", "セッションを終了") }

    /// What tells sessions of the same name apart: their number, and what the
    /// terminal is called, which is what the agent works on.
    private var detail: String {
        let title = session.title.flatMap { $0 == session.name ? nil : $0 }
        return [row.mark, title].compactMap { $0 }.joined(separator: " ")
    }

    private var crew: String {
        switch row.subagents {
        case 0: ""
        case 1: lang.t("1 subagent", "サブエージェント 1")
        case let count: lang.t("\(count) subagents", "サブエージェント \(count)")
        }
    }

    private var changes: String? {
        guard let added = row.added, let removed = row.removed else { return nil }
        return "+\(added) −\(removed)"
    }

    @ViewBuilder private var trailing: some View {
        let mark = Mark(session.status)
        if hovered, let end {
            Button(action: end) {
                Icon(.x, size: Size.smallIcon)
                    .foregroundStyle(theme.secondary)
                    .frame(width: Space.x18, height: Space.x18)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .focusable(false)
            .help(endWords)
        } else if mark != .none {
            MarkView(mark: mark)
        } else if let at = session.activeAt {
            AgeText(model: model, at: at)
        }
    }
}

/// How long ago that was. A view of its own, so that a minute draws nothing
/// else of its row.
private struct AgeText: View {
    let model: AppModel
    let at: UInt64
    @Environment(\.theme) private var theme

    var body: some View {
        Text(Age.text(seconds: model.now.timeIntervalSince1970 - Double(at)))
            .text(.detail)
            .foregroundStyle(theme.tertiary)
            .lineLimit(1)
            .fixedSize()
    }
}

extension Mark {
    init(_ status: SessionStatus) {
        self =
            switch status {
            case .working: .working
            case .blocked: .attention
            case .done: .unseen
            case .idle, .unknown: .none
            }
    }
}

extension AppModel {
    /// Why nothing goes to a machine now, in quiet plain words; `nil` while it
    /// is connected or about to be. What the system said is behind Check.
    func trouble(of machine: HubSession, in lang: AppLanguage.ResolvedLanguage) -> String? {
        let name = machine.name
        if let kept = kept[machine.id] { return kept.sentence(japanese: lang == .ja) }
        if isSilent(machine) {
            return noAnswerText(
                since: answeredAt[machine.id], now: now, japanese: lang == .ja)
        }
        return switch machine.state {
        case .connected, .connecting, .retrying: nil
        case .hubStopped:
            lang.t("Miniphant is not running there", "接続先でMiniphantが動いていません")
        case .outdated:
            lang.t(
                "Miniphant on \(name) is too old. Update it there.",
                "\(name)のMiniphantが古すぎます。接続先で更新してください。")
        case .needsPerson:
            lang.t("\(name) wants you to sign in", "\(name)へのサインインが必要です")
        case .rejected:
            lang.t("\(name) no longer knows this Mac", "\(name)にこのMacが登録されていません")
        case .loginMissing:
            mayBringOver(machine)
                ? lang.t(
                    "The login for \(name) is still in the Keychain, which Miniphant no longer uses",
                    "\(name)のログイン情報が、Miniphantが使わなくなったキーチェーンに残っています")
                : lang.t("There is no login for \(name)", "\(name)のログイン情報がありません")
        case .loginOutdated:
            lang.t(
                "Connect to \(name) once more: machines now find each other by themselves",
                "マシンどうしが自動でつながるようになりました。\(name)にもう一度接続してください")
        case .untrusted:
            lang.t("This is not the machine you added", "追加したマシンと異なります")
        case .hostRefused, .hostKeyChanged, .signInRefused:
            lang.t(
                "\(name) shows another SSH host key than before",
                "\(name)のSSHホスト鍵が以前と異なります")
        }
    }
}

/// What a machine lists above its sessions while its hub cannot be used;
/// nothing when it can.
private struct MachineNotice: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession

    var body: some View {
        if model.isSilent(machine) {
            // Its name says it already.
            EmptyView()
        } else if machine.state == .connecting, model.kept[machine.id] == nil {
            LoadingLine(text: lang.t("Connecting", "接続中"))
                .padding(.horizontal, Space.x10)
                .padding(.vertical, Space.x6)
        } else if let trouble = model.trouble(of: machine, in: lang) {
            VStack(alignment: .leading, spacing: 0) {
                ListNote(trouble)
                MachineRemedy(model: model, machine: machine)
                    .padding(.horizontal, Space.x10)
                    .padding(.bottom, Space.x6)
            }
            // Under the machine's name.
            .padding(.leading, Size.iconSlot + Space.x8)
        }
    }
}

/// What agents and devices wanted the user to see now, until it is seen.
private struct NoticeList: View {
    let model: AppModel
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    private static let shown = 3

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x4) {
            HStack(spacing: Space.x8) {
                Icon(.bell)
                    .frame(width: Size.iconSlot)
                    .foregroundStyle(theme.secondary)
                DetailText(lang.t("Notifications", "通知"), style: .label)
                Spacer()
                Button(lang.t("Clear", "消去")) { model.dismissNotices() }
                    .buttonStyle(.pill(.plain, height: Space.x20))
                    .focusable(false)
            }
            ForEach(model.notices.prefix(Self.shown)) { shown in
                Button {
                    model.open(shown)
                } label: {
                    VStack(alignment: .leading, spacing: 0) {
                        Text(shown.notice.title).text(.detail, .semibold).lineLimit(1)
                        if !shown.notice.body.isEmpty {
                            DetailText(shown.notice.body).lineLimit(2)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(Space.x8)
                    .background(theme.card, in: RoundedRectangle(cornerRadius: Radius.row))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .focusable(false)
                .help("\(shown.notice.title)\n\(shown.notice.body)")
            }
            if model.notices.count > Self.shown {
                let more = model.notices.count - Self.shown
                DetailText(lang.t("\(more) more", "ほか\(more)件"))
            }
        }
        .padding(.horizontal, Space.x4)
    }
}

/// What is left of the engines' usage windows: a thin bar for each.
private struct UsageFooter: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        let connected = model.machines.filter { $0.state == .connected }
        let asked = model.windowShown ? connected : []
        VStack(alignment: .leading, spacing: Space.x10) {
            ForEach(connected) { machine in
                ForEach(machine.usage, id: \.engine) { engine in
                    HStack(alignment: .top, spacing: Space.x8) {
                        AgentMark(
                            icon: agentIcon(harness: engine.engine), size: Size.smallIcon
                        )
                        .padding(.top, 1)
                        .frame(width: Size.iconSlot)
                        ForEach(Array(engine.meters.enumerated()), id: \.offset) { _, meter in
                            usage(of: meter)
                        }
                    }
                    .help(facts(engine, on: machine))
                }
            }
        }
        .foregroundStyle(theme.tertiary)
        .padding(.horizontal, Space.x10)
        .task(id: asked.map(\.id)) { await model.usage.watch(asked) }
    }

    private func usage(of meter: UsageMeter) -> some View {
        let left = Self.left(of: meter)
        let color = left <= 5 ? theme.danger : left <= 20 ? theme.attention : theme.secondary
        return VStack(alignment: .leading, spacing: Space.x4) {
            Text("\(name(of: meter)) · \(left) %")
                .text(.detail)
                .monospacedDigit()
                .lineLimit(1)
            GeometryReader { room in
                Capsule().fill(theme.pressed).overlay(alignment: .leading) {
                    Capsule().fill(color).frame(width: room.size.width * CGFloat(left) / 100)
                }
            }
            .frame(height: 3)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(
            lang.t("\(name(of: meter)): \(left) % left", "\(name(of: meter)): 残り\(left)%"))
    }

    private static func left(of meter: UsageMeter) -> Int { max(0, 100 - Int(meter.usedPercent)) }

    private func name(of meter: UsageMeter) -> String {
        usageWindowName(meter, words: lang == .ja ? .japanese : .english)
    }

    /// In words, with when each window starts over.
    private func facts(_ engine: EngineUsage, on machine: HubSession) -> String {
        let head = usageEngineName(engine.engine)
        let lines = engine.meters.map { meter in
            let left = Self.left(of: meter)
            let line = lang.t(
                "\(name(of: meter)): \(left) % left", "\(name(of: meter)): 残り\(left)%")
            guard let reset = meter.resetsAt else { return line }
            let at = time(Date(timeIntervalSince1970: TimeInterval(reset)))
            return line + lang.t(", starts over \(at)", "（\(at)にリセット）")
        }
        return ([model.machines.count > 1 ? "\(head) · \(machine.name)" : head] + lines)
            .joined(separator: "\n")
    }

    private func time(_ date: Date) -> String {
        let locale = Locale(identifier: lang == .ja ? "ja_JP" : "en_US")
        let style: Date.FormatStyle =
            Calendar.current.isDateInToday(date)
            ? .dateTime.hour().minute() : .dateTime.weekday().hour().minute()
        return date.formatted(style.locale(locale))
    }
}

extension EngineUsage {
    var meters: [UsageMeter] {
        windows.map {
            UsageMeter(
                minutes: $0.minutes, models: $0.models, usedPercent: $0.usedPercent,
                resetsAt: $0.resetsAt)
        }
    }
}

/// A line of the list that is not a row: why there are none, or what is
/// wrong with the machine.
private struct ListNote: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        DetailText(text)
            .lineLimit(4)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Space.x10)
            .padding(.vertical, Space.x6)
    }
}
