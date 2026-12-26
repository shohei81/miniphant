import HubSession
import LayoutRules
import MphantFFI
import SwiftUI

/// A session in a window: its live terminal or, of an agent, the
/// conversation with the app's own composer.
struct SessionWindow: View {
    let model: AppModel
    let window: DeskWindow
    let session: DeskSessionRef
    let chat: Bool
    @Environment(\.appLanguage) private var lang

    var body: some View {
        if let ref = SessionRef(session), let machine = model.machine(id: ref.machine) {
            if let terminal = model.desk.terminal(of: window.id, session: ref) {
                shown(terminal, ref: ref, machine: machine)
            } else if machine.isStopped {
                StoppedMachineView(model: model, machine: machine)
            } else if machine.state == .connected {
                EmptyNote(lang.t("This session has ended", "このセッションは終了しました"))
            } else {
                ConnectingView(model: model, machine: machine)
            }
        } else {
            EmptyNote(lang.t("This machine was removed", "このマシンは削除されました"))
        }
    }

    @ViewBuilder
    private func shown(_ terminal: SessionTerminal, ref: SessionRef, machine: HubSession)
        -> some View
    {
        let room = model.desk.room(in: window.size, chat: chat)
        if chat {
            WithComposer(model: model, window: window, terminal: terminal, room: room) {
                ConversationView(model: model, machine: machine, window: window, ref: ref)
            }
            .overlay(alignment: .top) { note(problem(with: terminal, on: machine)) }
        } else {
            TerminalView(terminal: terminal, room: room)
                .overlay(alignment: .top) {
                    note(problem(with: terminal, on: machine) ?? size(of: terminal, on: machine))
                }
        }
    }

    @ViewBuilder private func note(_ text: String?) -> some View {
        if let text { TerminalNote(text) }
    }

    /// Why what is on show may be old, or cannot be shown.
    private func problem(with terminal: SessionTerminal, on machine: HubSession) -> String? {
        model.trouble(of: machine, in: lang) ?? terminal.problem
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

/// Everything the agent of a session did, as far as its transcript goes.
struct ExecutionWindow: View {
    let model: AppModel
    let window: DeskWindow
    let session: DeskSessionRef
    @Environment(\.appLanguage) private var lang

    var body: some View {
        if let ref = SessionRef(session), let machine = model.machine(id: ref.machine) {
            if machine.isStopped {
                StoppedMachineView(model: model, machine: machine)
            } else if machine.state != .connected {
                ConnectingView(model: model, machine: machine)
            } else {
                ConversationView(
                    model: model, machine: machine, window: window, ref: ref, execution: true)
            }
        } else {
            EmptyNote(lang.t("This machine was removed", "このマシンは削除されました"))
        }
    }
}

/// An agent that is on its way, with its composer.
struct StartingWindow: View {
    let model: AppModel
    let window: DeskWindow
    @Environment(\.appLanguage) private var lang

    var body: some View {
        WithComposer(model: model, window: window, terminal: nil, room: .zero) {
            LoadingLine(text: lang.t("Starting", "起動中"))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

/// Messages with everything that stands under them in the same column: what
/// the agent does and the end of its terminal while it works, and the
/// composer or what the agent asks. What it opens itself lies over all that.
/// The one terminal is in the live card, in the popup, or out of sight.
private struct WithComposer<Messages: View>: View {
    let model: AppModel
    let window: DeskWindow
    let terminal: SessionTerminal?
    let room: CGSize
    @ViewBuilder let messages: Messages

    var body: some View {
        let column = CGFloat(Layout.column(centre: window.frame.width))
        VStack(spacing: 0) {
            messages
            VStack(alignment: .leading, spacing: Space.x12) {
                if let activity = window.activity { DeskActivityLine(text: activity) }
                if let live = window.live, window.popup == nil, let terminal {
                    DeskLiveCard(rows: live, rowHeight: terminal.grid.cell.height) {
                        TerminalView(
                            terminal: terminal, part: .rows(from: Int(live.top)), room: room)
                    }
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
            if let terminal, window.live == nil, window.popup == nil {
                TerminalView(terminal: terminal, part: .none, room: room)
                    .frame(width: 0, height: 0)
            }
        }
        .overlay {
            if let popup = window.popup, let terminal {
                DeskPopupView(
                    popup: popup, icon: icon, column: column, rowHeight: terminal.grid.cell.height,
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
        if let question = window.question {
            DeskQuestionView(
                card: question,
                onChoice: { desk.click(.choice(window: id, index: UInt32($0))) }
            ) {
                if question.writing { composer }
            }
        } else {
            composer
        }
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
        if let composer = window.composer {
            DeskComposerView(
                composer: composer, icon: icon, focused: window.focused && window.part == .composer,
                limit: window.frame.height * 0.4,
                actions: ComposerActions(
                    written: { desk.written(id, $0, cursor: $1) },
                    compose: {
                        desk.click(
                            .compose(window: id, at: UInt32(clamping: $0), extend: $1))
                    },
                    ground: { desk.click(.window(window: id, part: .composer)) },
                    offer: { desk.click(.offer(window: id, index: UInt32($0))) },
                    send: { desk.click(.send(window: id)) },
                    attach: window.question == nil ? { desk.click(.attach(window: id)) } : nil,
                    detach: { desk.click(.detach(window: id, index: UInt32($0))) },
                    drop: { desk.attach($0, to: id) }))
        }
    }
}

extension DeskWindow {
    var size: CGSize { CGSize(width: frame.width, height: frame.height) }
}

/// One sentence over the top of a terminal.
private struct TerminalNote: View {
    let text: String
    @Environment(\.theme) private var theme

    init(_ text: String) { self.text = text }

    var body: some View {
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
