import HubSession
import MphantFFI
import SwiftUI

/// The sessions of every machine: first those that wait for the user, with
/// their questions to be answered in place, then all by machine.
struct HomeView: View {
    let model: AppModel
    @ViewState private var query = ""
    @ViewState private var filter = SessionFilter.all
    /// The one machine shown, when the user narrowed the list to it.
    @ViewState private var only: UUID?
    /// The waiting session whose card is open; the first until another is.
    @ViewState private var opened: SessionRef?
    @ViewState private var dialogs = SessionDialogs()
    /// The height of the list.
    @ViewState private var room: CGFloat = 0

    private var machines: [HubSession] {
        model.shown.filter { only == nil || $0.id == only }
    }

    /// Whether what waits stands in cards of its own.
    private var showsWaiting: Bool { filter == .all || filter == .waiting }

    private var narrowed: Bool { !query.isEmpty || filter != .all }

    var body: some View {
        if model.machines.isEmpty {
            VStack(spacing: Space.x12) {
                NewsCards(model: model).padding(.horizontal, Space.x16)
                EmptyPage(
                    symbol: .server, title: "Add your first machine",
                    detail: String(
                        localized: "The one your agents run on, with the code it shows or over SSH."
                    )
                ) {
                    Button {
                        model.path.append(.addMachine(nil))
                    } label: {
                        HStack(spacing: Space.x8) {
                            Icon(.plus)
                            Text("Add a machine")
                        }
                    }
                    .buttonStyle(.pill(.primary))
                }
            }
            .padding(.top, Space.x8)
        } else {
            list
        }
    }

    private var list: some View {
        List {
            Group {
                FieldBox(placeholder: "Search", text: $query, searches: true)
                    .padding(.top, Space.x4)
                filters.padding(.top, Space.x12).padding(.bottom, Space.x4)
                if let failure = dialogs.failure {
                    ErrorLine(text: failure).padding(.top, Space.x8)
                }
                NewsCards(model: model).padding(.top, Space.x8)
                CameAlongCards(model: model).padding(.top, Space.x8)
                if let (machine, silence) = model.away {
                    AwayCard(model: model, machine: machine, silence: silence)
                        .padding(.top, Space.x8)
                }
                ForEach(model.stranded, id: \.self) { ref in
                    StrandedCard(model: model, ref: ref).padding(.top, Space.x8)
                }
                if showsWaiting { needsYou }
                if model.shown.isEmpty {
                    Button("Choose machines to show") { model.page = .machines }
                        .buttonStyle(.smallPill).padding(.vertical, Space.x16)
                } else if narrowed, !(showsWaiting && !waiting.isEmpty),
                    machines.allSatisfy({ listed($0).isEmpty })
                {
                    VStack(alignment: .leading, spacing: Space.x12) {
                        Text("No matches").type(.control).foregroundStyle(Theme.secondary)
                        Button("Show all sessions") { (query, filter) = ("", .all) }
                            .buttonStyle(.smallPill)
                    }
                    .padding(.vertical, Space.x16)
                }
            }
            .plainRow()
            ForEach(machines) { machine in section(machine) }
            if machines.contains(where: \.listsConversations) { earlier.plainRow() }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .environment(\.defaultMinListRowHeight, 1)
        .scrollDismissesKeyboard(.immediately)
        .refreshable { model.reconnectAll() }
        .background {
            GeometryReader { list in
                Color.clear.onChange(of: list.size.height, initial: true) { room = $1 }
            }
        }
        .sessionDialogs(dialogs)
    }

    // MARK: - Narrowing down

    private var filters: some View {
        HStack(spacing: Space.x6) {
            // They pass under the edge where the type is large.
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: Space.x6) {
                    ForEach(SessionFilter.allCases, id: \.self) { filter in
                        Chip(
                            label: String(localized: filter.title), selected: self.filter == filter
                        ) {
                            self.filter = filter
                        }
                    }
                }
            }
            if model.shown.count > 1 {
                Menu {
                    Picker("Machines", selection: $only) {
                        Text("All machines").tag(UUID?.none)
                        ForEach(model.shown) { machine in
                            Text(verbatim: model.name(of: machine)).tag(UUID?.some(machine.id))
                        }
                    }
                } label: {
                    ChipLabel(symbol: .server, leads: .chevronDown, selected: only != nil)
                }
                .plainMenu()
                .accessibilityLabel(
                    only.flatMap(model.machine(id:)).map(model.name(of:))
                        ?? String(localized: "All machines"))
            }
        }
        .sensoryFeedback(.selection, trigger: filter)
    }

    // MARK: - What waits

    private var waiting: [SessionRef] {
        model.waiting.filter { ref in
            (only == nil || ref.machine == only)
                && model.session(ref)?.matches(query) == true
        }
    }

    @ViewBuilder
    private var needsYou: some View {
        let waiting = waiting
        if !waiting.isEmpty {
            let first = opened.flatMap { waiting.contains($0) ? $0 : nil } ?? waiting[0]
            HStack(spacing: Space.x8) {
                Text("Needs you").type(.captionStrong).foregroundStyle(Theme.ink)
                Text(verbatim: "\(waiting.count)").type(.caption).foregroundStyle(Theme.secondary)
            }
            .padding(.top, Space.x14)
            .padding(.bottom, Space.x8)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            ForEach(waiting, id: \.self) { ref in
                if let machine = model.machine(id: ref.machine), let session = model.session(ref) {
                    WaitingCard(
                        model: model, machine: machine, session: session,
                        reader: model.reader(for: ref), isOpen: ref == first,
                        room: room * 0.75,
                        unfold: { opened = ref }
                    )
                    .padding(.bottom, Space.x8)
                }
            }
        }
    }

    /// Leads to the conversations that have no session any more, with what is
    /// looked for here.
    private var earlier: some View {
        Button {
            model.path.append(.earlier(query: query))
        } label: {
            HStack(spacing: Space.x12) {
                Icon(.history).foregroundStyle(Theme.secondary)
                    .frame(minWidth: Size.tile, minHeight: Size.tile)
                Text("Earlier conversations").type(.content).foregroundStyle(Theme.ink)
                Spacer(minLength: 0)
                Leads()
            }
            .frame(minHeight: Size.session)
            .contentShape(Rectangle())
        }
        .buttonStyle(SessionRowStyle())
        .padding(.top, Space.x8)
    }

    // MARK: - By machine

    /// The pinned ones come first. Those that wait stand above already, unless
    /// the machine is gone.
    private func listed(_ machine: HubSession) -> [Session] {
        let shown = machine.sessions.filter {
            filter.admits($0.status) && $0.matches(query)
                && ($0.status != .blocked || machine.state != .connected || !showsWaiting)
        }
        return shown.filter(\.pinned) + shown.filter { !$0.pinned }
    }

    @ViewBuilder
    private func section(_ machine: HubSession) -> some View {
        let sessions = listed(machine)
        let allWait = sessions.isEmpty && !machine.sessions.isEmpty && machine.state == .connected
        if !sessions.isEmpty || !narrowed && !allWait {
            HStack(spacing: Space.x8) {
                Icon(model.symbol(of: machine), size: 16)
                Text(verbatim: model.name(of: machine)).type(.caption)
                if machine.state != .connected {
                    Text(verbatim: "· " + model.stateText(of: machine)).type(.caption)
                }
                Spacer(minLength: 0)
                if machine.needsConnecting {
                    Button("Connect again") { model.connectAgain(machine) }
                        .buttonStyle(.smallPill)
                }
            }
            .foregroundStyle(Theme.secondary)
            .padding(.top, Space.x20)
            .padding(.bottom, Space.x8)
            .plainRow()
            if sessions.isEmpty, machine.state == .connected {
                Group {
                    if machine.control {
                        Button("Start a session") {
                            model.path.append(.newSession(machine: machine.id, folder: nil))
                        }
                        .buttonStyle(.smallPill)
                    } else {
                        Text("No sessions").type(.control).foregroundStyle(Theme.secondary)
                    }
                }
                .frame(minHeight: Size.button)
                .plainRow()
            }
        }
        ForEach(sessions) { session in
            row(session, on: machine)
                .opacity(machine.state == .connected ? 1 : 0.5)
                .plainRow()
        }
    }

    private func row(_ session: Session, on machine: HubSession) -> some View {
        let ref = SessionRef(machine: machine.id, session: session.id)
        let controls = machine.control && machine.state == .connected
        return Button {
            model.path.append(.session(ref))
        } label: {
            TimelineView(.periodic(from: .now, by: 60)) { context in
                SessionRow(session: session, mark: Mark.of(session, now: context.date))
            }
        }
        .buttonStyle(SessionRowStyle())
        .contextMenu {
            PinButton(session: session, machine: machine, dialogs: dialogs).disabled(!controls)
            // A shell is its terminal already.
            if session.chat {
                Button("Terminal", symbol: .squareTerminal) {
                    openShell(beside: session, on: machine)
                }
                .disabled(!controls)
            }
            Button("Changes", symbol: .fileDiff) { model.path += [.session(ref), .changes(ref)] }
            Section {
                Button("Rename", symbol: .pencil) { dialogs.rename(session, on: machine) }
                Button("Close", symbol: .x, role: .destructive) {
                    dialogs.close(session, on: machine)
                }
            }
            .disabled(!controls)
        }
        .swipeActions(edge: .leading) {
            if controls {
                Button {
                    dialogs.run { try await machine.pin(session: session.id, !session.pinned) }
                } label: {
                    Image(symbol: .pin).accessibilityLabel(session.pinned ? "Unpin" : "Pin")
                }
                .modifier(SwipeTint(\.accent))
                if session.chat {
                    Button {
                        openShell(beside: session, on: machine)
                    } label: {
                        Image(symbol: .squareTerminal).accessibilityLabel("Terminal")
                    }
                    .modifier(SwipeTint(\.secondary))
                }
            }
            Button {
                model.path += [.session(ref), .changes(ref)]
            } label: {
                Image(symbol: .fileDiff).accessibilityLabel("Changes")
            }
            .modifier(SwipeTint(\.secondary))
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            if controls {
                Button {
                    dialogs.close(session, on: machine)
                } label: {
                    Image(symbol: .x).accessibilityLabel("Close")
                }
                .modifier(SwipeTint(\.danger))
                Button {
                    dialogs.rename(session, on: machine)
                } label: {
                    Image(symbol: .pencil).accessibilityLabel("Rename")
                }
                .modifier(SwipeTint(\.secondary))
            }
        }
    }

    private func openShell(beside session: Session, on machine: HubSession) {
        dialogs.run { try await model.openShell(beside: session, on: machine) }
    }
}

private struct SwipeTint: ViewModifier {
    let color: KeyPath<ColorPalette, UInt32>
    @Environment(\.palette) private var palette

    init(_ color: KeyPath<ColorPalette, UInt32>) { self.color = color }

    func body(content: Content) -> some View { content.tint(Color(hex: palette[keyPath: color])) }
}

private struct PlainRow: ViewModifier {
    func body(content: Content) -> some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .listRowInsets(EdgeInsets(top: 0, leading: Space.x16, bottom: 0, trailing: Space.x16))
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
    }
}

extension View {
    /// A list's row without the list's own looks: only its gestures.
    fileprivate func plainRow() -> some View { modifier(PlainRow()) }
}

/// A session in the list: its agent, its name, what it is about, its mark.
/// What came back from a session that has ended, and the ways to send it all
/// the same: to one of the others, or to a new one.
private struct StrandedCard: View {
    let model: AppModel
    let ref: SessionRef
    @ViewState private var chooses = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            Text("Send it to another session?").type(.contentStrong).foregroundStyle(Theme.ink)
                .accessibilityAddTraits(.isHeader)
            Text(verbatim: model.draft(for: ref).message).type(.detail)
                .foregroundStyle(Theme.ink).lineLimit(3)
            Text("Its session has ended.").type(.caption).foregroundStyle(Theme.secondary)
            VStack(spacing: Space.x8) {
                Button("Choose a session") { chooses = true }.buttonStyle(.pill(.primary))
                Button("Discard") { model.discard(ref) }.buttonStyle(.pill(.danger))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Space.x16)
        .panel(Theme.card)
        .sheet(isPresented: $chooses) {
            SessionChoice(model: model, ref: ref)
        }
    }
}

/// The sessions that take what came back from `ref`.
private struct SessionChoice: View {
    let model: AppModel
    let ref: SessionRef
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: Space.x12) {
            SheetHeader(title: String(localized: "Choose a session"), close: { dismiss() }) {
                Icon(.messageSquare).foregroundStyle(Theme.secondary)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x20) {
                    CardGroup {
                        Button {
                            dismiss()
                            model.path.append(.newSession(machine: nil, folder: nil))
                            model.carried = ref
                        } label: {
                            CardRow(symbol: .plus, title: String(localized: "New session")) {
                                Leads()
                            }
                        }
                        .buttonStyle(.cardRow)
                    }
                    ForEach(model.ready) { machine in
                        let sessions = machine.sessions.filter { $0.agent != nil }
                        if !sessions.isEmpty {
                            CardSection(title: model.name(of: machine)) {
                                CardGroup {
                                    ForEach(sessions) { session in row(session, on: machine) }
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, Space.x16)
                .padding(.bottom, Space.x24)
            }
        }
        .sheetPage(detents: [.medium, .large])
    }

    private func row(_ session: Session, on machine: HubSession) -> some View {
        Button {
            dismiss()
            model.move(ref, to: session.id, on: machine)
            model.path.append(.session(SessionRef(machine: machine.id, session: session.id)))
        } label: {
            SessionRow(session: session, mark: Mark.of(session, now: .now))
                .padding(.horizontal, Space.x16)
        }
        .buttonStyle(.cardRow)
    }
}

private struct SessionRow: View {
    let session: Session
    let mark: Mark

    var body: some View {
        HStack(spacing: Space.x12) {
            AgentTile(agent: session.agent)
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Space.x4) {
                    Text(verbatim: session.name).type(.contentStrong).foregroundStyle(Theme.ink)
                    if session.pinned { Icon(.pin, size: 14).foregroundStyle(Theme.tertiary) }
                }
                Text(verbatim: session.about).type(.control).foregroundStyle(Theme.secondary)
            }
            .lineLimit(1)
            Spacer(minLength: 0)
            HStack(spacing: Space.x8) {
                if session.subagents > 0 { SubagentCount(count: session.subagents) }
                MarkView(mark: mark)
            }
        }
        .frame(minHeight: Size.session)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityValue(
            [session.pinned ? String(localized: "Pinned") : "", mark.label]
                .filter { !$0.isEmpty }.joined(separator: ", "))
    }
}

struct SessionRowStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(configuration.isPressed ? 0.6 : 1)
    }
}

/// A session that waits: its question with the answers on it, or one line
/// that opens to that.
private struct WaitingCard: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    let reader: QuestionReader
    let isOpen: Bool
    /// How high its question and answers may get.
    let room: CGFloat
    let unfold: () -> Void

    private var ref: SessionRef { SessionRef(machine: machine.id, session: session.id) }

    var body: some View {
        Group {
            if isOpen { card } else { line }
        }
        .panel()
        .task(id: model.active) {
            guard model.active else { return }
            await reader.read { try await machine.question(session: session.id) }
        }
        .sensoryFeedback(.success, trigger: reader.answers.count)
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            Button {
                model.path.append(.session(ref))
            } label: {
                HStack(spacing: Space.x8) {
                    AgentMark(agent: session.agent, size: 16).foregroundStyle(Theme.ink)
                    Text(verbatim: session.name).type(.control).fontWeight(.semibold)
                        .foregroundStyle(Theme.ink)
                    Spacer(minLength: 0)
                    TimelineView(.periodic(from: .now, by: 60)) { context in
                        Text(verbatim: place(now: context.date)).type(.caption)
                            .foregroundStyle(Theme.tertiary)
                    }
                }
                .lineLimit(1)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Opens the session")
            QuestionCard(
                machine: machine, session: session, reader: reader, compact: true,
                room: room, showsScreen: { model.path += [.session(ref), .terminal(ref)] })
        }
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x14)
    }

    private var line: some View {
        Button(action: unfold) {
            HStack(spacing: Space.x8) {
                AgentMark(agent: session.agent, size: 16).foregroundStyle(Theme.ink)
                Text(verbatim: session.name).type(.contentStrong).foregroundStyle(Theme.ink)
                    .layoutPriority(1)
                Text(verbatim: reader.question?.heading ?? "").type(.control)
                    .foregroundStyle(Theme.secondary)
                Spacer(minLength: 0)
                Icon(.chevronDown, size: 18).foregroundStyle(Theme.tertiary)
            }
            .lineLimit(1)
            .padding(.leading, Space.x16)
            .padding(.trailing, Space.x14)
            .frame(minHeight: Size.row)
            .contentShape(Rectangle())
        }
        .buttonStyle(.cardRow)
    }

    /// `mac-mini · 2m`.
    private func place(now: Date) -> String {
        var parts = [model.name(of: machine)]
        if case .age(let age) = Mark.age(session.activeAt, now: now) { parts.append(age) }
        return parts.joined(separator: " · ")
    }
}
