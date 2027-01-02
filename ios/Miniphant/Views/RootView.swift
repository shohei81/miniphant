import HubSession
import MphantFFI
import SwiftUI

/// The two lists, sessions and machines, and whatever was opened over them: in
/// one column or, where there is room for more, side by side (`Columns`).
struct RootView: View {
    @Bindable var model: AppModel
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        let columns = model.columns
        ZStack(alignment: .leading) {
            HStack(spacing: 0) {
                main(columns)
                if let first = columns.beside.first {
                    Hairline(vertical: true).ignoresSafeArea()
                    beside(first)
                        // Another page there begins anew.
                        .id(first)
                }
            }
            .padding(.leading, columns.showsList ? Columns.listWidth : 0)
            .accessibilityHidden(model.peeks)
            if !columns.isOne { list(columns) }
        }
        .background { Rectangle().fill(Theme.background).ignoresSafeArea() }
        .background {
            GeometryReader { window in
                Color.clear.onChange(of: window.size, initial: true) { _, size in
                    var change = Transaction()
                    change.disablesAnimations = true
                    withTransaction(change) { model.window = size }
                }
            }
            .ignoresSafeArea()
        }
        .sheet(
            isPresented: Binding {
                model.choosesPage != nil
            } set: {
                if !$0 { model.choosesPage = nil }
            }
        ) { pages }
        .dressed(model.preferences)
        .onChange(of: columns.inSight) { model.frontChanged() }
        .onChange(of: model.awaited, initial: true) { _, last in
            if let last { model.open(.session(last)) }
        }
        .onChange(of: model.devices.untold) { before, now in
            for news in now where !before.contains(news) {
                AccessibilityNotification.Announcement(News.text(of: news)).post()
            }
        }
    }

    @ViewBuilder
    private var pages: some View {
        if let (ref, byKey) = model.choosesPage, let machine = model.machine(id: ref.machine),
            let session = machine.session(id: ref.session)
        {
            PagesSheet(machine: machine, session: session, takesKeyboard: byKey) {
                model.open($0, of: ref, from: .session(ref))
            }
        }
    }

    /// The same one whatever stands beside it, so that nothing on its pages is
    /// lost when the window gets another number of columns.
    private func main(_ columns: Columns) -> some View {
        NavigationStack(
            path: Binding {
                model.columns.main
            } set: {
                model.path = model.columns.path(main: $0)
            }
        ) {
            Group {
                if columns.isOne { lists } else { QuietPage(model: model) }
            }
            .navigationDestination(for: Screen.self) { ScreenView(model: model, screen: $0) }
        }
        .frame(
            maxWidth: model.machines.isEmpty && Columns.hasRoom(model.window)
                ? Size.alone : .infinity
        )
        .frame(maxWidth: .infinity)
    }

    private func beside(_ first: Screen) -> some View {
        NavigationStack(
            path: Binding {
                Array(model.columns.beside.dropFirst())
            } set: {
                model.path = model.columns.path(beside: [first] + $0)
            }
        ) {
            ScreenView(model: model, screen: first)
                .navigationDestination(for: Screen.self) { ScreenView(model: model, screen: $0) }
        }
        .frame(maxWidth: .infinity)
    }

    /// The column of the list. Put away it is still there, with all that was
    /// looked for in it.
    private func list(_ columns: Columns) -> some View {
        let shown = columns.showsList || model.peeks
        return ZStack(alignment: .leading) {
            if model.peeks {
                Theme.scrim.ignoresSafeArea()
                    .onTapGesture { model.peeks = false }
                    .accessibilityElement()
                    .accessibilityLabel("Close")
                    .accessibilityAddTraits(.isButton)
                    .transition(.opacity)
            }
            HStack(spacing: 0) {
                NavigationStack { lists }
                Hairline(vertical: true).ignoresSafeArea()
            }
            .frame(width: Columns.listWidth)
            .offset(x: shown ? 0 : -2 * Columns.listWidth)
            .disabled(!shown)
            .accessibilityHidden(!shown)
        }
        .animation(still ? nil : .snappy(duration: 0.25), value: model.peeks)
    }

    private var lists: some View {
        Group {
            switch model.page {
            case .sessions: HomeView(model: model)
            case .machines: MachinesView(model: model)
            }
        }
        .page(back: nil) { EmptyView() }
        .toolbar { header }
    }

    @ToolbarContentBuilder
    private var header: some ToolbarContent {
        HeaderItem(.topBarLeading) {
            PageSwitch(page: $model.page, waits: !model.waiting.isEmpty)
        }
        HeaderItem(.topBarTrailing) {
            Capsules {
                switch model.page {
                case .sessions:
                    IconButton(.plus, "New session") {
                        model.open(.newSession(machine: nil, folder: nil))
                    }
                    .disabled(model.coming.isEmpty)
                case .machines:
                    IconButton(.plus, "Add a machine") { model.open(.addMachine(nil)) }
                }
                IconButton(.settings, "Settings") { model.open(.settings(.root)) }
            }
        }
    }
}

/// Beside the list while nothing is open.
private struct QuietPage: View {
    let model: AppModel

    var body: some View {
        VStack(spacing: Space.x24) {
            Icon(.miniphant, size: 72).foregroundStyle(Theme.fillPressed)
            Button {
                model.open(.newSession(machine: nil, folder: nil))
            } label: {
                HStack(spacing: Space.x8) {
                    Icon(.plus, size: 18)
                    Text("New session")
                }
            }
            .buttonStyle(.smallPill)
            .disabled(model.coming.isEmpty)
        }
        .page(back: nil) { EmptyView() }
        .toolbar {
            HeaderItem(.topBarLeading) { Capsules { ListButton(model: model) } }
        }
    }
}

/// Puts the list beside the sessions away and brings it back. While it is not
/// in sight the button says that a session waits.
struct ListButton: View {
    let model: AppModel

    var body: some View {
        let shown = model.columns.showsList || model.peeks
        IconButton(.panelLeft, shown ? "Hide the list" : "Show the list") { model.toggleList() }
            .overlay(alignment: .topTrailing) {
                if !shown, !model.waiting.isEmpty {
                    Dot(color: Theme.attention).padding(Space.x8).allowsHitTesting(false)
                }
            }
    }
}

/// Sessions or machines, as two icons on one capsule.
private struct PageSwitch: View {
    @Binding var page: HomePage
    /// Whether a session waits, told while the machines are in front.
    let waits: Bool

    var body: some View {
        HStack(spacing: Space.x2) {
            side(.sessions, .messageSquare, "Sessions")
                .overlay(alignment: .topTrailing) {
                    if waits, page == .machines { Dot(color: Theme.attention).padding(Space.x4) }
                }
            side(.machines, .server, "Machines")
        }
        .padding(Space.x4)
        .background(Theme.fill, in: Capsule())
        .sensoryFeedback(.selection, trigger: page)
    }

    private func side(_ page: HomePage, _ symbol: Symbol, _ label: LocalizedStringKey) -> some View
    {
        let selected = self.page == page
        return Button {
            self.page = page
        } label: {
            Icon(symbol)
                .foregroundStyle(selected ? Theme.ink : Theme.tertiary)
                .frame(width: Size.iconButton, height: 36)
                .background(selected ? Theme.fillPressed : Theme.clear, in: Capsule())
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct Dressed: ViewModifier {
    let preferences: Preferences

    func body(content: Content) -> some View {
        content
            .modifier(Tinted())
            .environment(\.look, preferences.look)
            .environment(\.textScale, preferences.textSize / TextScale.usual)
            .preferredColorScheme(preferences.look.scheme(preferences.theme))
    }

    private struct Tinted: ViewModifier {
        @Environment(\.palette) private var palette
        func body(content: Content) -> some View { content.tint(Color(hex: palette.ink)) }
    }
}

extension View {
    /// The look and the text size the user chose.
    func dressed(_ preferences: Preferences) -> some View {
        modifier(Dressed(preferences: preferences))
    }
}

/// A session that has ended, and the way to go on where there is one.
private struct EndedPage: View {
    let model: AppModel
    let machine: HubSession
    /// As it was, if that is known.
    let session: Session?
    @ViewState private var going = false
    @ViewState private var failure: String?

    var body: some View {
        EmptyPage(symbol: .squareTerminal, title: "This session has ended.") {
            if let session, machine.control, session.agent == nil || session.conversation != nil {
                VStack(spacing: Space.x12) {
                    Button(session.agent == nil ? "Open a new shell" : "Go on") { goOn(session) }
                        .buttonStyle(.pill(.primary))
                        .disabled(going || machine.state != .connected)
                    if let failure { ErrorLine(text: failure) }
                }
            }
        }
    }

    private func goOn(_ session: Session) {
        going = true
        failure = nil
        Task {
            defer { going = false }
            do { try await model.goOn(with: session, on: machine) } catch {
                failure = error.userMessage
            }
        }
    }
}

/// A pushed screen, or why it cannot be shown any more.
private struct ScreenView: View {
    let model: AppModel
    let screen: Screen

    var body: some View {
        page.environment(\.column, Column(place: model.columns.place(of: screen), model: model))
    }

    @ViewBuilder
    private var page: some View {
        switch screen {
        case .session(let ref), .terminal(let ref), .execution(let ref), .files(let ref),
            .changes(let ref), .page(let ref), .subagents(let ref), .subagent(let ref, _):
            if let machine = model.machine(id: ref.machine) {
                if let session = machine.session(id: ref.session) {
                    SessionPage(model: model, machine: machine, session: session, screen: screen)
                        // Another session's screen starts anew.
                        .id(ref)
                } else if !machine.knowsSessions {
                    // A notification opened the app, which is not connected yet.
                    LoadingLine(text: "Connecting…").padding(Space.x16)
                        .frame(maxHeight: .infinity, alignment: .top)
                        .page(model.name(of: machine))
                } else {
                    EndedPage(model: model, machine: machine, session: model.ended(ref))
                        .page(model.name(of: machine))
                }
            }
        case .newSession(let machine, let folder):
            NewSessionView(model: model, preferred: machine, folder: folder)
        case .earlier(let query): EarlierView(model: model, query: query)
        case .machine(let id):
            if let machine = model.machine(id: id) { MachinePage(model: model, machine: machine) }
        case .check(let id):
            if let machine = model.machine(id: id) { CheckView(model: model, machine: machine) }
        case .anywhere(let id):
            if let machine = model.machine(id: id) { AnywherePage(model: model, machine: machine) }
        case .diagnostics(let id):
            if let machine = model.machine(id: id) {
                DiagnosticsPage(model: model, machine: machine)
            }
        case .addMachine(let id):
            AddMachineView(model: model, replaces: id.flatMap(model.machine(id:)))
        case .connectOverSsh(let id):
            SshPage(model: model, replaces: id.flatMap(model.machine(id:)))
        case .connected(let id, let other):
            if let machine = model.machine(id: id) {
                ConnectedPage(
                    model: model, machine: machine, notReplaced: other.flatMap(model.machine(id:)))
            }
        case .sshTerminal(let shell):
            SshTerminalPage(model: model, shell: shell)
        case .settings(let page):
            SettingsPageView(model: model, page: page)
        }
    }
}
