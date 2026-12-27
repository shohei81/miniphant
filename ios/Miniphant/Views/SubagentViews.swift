import HubSession
import MphantFFI
import SwiftUI

/// Keeps a session's subagents up to date while the view is on show.
private struct WatchesSubagents: ViewModifier {
    let model: AppModel
    let open: OpenSession
    let session: Session

    private struct Asking: Equatable {
        let count: UInt32
        let inSight: Bool
    }

    func body(content: Content) -> some View {
        let inSight = model.active && open.machine.state == .connected
        content.task(id: Asking(count: session.subagents, inSight: inSight)) {
            guard inSight else { return }
            await open.subagents.watch { try await open.machine.subagents(of: session.id) }
        }
    }
}

extension View {
    func watchesSubagents(of session: Session, _ open: OpenSession, _ model: AppModel) -> some View
    {
        modifier(WatchesSubagents(model: model, open: open, session: session))
    }
}

/// How it stands with a subagent. That nothing tells how it ended is not said.
private struct SubagentMark: View {
    let status: SubagentStatus?

    var body: some View {
        Group {
            switch status {
            case .working: Spinner()
            case .done: Icon(.check, size: 18).foregroundStyle(Theme.tertiary)
            case .failed: Icon(.circleX, size: 18).foregroundStyle(Theme.danger)
            case .unknown, nil: Color.clear.frame(height: 1)
            }
        }
        .frame(width: 20)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
    }

    private var label: Text {
        switch status {
        case .working: Text("working")
        case .done: Text("finished")
        case .failed: Text("Failed")
        case .unknown, nil: Text(verbatim: "")
        }
    }
}

/// How many subagents are at work, in the list of sessions.
struct SubagentCount: View {
    let count: UInt32

    var body: some View {
        HStack(spacing: Space.x4) {
            Icon(.bot, size: 16)
            Text(verbatim: "\(count)").type(.caption).monospacedDigit()
        }
        .foregroundStyle(Theme.tertiary)
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(Int(count)) subagents")
    }
}

/// The same at the foot of a conversation, and the way to them.
struct SubagentsAtWork: View {
    let count: UInt32
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: Space.x8) {
                Icon(.bot, size: 16)
                Text("\(Int(count)) subagents at work").type(.control)
                Icon(.chevronRight, size: 16).foregroundStyle(Theme.tertiary)
            }
            .foregroundStyle(Theme.secondary)
            .frame(minHeight: Size.iconButton)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        // As close to the line above as other lines.
        .padding(.vertical, -Space.x10)
    }
}

/// The subagents of a session, each under the one that started it.
struct SubagentsPage: View {
    let model: AppModel
    let session: Session
    let open: OpenSession

    private static let deepest = 4

    var body: some View {
        let subagents = open.subagents
        Group {
            if let all = subagents.all, all.isEmpty, subagents.problem == nil {
                EmptyPage(symbol: .bot, title: "No subagents") { EmptyView() }
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if let problem = subagents.problem {
                            ErrorLine(text: problem).padding(.vertical, Space.x8)
                        } else if subagents.all == nil {
                            LoadingLine(text: "Reading the subagents…")
                                .padding(.vertical, Space.x16)
                        }
                        ForEach(SubagentBranch.tree(of: subagents.all ?? [])) { row($0) }
                    }
                    .padding(.horizontal, Space.x16)
                    .padding(.bottom, Space.x24)
                }
            }
        }
        .page(String(localized: "Subagents"), detail: session.name)
        .watchesSubagents(of: session, open, model)
    }

    private func row(_ branch: SubagentBranch) -> some View {
        let one = branch.subagent
        return Button {
            model.path.append(.subagent(open.ref, id: one.id))
        } label: {
            HStack(spacing: Space.x12) {
                SubagentMark(status: one.status)
                VStack(alignment: .leading, spacing: 0) {
                    Text(verbatim: one.name).type(.content).foregroundStyle(Theme.ink)
                        .lineLimit(2)
                    if !one.detail.isEmpty {
                        Text(verbatim: one.detail).type(.control).foregroundStyle(Theme.secondary)
                            .lineLimit(1)
                    }
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
                TimelineView(.periodic(from: .now, by: one.status == .working ? 1 : 3600)) {
                    if let took = one.took(now: $0.date) {
                        Text(verbatim: took).type(.caption).monospacedDigit()
                            .foregroundStyle(Theme.tertiary).fixedSize()
                    }
                }
                if one.chat { Icon(.chevronRight, size: 18).foregroundStyle(Theme.tertiary) }
            }
            .padding(.leading, CGFloat(min(branch.depth, Self.deepest)) * Space.x16)
            .padding(.vertical, Space.x6)
            .frame(minHeight: Size.session)
            .contentShape(Rectangle())
            .accessibilityElement(children: .combine)
        }
        .buttonStyle(SessionRowStyle())
        .disabled(!one.chat)
    }
}

/// The subagents a step started, each with the way to its conversation.
struct StartedSubagents: View {
    let ids: [String]
    let subagents: Subagents
    let open: (String) -> Void

    var body: some View {
        CardGroup {
            ForEach(ids, id: \.self) { id in
                let one = subagents.named(id)
                Button {
                    open(id)
                } label: {
                    HStack(spacing: 0) {
                        SubagentMark(status: one?.status).padding(.leading, Space.x16)
                        CardRow(
                            title: one?.name ?? String(localized: "Subagent"), detail: one?.kind
                        ) {
                            if one?.chat != false { Leads() }
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
                .buttonStyle(.cardRow)
                .disabled(one?.chat == false)
            }
        }
    }
}

/// The conversation of a subagent, to read.
struct SubagentPage: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    let open: OpenSession
    /// Its own (`Subagent.id`).
    let id: String
    @ViewState private var search = ConversationSearch()
    @ViewState private var step: OpenedStep?

    private var conversation: String { "\(session.id)/\(id)" }
    private var connected: Bool { machine.state == .connected }

    var body: some View {
        let one = open.subagents.named(id)
        let chat = machine.sessionChat(for: conversation)
        VStack(spacing: Space.x8) {
            if !connected {
                ConnectionLine(
                    state: model.stateText(of: machine), connecting: machine.state == .connecting)
            }
            ConversationView(
                runs: nil, working: one?.status == .working, chat: chat, search: search,
                opensSteps: model.preferences.opensSteps,
                openStep: { step = OpenedStep(id: $0.seq) })
        }
        .environment(\.agentWaits, false)
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules { IconButton(.search, "Search") { search.isOpen = true } }
            }
        }
        .page(
            one?.name ?? String(localized: "Subagent"),
            detail: [one?.kind, session.name].compactMap { $0 }.joined(separator: " · ")
        )
        .task(id: connected) { model.follow(id, of: open.ref, on: machine) }
        .watchesSubagents(of: session, open, model)
        .sheet(item: $step) { step in
            if let message = chat.messages.first(where: { $0.seq == step.id }) {
                StepSheet(
                    model: model, session: session, open: open, conversation: conversation,
                    step: message)
            }
        }
    }
}
