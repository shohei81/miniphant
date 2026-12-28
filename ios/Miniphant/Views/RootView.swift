import HubSession
import MphantFFI
import SwiftUI

/// The two lists, sessions and machines, and whatever was opened over them.
struct RootView: View {
    @Bindable var model: AppModel

    var body: some View {
        NavigationStack(path: $model.path) {
            Group {
                switch model.page {
                case .sessions: HomeView(model: model)
                case .machines: MachinesView(model: model)
                }
            }
            .page(back: nil) { EmptyView() }
            .toolbar { header }
            .navigationDestination(for: Screen.self) { ScreenView(model: model, screen: $0) }
        }
        .dressed(model.preferences)
        .onChange(of: model.path) { model.frontChanged() }
        .onChange(of: model.devices.untold) { before, now in
            for news in now where !before.contains(news) {
                AccessibilityNotification.Announcement(News.text(of: news)).post()
            }
        }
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
                        model.path.append(.newSession(machine: nil, folder: nil))
                    }
                    .disabled(model.coming.isEmpty)
                case .machines:
                    IconButton(.plus, "Add a machine") { model.path.append(.addMachine(nil)) }
                }
                IconButton(.settings, "Settings") { model.path.append(.settings(.root)) }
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
        switch screen {
        case .session(let ref), .terminal(let ref), .execution(let ref), .files(let ref),
            .changes(let ref), .subagents(let ref), .subagent(let ref, _):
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
