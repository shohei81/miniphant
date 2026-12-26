import HubSession
import MphantFFI
import SwiftUI

/// The agent's own commands over the composer: a tap runs one, a long press
/// writes it out to add words to it.
struct CommandOffers: View {
    /// What is written of one, with its `/`.
    let written: String
    let commands: [AgentCommand]
    let run: (AgentCommand) -> Void
    let write: (AgentCommand) -> Void

    var body: some View {
        // Half a row more than fit says that there are more.
        let shown = min(CGFloat(commands.count), 4.5)
        ScrollView {
            LazyVStack(spacing: 0) {
                ForEach(Array(commands.enumerated()), id: \.element.name) { index, command in
                    Button {
                        run(command)
                    } label: {
                        HStack(alignment: .firstTextBaseline, spacing: Space.x12) {
                            name(command.name).layoutPriority(1)
                            Text(verbatim: command.detail).type(.control)
                                .foregroundStyle(Theme.secondary)
                            Spacer(minLength: 0)
                        }
                        .lineLimit(1)
                    }
                    .buttonStyle(RowStyle(chosen: index == 0 && written.count > 1))
                    .contextMenu {
                        Button("Write out \(command.name)") { write(command) }
                    }
                    .accessibilityAction(named: "Write out \(command.name)") { write(command) }
                }
            }
        }
        .frame(height: shown * Size.row)
        .padding(Space.x6)
        .panel(floats: true)
    }

    /// The letters that were written stand out.
    private func name(_ name: String) -> some View {
        let matched = AgentView.matched(written, in: name)
        return Array(name).enumerated().reduce(Text(verbatim: "")) { text, letter in
            let hit = matched.contains(letter.offset)
            return text
                + Text(verbatim: String(letter.element))
                .fontWeight(hit ? .semibold : .regular)
                .foregroundStyle(hit ? Theme.ink : Theme.secondary)
        }
        .type(.content)
    }
}

/// The rows of the agent's terminal where its answer is being written, small
/// enough to be read without moving them.
struct LiveCard: View {
    let live: LiveTerminal
    let fontSize: CGFloat
    /// The room it has.
    let width: CGFloat

    /// Below this nobody reads; what does not fit then is cut.
    private static let smallest: CGFloat = 7

    var body: some View {
        if let state = live.state, let rows = AgentView.live(state.agent) {
            let grid = TerminalGrid(cell: TerminalFont(size: fontSize).cell)
            let needed = grid.content(cols: Int(state.cols), lines: 1).width
            let size = min(fontSize, max((fontSize * width / needed).rounded(.down), Self.smallest))
            TerminalView(live: live, rows: rows, fontSize: .constant(size), typing: .constant(false))
                .frame(
                    height: TerminalGrid(cell: TerminalFont(size: size).cell)
                        .content(cols: 1, lines: rows.count).height
                )
                .allowsHitTesting(false)
                .panel(Theme.background)
        }
    }
}

/// What the agent opened in place of its text field, in its real terminal, as
/// a sheet: pulled down, it stays away until the agent shows something else.
struct AgentSheet: View {
    let live: LiveTerminal
    let title: String
    let agent: String?
    let dialog: AgentView.Dialog
    /// The room there is for it.
    let height: CGFloat
    let controls: Bool
    let keys: [RowKey]
    @Binding var fontSize: CGFloat
    @Binding var typing: Bool
    let touched: () -> Void
    let close: () -> Void

    /// The header and the row of keys.
    private static let around: CGFloat = Space.x14 + Size.button + Size.key + 2 * Space.x6 + Space.x12

    var body: some View {
        VStack(spacing: Space.x4) {
            SheetHeader(title: title, close: close) {
                AgentMark(agent: agent, size: 18).foregroundStyle(Theme.ink)
            }
            TerminalView(
                live: live, rows: dialog.rows, fontSize: $fontSize, typing: $typing, touched: touched
            )
            .allowsHitTesting(controls)
            Hairline()
            KeyRow(live: live, keys: keys, touched: touched)
                .disabled(!controls)
        }
        .modifier(OnGround(detents: detents))
    }

    private var detents: Set<PresentationDetent> {
        guard let rows = dialog.rows else { return [.large] }
        let needed = TerminalGrid(cell: TerminalFont(size: fontSize).cell)
            .content(cols: 1, lines: rows.count).height
        return [.height(min(needed, height * 0.6) + Self.around), .large]
    }

    /// A terminal has no edge on the app's own ground.
    private struct OnGround: ViewModifier {
        let detents: Set<PresentationDetent>
        @Environment(\.palette) private var palette

        func body(content: Content) -> some View {
            content.sheetPage(detents: detents)
                .presentationBackground(Color(hex: palette.background))
        }
    }
}

/// What the agent's chip leads to: its model and mode, through its own
/// dialogs, and everything it can be told with a `/`.
struct AgentSettings: View {
    let machine: HubSession
    let session: Session
    let about: [String]
    let run: (AgentCommand) -> Void
    @Environment(\.dismiss) private var dismiss
    @ViewState private var commands: [AgentCommand]?
    @ViewState private var query = ""
    @ViewState private var failure: String?

    var body: some View {
        VStack(spacing: Space.x12) {
            HStack(spacing: Space.x12) {
                AgentTile(agent: session.agent)
                VStack(alignment: .leading, spacing: Space.x2) {
                    Text(verbatim: session.runs).type(.contentStrong).foregroundStyle(Theme.ink)
                    if !about.isEmpty {
                        Text(verbatim: about.joined(separator: " · ")).type(.caption)
                            .foregroundStyle(Theme.secondary)
                    }
                }
                Spacer(minLength: 0)
                IconButton(.x, "Close", size: 20) { dismiss() }
            }
            .padding(.leading, Space.x16)
            .padding(.trailing, Space.x4)
            .padding(.top, Space.x20)
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x20) {
                    if let failure { ErrorLine(text: failure) }
                    CardGroup {
                        if let model = commands?.first(where: { $0.name == "/model" }) {
                            Button {
                                run(model)
                                dismiss()
                            } label: {
                                CardRow(
                                    symbol: .bot, title: String(localized: "Model"),
                                    detail: String(localized: "In the agent’s own list")
                                ) { Leads() }
                            }
                            .buttonStyle(.cardRow)
                        }
                        Button(action: nextMode) {
                            CardRow(
                                symbol: .slidersHorizontal, title: String(localized: "Mode"),
                                detail: String(localized: "Switches to the next one"))
                        }
                        .buttonStyle(.cardRow)
                    }
                    CardSection(title: String(localized: "All commands")) {
                        if let commands, !commands.isEmpty {
                            FieldBox(placeholder: "Search commands", text: $query, searches: true)
                            CardGroup {
                                ForEach(AgentView.offers("/" + query, among: commands), id: \.name) { command in
                                    Button {
                                        run(command)
                                        dismiss()
                                    } label: {
                                        CardRow(
                                            title: command.name,
                                            detail: command.detail.isEmpty ? nil : command.detail)
                                    }
                                    .buttonStyle(.cardRow)
                                }
                            }
                        } else if commands == nil {
                            LoadingLine(text: "Reading the commands…").padding(.horizontal, Space.x16)
                        } else {
                            Text("The agent lists its commands when it is at rest.")
                                .type(.control).foregroundStyle(Theme.secondary)
                                .padding(.horizontal, Space.x16)
                        }
                    }
                }
                .padding(.horizontal, Space.x16)
                .padding(.bottom, Space.x24)
            }
        }
        .sheetPage(detents: [.medium, .large])
        .sensoryFeedback(.selection, trigger: about)
        .task { commands = (try? await machine.agentCommands(session: session.id)) ?? [] }
    }

    /// Shift and Tab go to the next mode in every agent that has some; what
    /// it says of itself shows which.
    private func nextMode() {
        Task {
            do {
                try await machine.press(["shift+tab"], session: session.id)
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
    }
}
