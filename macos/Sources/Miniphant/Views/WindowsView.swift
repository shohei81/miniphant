import HubSession
import LayoutRules
import MphantFFI
import SwiftUI

/// Beside the sidebar: the tabs, the windows of the current one with the
/// lines between them, and the status line, as the desk lays them out.
struct WindowsView: View {
    let model: AppModel

    var body: some View {
        desk
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(KeyboardHolderView(holder: model.desk.keyboard))
    }

    @ViewBuilder private var desk: some View {
        let desk = model.desk
        let shown = desk.shown
        let setsUp = model.agents.setUp != nil
        VStack(spacing: 0) {
            if model.welcoming {
                WelcomeView(model: model)
            } else {
                windows
            }
            DeskStatusView(
                status: setsUp ? Self.setUp(model.language.resolved) : shown.status,
                mode: setsUp ? .program : shown.mode, prompt: shown.prompt,
                detailIcon: shown.sidebar.focused
                    ? nil : shown.windows.first(where: \.focused)?.view.icon,
                onType: desk.typed, key: desk.keys(of:),
                onRun: { setsUp ? model.closeSetUp() : desk.run($0) })
        }
        .overlay(alignment: .bottom) {
            if !shown.hints.isEmpty {
                DeskHintsView(hints: shown.hints).padding(.bottom, DeskStatusView.height)
            }
        }
    }

    /// While an agent's own program stands over the windows.
    private static func setUp(_ lang: AppLanguage.ResolvedLanguage) -> DeskStatusLine {
        DeskStatusLine(
            mode: "PROGRAM", agent: nil, icon: nil, machine: nil, name: "", number: nil, detail: "",
            branch: nil, added: nil, removed: nil, pending: "", ruler: "", waiting: 0,
            waitingKey: "",
            moment: [
                DeskMomentKey(
                    shown: "⌃w c", text: lang.t("close", "閉じる"),
                    command: "window.close", back: true)
            ], message: nil)
    }

    @ViewBuilder private var windows: some View {
        let desk = model.desk
        let shown = desk.shown
        VStack(spacing: 0) {
            if shown.tabs.count > 1 {
                DeskTabBar(
                    tabs: shown.tabs, before: shown.tabsBefore, after: shown.tabsAfter,
                    onRoom: desk.setTabsRoom,
                    onSelect: { desk.click(.tab(index: UInt32($0))) },
                    onClose: { desk.click(.closeTab(index: UInt32($0))) })
            }
            GeometryReader { area in
                ZStack(alignment: .topLeading) {
                    ForEach(shown.windows, id: \.id) { window in
                        WindowView(model: model, window: window)
                            .frame(width: window.frame.width, height: window.frame.height)
                            .clipped()
                            .offset(x: window.frame.x, y: window.frame.y)
                        if let head = window.head, let page = window.page {
                            PageHeadView(
                                model: model, window: window, head: head, page: page,
                                marked: shown.windows.count > 1 && shown.hasKeyboard(window)
                            )
                            .frame(width: head.frame.width, height: head.frame.height)
                            .offset(x: head.frame.x, y: head.frame.y)
                        } else if let head = window.head {
                            DeskHeadView(
                                head: head, icon: window.view.icon, focused: window.focused,
                                marked: shown.windows.count > 1 && shown.hasKeyboard(window),
                                onBack: { desk.click(.back(window: window.id)) },
                                onFocus: {
                                    desk.click(.window(window: window.id, part: window.part))
                                },
                                onSplit: { below in
                                    if below {
                                        desk.click(.window(window: window.id, part: window.part))
                                        desk.run("window.split")
                                    } else {
                                        desk.click(.split(window: window.id))
                                    }
                                },
                                onClose: { desk.click(.closeWindow(window: window.id)) }
                            )
                            .frame(width: head.frame.width, height: head.frame.height)
                            .offset(x: head.frame.x, y: head.frame.y)
                        }
                    }
                    ForEach(shown.dividers, id: \.id) { divider in
                        DividerView(desk: desk, divider: divider)
                    }
                    if let picker = shown.picker,
                        let window = shown.windows.first(where: { $0.id == picker.window })
                    {
                        WindowPicker(model: model, picker: picker, place: window.place)
                    }
                }
                .frame(
                    width: area.size.width, height: area.size.height, alignment: .topLeading
                )
                .coordinateSpace(.named(DividerView.space))
                .onChange(of: area.size, initial: true) { desk.setArea(area.size) }
                .onChange(of: area.frame(in: .global).origin, initial: true) { desk.corner = $1 }
            }
        }
    }
}

private struct KeyboardHolderView: NSViewRepresentable {
    let holder: KeyboardHolder

    func makeNSView(context: Context) -> KeyboardHolder { holder }
    func updateNSView(_ view: KeyboardHolder, context: Context) {}
}

/// The line between two windows: a hairline to see, wider to grab. A double
/// click shares the space evenly.
private struct DividerView: View {
    static let space = "windows"

    let desk: DeskModel
    let divider: DeskDivider
    @Environment(\.theme) private var theme

    var body: some View {
        let frame = divider.frame
        let upright = divider.upright
        let width = upright ? max(Size.dividerGrip, frame.width) : frame.width
        let height = upright ? frame.height : max(Size.dividerGrip, frame.height)
        ZStack {
            Color.clear.contentShape(Rectangle())
            Rectangle()
                .fill(theme.line)
                .frame(width: upright ? Size.line : nil, height: upright ? nil : Size.line)
        }
        .frame(width: width, height: height)
        .background(ResizeCursor(upright: upright))
        .offset(
            x: frame.x + (frame.width - width) / 2, y: frame.y + (frame.height - height) / 2
        )
        .gesture(
            DragGesture(minimumDistance: 1, coordinateSpace: .named(Self.space))
                .onChanged { drag in
                    let area = divider.area
                    let extent = upright ? area.width : area.height
                    let at = upright ? drag.location.x - area.x : drag.location.y - area.y
                    guard extent > 0 else { return }
                    desk.click(.divider(id: divider.id, ratio: at / extent))
                }
        )
        .onTapGesture(count: 2) { desk.click(.equalize) }
        .accessibilityHidden(true)
    }
}

/// The pointer's look over a line that can be dragged. It stands behind what
/// takes the drag, as AppKit shows no cursor of a view that clicks pass.
struct ResizeCursor: NSViewRepresentable {
    let upright: Bool

    func makeNSView(context: Context) -> ResizeCursorView { ResizeCursorView() }

    func updateNSView(_ view: ResizeCursorView, context: Context) {
        view.cursor = upright ? .resizeLeftRight : .resizeUpDown
    }
}

final class ResizeCursorView: NSView {
    fileprivate var cursor = NSCursor.resizeLeftRight {
        didSet { if cursor != oldValue { window?.invalidateCursorRects(for: self) } }
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: cursor)
    }
}

/// One window: a session's terminal or conversation, a text, or the keys
/// that start something.
private struct WindowView: View {
    let model: AppModel
    let window: DeskWindow
    @Environment(\.appLanguage) private var lang

    var body: some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .accessibilityElement(children: .contain)
    }

    @ViewBuilder private var content: some View {
        if isConversation {
            ConversationWindow(model: model, window: window)
        } else if window.starting || window.problem != nil {
            empty
        } else {
            switch window.view {
            case .empty:
                empty
            case .session(let session, _):
                if window.frozen {
                    text(
                        lang.t("The terminal's text", "ターミナルのテキスト"),
                        face: SessionRef(session).flatMap {
                            model.desk.terminal(of: window.id, session: $0)?.face
                        })
                } else {
                    TerminalWindow(model: model, window: window, session: session)
                }
            case .files: text(lang.t("Files", "ファイル"))
            case .file(let session, let path):
                if PictureWindow.shows(path),
                    let pictures = SessionRef(session).flatMap(model.pictures)
                {
                    PictureWindow(
                        path: path, pictures: pictures,
                        save: { model.desk.save(path, of: session) }
                    )
                    .contentShape(Rectangle())
                    .simultaneousGesture(
                        TapGesture().onEnded {
                            model.desk.click(.window(window: window.id, part: .reading))
                        })
                } else {
                    text(path)
                }
            case .diff: text(lang.t("Changes", "差分"))
            case .execution, .subagent:
                if let session = window.view.conversation {
                    ReadingWindow(
                        model: model, window: window, session: session,
                        execution: window.view.session == session)
                }
            case .help: text(lang.t("Commands and keys", "コマンドとキー"))
            case .overview: text(lang.t("Overview", "一覧"))
            case .diagnosis: diagnosis
            case .subagents: text(lang.t("Subagents", "サブエージェント"))
            case .page:
                if let page = window.page {
                    PageWindow(model: model, window: window, page: page)
                }
            }
        }
    }

    /// Also while its agent is on its way: what it is to do can be written.
    private var isConversation: Bool {
        if window.starting { return window.composer != nil }
        if case .session(_, true) = window.view { return !window.frozen && window.problem == nil }
        return false
    }

    private var diagnosis: some View {
        VStack(alignment: .trailing, spacing: 0) {
            Button(lang.t("Copy", "コピー")) {
                model.desk.click(.window(window: window.id, part: .reading))
                model.desk.run("read.copy_all")
            }
            .buttonStyle(.pill)
            .help(lang.t("Copy the whole text", "テキスト全体をコピー"))
            .padding(Space.x8)
            text(lang.t("Diagnostics", "診断"))
        }
    }

    private func text(_ label: String, face: TerminalFace? = nil) -> some View {
        let desk = model.desk
        return DeskTextView(
            count: Int(window.lines), wraps: window.wrap && face == nil, top: Int(window.top),
            cursor: window.cursor,
            focused: desk.shown.hasKeyboard(window), revision: desk.revision,
            lines: { desk.lines(window.id, $0) },
            onClick: { line, column, extend in
                desk.click(
                    .text(
                        window: window.id, line: UInt32(clamping: line),
                        column: UInt32(clamping: column), extend: extend))
            },
            onOpen: { desk.run("read.open") },
            onView: { desk.setView(window.id, top: $0, rows: $1) }, label: label, face: face)
    }

    /// What a window without anything in it offers, with its keys.
    private static let offered = [
        "agent.new", "session.resume", "session.find", "terminal.new", "waiting.next",
        "help.keys",
    ]

    private var empty: some View {
        let desk = model.desk
        let commands = Self.offered.compactMap { name in
            desk.commands.first { $0.name == name && !$0.keys.isEmpty }
        }
        return DeskEmptyView(
            // The picker is what one looks at while it is open.
            keys: desk.shown.picker != nil
                ? [] : commands.map { (keys: $0.shown[0], title: $0.title) },
            starting: window.starting, problem: window.problem, problemKeys: window.problemKeys
        ) { index in
            desk.click(.window(window: window.id, part: .reading))
            desk.run(commands[index].name)
        }
        .contentShape(Rectangle())
        .simultaneousGesture(
            TapGesture().onEnded { desk.click(.window(window: window.id, part: .reading)) })
    }
}

/// Shown while a machine's hub has not been reached yet.
struct ConnectingView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(spacing: Space.x8) {
            LoadingLine(text: lang.t("Connecting to “\(machine.name)”", "「\(machine.name)」に接続中"))
            if let trouble = model.trouble(of: machine, in: lang) {
                Text(trouble)
                    .text(.body)
                    .foregroundStyle(theme.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: Size.sheet)
            }
            MachineRemedy(model: model, machine: machine)
        }
        .padding(Space.x24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Why a machine's hub connection ended for good, and what to do about it.
struct StoppedMachineView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession
    @Environment(\.theme) private var theme

    var body: some View {
        switch machine.state {
        case .untrusted:
            // No button here on purpose: connecting again without checking
            // the hub would accept whatever answered in its place.
            VStack(spacing: Space.x8) {
                ErrorLine(
                    message: lang.t(
                        "“\(machine.name)” is not the machine you added",
                        "「\(machine.name)」は追加したマシンと異なります"))
                Text(
                    lang.t(
                        "It shows another certificate than when it was added: its identity was reset, or something sits between this Mac and it. Check Miniphant on that machine first. Only if you reset it yourself, add it again.",
                        "追加したときと証明書が異なります。識別情報がリセットされたか、通信が傍受されている可能性があります。まず接続先でMiniphantを確認してください。ご自身でリセットした場合のみ、もう一度追加してください。"
                    )
                )
                .text(.body)
                .foregroundStyle(theme.secondary)
                .textSelection(.enabled)
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: Size.sheet)
            .padding(Space.x24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .connecting, .connected, .retrying, .outdated, .hubStopped, .needsPerson:
            EmptyView()
        case .rejected, .loginMissing, .loginOutdated, .hostRefused, .hostKeyChanged,
            .signInRefused:
            EmptyNote(text: model.trouble(of: machine, in: lang) ?? "") {
                MachineRemedy(model: model, machine: machine)
            }
        }
    }
}

/// The button that does something about a machine that is out of reach, when
/// there is something to do here.
struct MachineRemedy: View {
    let model: AppModel
    let machine: HubSession
    @Environment(\.appLanguage) private var lang

    var body: some View {
        Group {
            switch machine.state {
            case .connecting where model.kept[machine.id] == .denied,
                .retrying where model.kept[machine.id] == .denied:
                Button(lang.t("Open System Settings", "システム設定を開く")) {
                    LocalNetwork.openSettings()
                }
            case .loginMissing where model.mayBringOver(machine):
                Button(lang.t("Bring its login over", "接続情報を引き継ぐ")) {
                    model.bringOver(machine)
                }
                .help(
                    lang.t(
                        "macOS may ask for your password once",
                        "macOSがパスワードを一度確認することがあります")
                )
                .disabled(model.bringingOver.contains(machine.id))
            case .rejected, .loginMissing, .loginOutdated:
                Button(lang.t("Connect again", "もう一度接続")) { model.connectAgain(machine) }
            case .needsPerson(let command):
                Button(lang.t("Open a terminal", "ターミナルを開く")) {
                    model.settings = nil
                    model.desk.signIn(to: machine, with: command)
                }
            case .hubStopped:
                Button(lang.t("Start it", "起動")) { model.desk.start(machine) }
            case .connecting, .connected, .retrying, .outdated, .untrusted,
                .hostKeyChanged, .signInRefused, .hostRefused:
                EmptyView()
            }
        }
        .buttonStyle(.pill)
    }
}
