import HubSession
import MphantFFI
import SwiftUI

/// A session's terminal on the whole screen.
struct SessionTerminalPage: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    let open: OpenSession
    let screen: Screen
    @ViewState private var dialogs = SessionDialogs()
    @Environment(\.ground) private var ground

    private var live: LiveTerminal { open.live }

    var body: some View {
        VStack(spacing: 0) {
            if machine.state != .connected {
                ConnectionLine(
                    state: model.stateText(of: machine), connecting: machine.state == .connecting)
            }
            if let failure = dialogs.failure {
                ErrorLine(text: failure).padding(.horizontal, Space.x16)
            }
            TerminalScreen(
                live: live, preferences: model.preferences,
                keys: Keys(model: model, front: .screen(screen)), controls: machine.control, connected: machine.state == .connected)
        }
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules {
                    TerminalSizeMenu(preferences: model.preferences, controls: machine.control)
                    TerminalCopyButton(live: live)
                    if !session.chat {
                        SessionMenu(
                            model: model, machine: machine, session: session, dialogs: dialogs,
                            state: live.state)
                    }
                }
            }
        }
        .page {
            PageTitle(
                agent: session.agent, name: session.name,
                detail: [session.runs, live.state.map { "\($0.cols) × \($0.rows)" }]
                    .compactMap { $0 }.joined(separator: " · "))
        }
        .sessionDialogs(dialogs) { model.closed($0) }
        .showsLive(
            open, colors: ground.terminal, connected: machine.state == .connected,
            renewals: model.renewals[machine.id] ?? 0
        )
        .onAppear { fit() }
        .onChange(of: model.preferences.terminalKeepsSize) { fit() }
    }

    private func fit() {
        live.fit(machine.control && !model.preferences.terminalKeepsSize)
    }
}

/// A shell on a machine over SSH, on the whole screen; it ends with its
/// connection.
struct SshTerminalPage: View {
    let model: AppModel
    let shell: SshShell
    private var preferences: Preferences { model.preferences }
    @Environment(\.ground) private var ground
    @ViewState private var opened = 0

    var body: some View {
        VStack(spacing: Space.x8) {
            TerminalScreen(
                live: shell.live, preferences: preferences,
                keys: Keys(model: model, front: .screen(.sshTerminal(shell))), controls: true,
                connected: true)
            if shell.live.problem != nil {
                Button("Open again") { opened += 1 }
                    .buttonStyle(.pill)
                    .padding(.horizontal, Space.x16)
                    .padding(.bottom, Space.x8)
            }
        }
        .page(back: .chevronLeft) {
            PageTitle(
                agent: .some(nil), name: shell.access.host,
                detail: "\(shell.access.user) · SSH" + size)
        }
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules {
                    TerminalSizeMenu(preferences: preferences, controls: false)
                    TerminalCopyButton(live: shell.live)
                }
            }
        }
        .task(id: opened) {
            // One that was left for the page it was opened from still runs.
            guard shell.live.screen == nil || opened > 0 else { return }
            // Its size is known once the page is laid out.
            try? await Task.sleep(for: .milliseconds(50))
            await shell.open(colors: ground.terminal)
        }
        // What it was opened for is done: back to who wanted that.
        .onChange(of: shell.live.ended) { _, ended in
            if ended, shell.line != nil { model.path.removeAll { $0 == .sshTerminal(shell) } }
        }
    }

    private var size: String { shell.live.state.map { " · \($0.cols) × \($0.rows)" } ?? "" }
}

/// Keeps the phone's screen on while a terminal that wants it is up. The next
/// one appears before the last one is gone, so each speaks for itself.
@MainActor
final class ScreenLight {
    static let shared = ScreenLight { UIApplication.shared.isIdleTimerDisabled = $0 }

    private var wanted: Set<UUID> = []
    private let stayOn: (Bool) -> Void

    init(_ stayOn: @escaping (Bool) -> Void) { self.stayOn = stayOn }

    func keep(_ on: Bool, for terminal: UUID) {
        if on { wanted.insert(terminal) } else { wanted.remove(terminal) }
        stayOn(!wanted.isEmpty)
    }
}

/// A live terminal with its row of keys over the keyboard.
struct TerminalScreen: View {
    let live: LiveTerminal
    @Bindable var preferences: Preferences
    let keys: Keys
    let controls: Bool
    let connected: Bool
    @ViewState private var typing = false
    @ViewState private var room = CGSize.zero
    @ViewState private var id = UUID()

    var body: some View {
        VStack(spacing: 0) {
            if let problem = live.problem {
                ErrorLine(text: problem).padding(Space.x16)
            } else if live.state == nil {
                LoadingLine(text: "Opening the terminal…").padding(Space.x16)
            }
            TerminalView(
                live: live, fontSize: $preferences.terminalFontSize,
                typing: Binding(get: { typing }, set: { typing = $0 && controls })
            )
            .allowsHitTesting(live.state != nil)
            .overlay(alignment: .bottomTrailing) {
                if live.isAway {
                    Button {
                        live.returnToEnd()
                    } label: {
                        HStack(spacing: Space.x6) {
                            Icon(.arrowDown, size: 16)
                            Text("Latest").type(.control)
                        }
                        .foregroundStyle(Theme.ink)
                        .padding(.horizontal, Space.x14)
                        .frame(minHeight: Size.tab)
                    }
                    .buttonStyle(.plain)
                    .panel(floats: true)
                    .padding(Space.x12)
                }
            }
            Hairline()
            if controls {
                KeyRow(live: live, keys: preferences.keyRow)
                    .disabled(!connected)
            } else {
                EmptyLine(
                    text:
                        "Watching only. To type from here, connect again with a code for May type.")
            }
        }
        .measuresTerminal(live, fontSize: preferences.terminalFontSize, room: $room)
        .takesKeys(keys, has: typing) { typing = controls }
        .onAppear { ScreenLight.shared.keep(preferences.keepsScreenOn, for: id) }
        .onDisappear { ScreenLight.shared.keep(false, for: id) }
    }
}

struct TerminalSizeMenu: View {
    @Bindable var preferences: Preferences
    /// Whether the terminal's own size can be chosen here.
    let controls: Bool

    var body: some View {
        Menu {
            if controls {
                Picker("Size", selection: $preferences.terminalKeepsSize) {
                    Label("Fit to this phone", symbol: .smartphone).tag(false)
                    Label("As on the desktop", symbol: .laptop).tag(true)
                }
            }
            Section {
                Button("Larger text", symbol: .plus) { step(1) }
                Button("Smaller text", symbol: .circleMinus) { step(-1) }
                Button("Reset text size", symbol: .reset) {
                    preferences.terminalFontSize = TerminalView.defaultSize
                }
            }
        } label: {
            IconSpot(symbol: .aLargeSmall)
        }
        .menuActionDismissBehavior(.disabled)
        .plainMenu()
        .accessibilityLabel("Size")
    }

    private func step(_ way: CGFloat) {
        let size = preferences.terminalFontSize + way
        preferences.terminalFontSize =
            min(max(size, TerminalView.sizes.lowerBound), TerminalView.sizes.upperBound)
    }
}

struct TerminalCopyButton: View {
    let live: LiveTerminal
    @ViewState private var copied = 0
    @ViewState private var shown = false

    var body: some View {
        IconButton(shown ? .check : .copy, "Copy what is shown") {
            UIPasteboard.general.string = live.shown
            copied += 1
        }
        .sensoryFeedback(.success, trigger: copied)
        .task(id: copied) {
            guard copied > 0 else { return }
            shown = true
            try? await Task.sleep(for: .seconds(2))
            shown = false
        }
    }
}

/// Tells a terminal how much of it fits this phone.
private struct MeasuresTerminal: ViewModifier {
    let live: LiveTerminal
    let fontSize: CGFloat
    @Binding var room: CGSize
    /// Nobody else shows it.
    let counts: Bool
    /// What is under the terminal.
    let below: CGFloat

    func body(content: Content) -> some View {
        // As if no keyboard were in the way: showing it must not change the
        // size of the agent's terminal each time.
        content.background {
            GeometryReader { proxy in
                Color.clear.onChange(of: proxy.size, initial: true) { _, size in
                    room = size
                    measured()
                }
            }
            .ignoresSafeArea(.keyboard)
        }
        .onChange(of: fontSize) { measured() }
        .onChange(of: counts) { measured() }
    }

    private func measured() {
        guard room.width > 0, counts else { return }
        let grid = TerminalGrid(cell: TerminalFont(size: fontSize).cell)
        let (cols, rows) = grid.fitting(
            CGSize(width: room.width, height: room.height - below))
        live.measured(ScreenSize(cols: cols, rows: rows))
    }
}

/// Keeps a session's terminal attached while one of its screens is up.
private struct ShowsLive: ViewModifier {
    let open: OpenSession
    let colors: TerminalColors
    let connected: Bool
    let renewals: Int

    func body(content: Content) -> some View {
        content
            .onAppear { show() }
            // A terminal attaches again by itself after a lost connection, but
            // not after a pairing it knows nothing of.
            .onChange(of: renewals) { reopen() }
            .onChange(of: connected) { _, connected in
                if connected, open.live.problem != nil { reopen() }
            }
            // A program that asks for the colours is told those of the theme.
            .onChange(of: colors) { reopen() }
    }

    private func show() {
        open.live.open(open.ref.session, on: open.machine, colors: colors)
    }

    private func reopen() {
        open.live.close()
        show()
    }
}

extension View {
    func measuresTerminal(
        _ live: LiveTerminal, fontSize: CGFloat, room: Binding<CGSize>, counts: Bool = true,
        over below: CGFloat = Size.key + 2 * Space.x6
    ) -> some View {
        modifier(
            MeasuresTerminal(
                live: live, fontSize: fontSize, room: room, counts: counts, below: below))
    }

    func showsLive(
        _ open: OpenSession, colors: TerminalColors, connected: Bool, renewals: Int
    ) -> some View {
        modifier(ShowsLive(open: open, colors: colors, connected: connected, renewals: renewals))
    }
}
