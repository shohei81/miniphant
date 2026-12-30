import HubSession
import LayoutRules
import MphantFFI
import SwiftUI

/// A session in a window as its live terminal.
struct TerminalWindow: View {
    let model: AppModel
    let window: DeskWindow
    let session: DeskSessionRef
    @Environment(\.appLanguage) private var lang

    var body: some View {
        let ref = SessionRef(session)
        let machine = model.machine(id: session.machine)
        if let machine, let ref, let terminal = model.desk.terminal(of: window.id, session: ref) {
            TerminalView(
                terminal: terminal, room: model.desk.room(in: window.size, chat: false)
            )
            .overlay(alignment: .top) {
                TerminalNote(
                    model.problem(with: terminal, on: machine, in: lang)
                        ?? size(of: terminal, on: machine))
            }
        } else {
            NoTerminalView(model: model, window: window, machine: machine)
        }
    }

    /// That the terminal has the size of another device.
    private func size(of terminal: SessionTerminal, on machine: HubSession) -> String? {
        guard terminal.elsewhere, let state = terminal.state else { return nil }
        guard machine.control else {
            return lang.t("This Mac may only watch here", "このMacでは表示のみできます")
        }
        let size = "\(state.cols) × \(state.rows)"
        return lang.t(
            "Shown at the size of another device, \(size). Press a key or click to take it back.",
            "別のデバイスのサイズ（\(size)）で表示しています。キーを押すかクリックすると戻ります。")
    }
}

/// A session of an agent in a window: the conversation with the app's own
/// composer. The same view from the moment the agent is on its way, so that
/// what is being written then goes on, half a word of an input method too.
struct ConversationWindow: View {
    let model: AppModel
    let window: DeskWindow
    @Environment(\.appLanguage) private var lang

    var body: some View {
        let ref = window.view.session.flatMap(SessionRef.init)
        let machine = ref.flatMap { model.machine(id: $0.machine) }
        let terminal = ref.flatMap { model.desk.terminal(of: window.id, session: $0) }
        WithComposer(
            model: model, window: window, terminal: terminal,
            room: model.desk.room(in: window.size, chat: true)
        ) {
            if let ref, let machine, terminal != nil {
                ConversationView(model: model, machine: machine, window: window, ref: ref)
            } else {
                NoTerminalView(model: model, window: window, machine: machine)
            }
        }
        .environment(\.pictures, ref.flatMap(model.pictures))
        .overlay(alignment: .top) {
            if let machine, let terminal {
                TerminalNote(model.problem(with: terminal, on: machine, in: lang))
            }
        }
    }
}

extension AppModel {
    /// The pictures of a session, read on its machine.
    func pictures(of session: SessionRef) -> Pictures? {
        machine(id: session.machine).map { Pictures(machine: $0, session: session.session) }
    }

    /// Why what is on show of a session may be old, or cannot be shown.
    fileprivate func problem(
        with terminal: SessionTerminal, on machine: HubSession,
        in lang: AppLanguage.ResolvedLanguage
    ) -> String? {
        trouble(of: machine, in: lang) ?? terminal.problem
    }
}

/// Why nothing of a session is on show: it is on its way, or its machine is.
private struct NoTerminalView: View {
    let model: AppModel
    let window: DeskWindow
    let machine: HubSession?
    @Environment(\.appLanguage) private var lang

    var body: some View {
        if window.starting || model.desk.arrives(window.view.session) {
            LoadingLine(text: lang.t("Starting", "起動中"))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let machine {
            if machine.isStopped {
                StoppedMachineView(model: model, machine: machine)
            } else if machine.state == .connected {
                EmptyNote(text: lang.t("This session has ended", "このセッションは終了しました")) {
                    Button(lang.t("Open the last one again", "最後のセッションを開き直す")) {
                        model.desk.run("session.reopen")
                    }
                    .buttonStyle(.pill)
                }
            } else {
                ConnectingView(model: model, machine: machine)
            }
        } else {
            EmptyNote(lang.t("This machine was removed", "このマシンは削除されました"))
        }
    }
}

/// A conversation to read: everything the agent of a session did, as far as its
/// transcript goes, or what one of its subagents said and did.
struct ReadingWindow: View {
    let model: AppModel
    let window: DeskWindow
    let session: DeskSessionRef
    /// The steps alone.
    let execution: Bool
    @Environment(\.appLanguage) private var lang

    var body: some View {
        if let ref = SessionRef(session), let machine = model.machine(id: ref.machine) {
            if machine.isStopped {
                StoppedMachineView(model: model, machine: machine)
            } else if machine.state != .connected {
                ConnectingView(model: model, machine: machine)
            } else {
                ConversationView(
                    model: model, machine: machine, window: window, ref: ref,
                    execution: execution, alone: true)
            }
        } else {
            EmptyNote(lang.t("This machine was removed", "このマシンは削除されました"))
        }
    }
}

/// Messages with everything that stands under them in the same column: what
/// the agent does while it works, and the composer or what the agent asks.
/// What it opens itself lies over all that. The one terminal is in the popup,
/// or out of sight.
private struct WithComposer<Messages: View>: View {
    let model: AppModel
    let window: DeskWindow
    let terminal: SessionTerminal?
    let room: CGSize
    @ViewBuilder let messages: Messages
    @Environment(\.appLanguage) private var lang
    @ViewState private var written = Written()

    /// The message as it was last on show, for the field while a question has the
    /// keyboard and the desk shows none.
    private final class Written {
        private var composer: DeskComposer?

        func now(_ composer: DeskComposer?) -> DeskComposer? {
            if let composer { self.composer = composer }
            return self.composer
        }
    }

    var body: some View {
        let column = CGFloat(Layout.column(centre: window.frame.width))
        VStack(spacing: 0) {
            messages
            VStack(alignment: .leading, spacing: Space.x12) {
                if let activity = window.activity { DeskActivityLine(text: activity) }
                if let crew = window.subagents {
                    DeskCrewLine(text: crew) { model.desk.click(.subagents(window: window.id)) }
                }
                if let served = window.served {
                    DeskCrewLine(icon: .globe, text: served) {
                        model.desk.click(.served(window: window.id))
                    }
                    .help(lang.t("Open the page", "ページを開く"))
                }
                if let notice = window.notice {
                    DeskNoticeLine(notice: notice) { model.desk.click(.screen(window: window.id)) }
                }
                field
            }
            .frame(width: column)
            .padding(.top, Space.x12)
            .padding(.bottom, Space.x16)
            // The composer's offers reach over the messages.
            .zIndex(1)
        }
        .background {
            if let terminal, window.popup == nil {
                TerminalView(terminal: terminal, part: .none, room: room)
                    .frame(width: 0, height: 0)
            }
        }
        .overlay {
            if let popup = window.popup, let terminal {
                DeskPopupView(
                    popup: popup, icon: icon,
                    leave: leave,
                    column: column, rowHeight: terminal.grid.cell.height,
                    onAway: { model.desk.click(.away) }
                ) {
                    TerminalView(
                        terminal: terminal, part: .rows(from: Int(popup.rows.top)), room: room)
                }
            }
        }
    }

    @ViewBuilder private var field: some View {
        let desk = model.desk
        let id = window.id
        let question = window.question
        // One view for both: whoever writes as something is asked goes on writing.
        if question != nil || window.composer != nil {
            DeskQuestionView(
                card: question, focused: hasKeyboard, room: cardRoom,
                move: desk.cardMove.flatMap { $0.window == id ? $0 : nil },
                onEnd: { if let question { desk.cardShown(id, question.ask, ends: $0) } },
                onChoice: { desk.click(.choice(window: id, index: UInt32($0))) },
                onWhole: {
                    if !hasKeyboard { desk.click(.window(window: id, part: .composer)) }
                    desk.run("card.dialog")
                }, quiet: window.composer == nil
            ) { composer }
        }
    }

    /// Three quarters of the window, or all of it beside what stands around.
    private var cardRoom: AskedLayout.Room {
        let lines = CGFloat(
            [window.activity, window.subagents, window.served, window.notice?.text].count { $0 != nil })
        let height = window.frame.height
        return .init(
            usual: height * 0.75,
            most: height - Space.x12 - Space.x16 - lines * (Size.tab + Space.x12))
    }

    /// What leads out of the agent's own screen.
    private var leave: String? {
        let shown = model.desk.shown
        let moment = shown.hasKeyboard(window) ? shown.status.moment.first(where: \.back) : nil
        // On the standard keyboard the key that opens it closes it.
        return moment?.shown ?? model.desk.keys(of: "terminal.leave")
            ?? model.desk.keys(of: "agent.chat")
    }

    /// The composer, or the question in its place, has the keyboard.
    private var hasKeyboard: Bool {
        model.desk.shown.hasKeyboard(window) && window.part == .composer
    }

    /// The mark of the window's agent.
    private var icon: String? {
        guard let session = window.view.session.flatMap(SessionRef.init),
            let machine = model.machine(id: session.machine)
        else { return nil }
        return agentIcon(harness: machine.session(id: session.session)?.agent)
    }

    @ViewBuilder private var composer: some View {
        let desk = model.desk
        let id = window.id
        if let composer = written.now(window.composer) {
            DeskComposerView(
                composer: composer, session: window.view.session, icon: icon,
                focused: hasKeyboard && window.composer != nil,
                limit: window.frame.height * 0.4,
                actions: ComposerActions(
                    written: { desk.written(id, $0, cursor: $1) },
                    compose: {
                        desk.click(
                            .compose(window: id, at: UInt32(clamping: $0), extend: $1))
                    },
                    ground: { desk.click(.window(window: id, part: .composer)) },
                    run: { desk.click(.run(window: id, part: $0)) },
                    compact: { desk.click(.compact(window: id)) },
                    offer: { desk.click(.offer(window: id, index: UInt32($0))) },
                    send: { desk.click(.send(window: id)) },
                    attach: window.question == nil ? { desk.click(.attach(window: id)) } : nil,
                    detach: { desk.click(.detach(window: id, index: UInt32($0))) },
                    open: { desk.click(.attachment(window: id, path: $0.path)) },
                    drop: { desk.attach($0, to: id) }))
        }
    }
}

extension DeskWindow {
    var size: CGSize { CGSize(width: frame.width, height: frame.height) }

    /// With its head.
    var place: CGRect {
        let head = head?.frame.height ?? 0
        return CGRect(
            x: frame.x, y: frame.y - head, width: frame.width, height: frame.height + head)
    }
}

/// One sentence over the top of a terminal or a page, when there is something to say.
struct TerminalNote: View {
    let text: String?

    init(_ text: String?) { self.text = text }

    var body: some View {
        if let text {
            Text(text)
                .text(.detail)
                .multilineTextAlignment(.center)
                .padding(.horizontal, Space.x12)
                .padding(.vertical, Space.x6)
                .panel(floats: true)
                .padding(Space.x10)
                .allowsHitTesting(false)
        }
    }
}
