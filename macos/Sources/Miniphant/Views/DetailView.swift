import HubSession
import LayoutRules
import MphantFFI
import SessionRules
import SwiftUI

/// The pane beside the sidebar: what the chosen tab shows, or one line
/// saying why there is nothing to show.
struct DetailView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel

    var body: some View {
        if model.windowOpen {
            content
        } else {
            // Nobody is looking: no attach client, no polling.
            Color.clear
        }
    }

    @ViewBuilder
    private var content: some View {
        if model.showingInbox {
            InboxView(model: model)
        } else {
            switch model.tab {
            case .sessions:
                if model.newSession {
                    NewSessionView(model: model)
                } else {
                    SessionPanesView(model: model)
                }
            case .bots:
                // A machine without bots starts with what the user wants help
                // with, also where the bot last shown was removed.
                let empty = model.machinesForNewBot.first(where: \.bots.isEmpty)
                if let ref = model.bot, let machine = model.machine(id: ref.machine),
                    machine !== empty
                {
                    if machine.isStopped {
                        StoppedMachineView(model: model, machine: machine)
                    } else {
                        BotDetailView(model: model, machine: machine, ref: ref)
                    }
                } else if let empty {
                    RolePickerView(model: model, machine: empty)
                } else {
                    NothingSelected(model: model, text: lang.localized("No bot selected"))
                }
            }
        }
    }

}

/// Why a tab shows nothing: no machine yet, the first steps, or one line.
struct NothingSelected: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let text: String

    var body: some View {
        if model.machines.isEmpty {
            if model.localHub.available {
                FirstRunView(model: model)
            } else {
                EmptyNote(text: lang.localized("No machines yet")) {
                    Button(lang.localized("Add machine")) { model.pairing = .add }
                        .buttonStyle(.pill)
                }
            }
        } else if !model.showingInbox, model.isNew {
            NextStepsView(model: model)
        } else {
            EmptyNote(lang.localized(text))
        }
    }
}

/// The strip at the top of a pane, below the window's title bar: a name in
/// semibold, a secondary line beside it, and the pane's icon buttons at the
/// right.
struct PaneHeader<Trailing: View>: View {
    let name: String
    var detail = ""
    @ViewBuilder let trailing: Trailing
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x8) {
            Text(name)
                .text(.header, .semibold)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            Text(detail)
                .text(.body)
                .foregroundStyle(theme.secondary)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            trailing
        }
        .padding(.leading, Space.x20)
        .padding(.trailing, Space.x12)
        .frame(height: Size.header)
    }
}

extension PaneHeader where Trailing == EmptyView {
    init(name: String) {
        self.init(name: name) {}
    }
}

/// One session: its conversation, or its terminal when the hub cannot read
/// the conversation, and the right pane beside it with the terminal, the
/// files and the changes. A session on this Mac gets the real terminal;
/// anything else, and a device paired read-only, gets the hub's view of it.
struct SessionContentView: View {
    @Environment(\.appLanguage) private var lang
    let model: AppModel
    let machine: HubSession
    let session: Session
    @Environment(\.pane) private var pane

    @ViewState private var showingAgentTerminal = false
    private var ref: SessionRef { SessionRef(machine: machine.id, session: session.id) }

    var body: some View {
        GeometryReader { geometry in
            let width = geometry.size.width
            let state = model.pane(of: ref)
            let filled = state.open && model.filledPane == ref
            let paneWidth =
                filled ? width : state.open ? Layout.pane(share: state.share, width: width) : 0
            HStack(spacing: 0) {
                if !filled {
                    centre(paneOpen: state.open)
                        .frame(width: max(0, width - paneWidth))
                }
                if state.open {
                    SidePaneView(model: model, machine: machine, session: session, ref: ref) {
                        ShellTerminalView(model: model, machine: machine, session: session).id(ref)
                    }
                    .frame(width: paneWidth)
                    .overlay(alignment: .leading) {
                        if !filled { PaneGrip(model: model, ref: ref, width: width) }
                    }
                }
            }
        }
    }

    private func centre(paneOpen: Bool) -> some View {
        VStack(spacing: 0) {
            PaneHeader(name: session.name, detail: session.headerDetail(machine: machine.name)) {
                IconMenu(symbol: "ellipsis", label: lang.localized("More")) {
                    var entries: [MenuEntry] = []
                    if session.chat {
                        entries.append(
                            .item(
                                showingAgentTerminal
                                    ? lang.localized("Show chat")
                                    : lang.localized("Attach agent terminal")
                            ) {
                                showingAgentTerminal.toggle()
                            })
                    }
                    return entries + [
                        .item(lang.localized("Open a new herdr pane"), enabled: machine.control) {
                            if let id = pane.id { model.focusPane(id) }
                            model.openHerdrPane()
                        }
                    ]
                }
                IconButton(
                    symbol: "sidebar.right",
                    label: paneOpen ? lang.localized("Hide pane") : lang.localized("Show pane"),
                    on: paneOpen
                ) {
                    model.updatePane(of: ref) { $0.open.toggle() }
                }
            }
            .dimmedUnlessFocused()
            if session.chat && !showingAgentTerminal {
                SessionChatView(model: model, machine: machine, session: session)
                    .dimmedUnlessFocused()
            } else {
                agentTerminal
            }
        }
    }

    @ViewBuilder
    private var agentTerminal: some View {
        if machine.isLocal, machine.control {
            // Dims the terminal towards its own background, the rest towards the app's.
            LocalSessionView(model: model, machine: machine, session: session)
        } else {
            RemoteSessionView(model: model, machine: machine, session: session, notice: nil)
                .dimmedUnlessFocused()
        }
    }
}

/// The right pane's left edge: 1 px to see, wider to grab; a drag sets the
/// pane's share of the session's width.
private struct PaneGrip: View {
    let model: AppModel
    let ref: SessionRef
    /// The session's whole width, the pane's included.
    let width: Double
    /// The pane's width when the drag began.
    @ViewState private var start: Double?

    var body: some View {
        Color.clear
            .frame(width: Size.dividerGrip)
            .contentShape(Rectangle())
            .offset(x: -Size.dividerGrip / 2)
            .onHover { inside in
                if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
            }
            .gesture(
                DragGesture(coordinateSpace: .global)
                    .onChanged { drag in
                        guard width > 0 else { return }
                        let began =
                            start ?? Layout.pane(share: model.pane(of: ref).share, width: width)
                        start = began
                        let dragged = Layout.pane(
                            share: (began - drag.translation.width) / width, width: width)
                        model.updatePane(of: ref) { $0.share = dragged / width }
                    }
                    .onEnded { _ in start = nil }
            )
            .gesture(
                TapGesture(count: 2).onEnded {
                    model.updatePane(of: ref) { $0.share = SessionPaneState().share }
                })
    }
}

/// Shown while a machine's hub has not been reached yet.
struct ConnectingView: View {
    @Environment(\.appLanguage) private var lang
    let machine: HubSession

    var body: some View {
        VStack(spacing: Space.x8) {
            LoadingLine(text: lang.t("Connecting to “\(machine.name)”", "「\(machine.name)」に接続中"))
            if case .retrying(let reason) = machine.state {
                ErrorLine(message: reason)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: Size.sheet)
            }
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
        case .untrusted(let reason):
            // No button here on purpose: pairing again without checking the
            // hub would accept whatever answered in its place.
            VStack(spacing: Space.x8) {
                ErrorLine(
                    message: lang.t(
                        "“\(machine.name)” is not the hub you paired with",
                        "「\(machine.name)」はペアリングしたハブと異なります"))
                Text(
                    lang.t(
                        "The hub's certificate is not the one from the pairing link: its identity was reset, or something sits between this Mac and the hub. Check the hub on its machine first. Only if you reset it yourself, pair again from the Machine menu.\n\n\(reason)",
                        "ハブの証明書がペアリングリンクと異なります。ハブの識別情報がリセットされたか、通信が傍受されている可能性があります。まず接続先でハブを確認してください。ご自身でリセットした場合のみ「マシン」メニューから再ペアリングしてください。\n\n\(reason)"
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
        case .rejected:
            repair(
                lang.localized(
                    "The hub no longer knows this device, for example after “mphd revoke”"))
        case .linkMissing:
            repair(
                lang.t(
                    "The pairing link for “\(machine.name)” is missing from the Keychain",
                    "キーチェーンに「\(machine.name)」のペアリングリンクがありません"))
        case .connecting, .connected, .retrying:
            EmptyView()
        }
    }

    private func repair(_ explanation: String) -> some View {
        EmptyNote(text: explanation) {
            Button(lang.localized("Pair again")) { model.pairAgain(machine) }
                .buttonStyle(.pill)
        }
    }
}
