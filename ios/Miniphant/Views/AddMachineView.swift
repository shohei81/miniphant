import ConnectionRules
import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// Adds a machine: with the code it shows, a link that was copied there, or
/// over SSH; or connects one again.
struct AddMachineView: View {
    let model: AppModel
    /// The machine to connect again, e.g. after a revoke.
    let replaces: HubSession?
    @ViewState private var scans = false
    @ViewState private var connecting = false
    /// What was pasted is no link of Miniphant's.
    @ViewState private var pasted: String?
    @ViewState private var problem: Problem?
    /// The invitation that is being taken, to try it again.
    @ViewState private var link: String?
    /// What takes it, and the number of that attempt: one that was given up
    /// says nothing any more.
    @ViewState private var work: Task<Void, Never>?
    @ViewState private var attempt = 0
    /// Whether iOS lets the app through to the machine.
    @ViewState private var access = LocalNetworkAccess.free

    var body: some View {
        Group {
            if access != .free {
                KeptBackPage(access: access)
            } else if let problem {
                ProblemPage(
                    problem: problem, busy: connecting, scan: startScanning, paste: paste,
                    again: { if let link { connect(link) } })
            } else if let opened = model.invitation, let unreadable = Problem(reading: opened) {
                // Only an invitation may come from outside: a login would put a
                // machine of somebody else's in the place of one's own.
                ProblemPage(
                    problem: unreadable, busy: connecting, scan: startScanning, paste: paste,
                    again: {})
            } else if let opened = model.invitation {
                ConfirmPage(busy: connecting) {
                    connect(opened)
                } refuse: {
                    model.invitation = nil
                }
            } else {
                ways
            }
        }
        .page(back: .chevronLeft, goBack: problem == nil && access == .free ? nil : { startOver() })
        {
            PageTitle(
                name: replaces == nil
                    ? String(localized: "Add a machine") : String(localized: "Connect again"),
                detail: replaces.map(model.name(of:)))
        }
        .fullScreenCover(isPresented: $scans) {
            ScanPage { text in
                scans = false
                connect(text)
            }
        }
        // Another link was opened: what came of the last one is over.
        .onChange(of: model.invitation) { _, opened in
            if opened != nil { problem = nil }
        }
        .onDisappear {
            if !scans { model.invitation = nil }
            if access != .free { giveUp() }
        }
    }

    private func startOver() {
        if access != .free { giveUp() }
        (problem, model.invitation) = (nil, nil)
    }

    /// Nothing waits for iOS any more.
    private func giveUp() {
        work?.cancel()
        attempt += 1
        (connecting, access) = (false, .free)
    }

    private var ways: some View {
        CardPage {
            VStack(spacing: Space.x14) {
                Badge(symbol: .qrCode, size: 72)
                VStack(spacing: Space.x4) {
                    Text("Scan the code on the computer").type(.headline).foregroundStyle(Theme.ink)
                        .accessibilityAddTraits(.isHeader)
                    Text("Open Miniphant there and choose Add a phone. On a server, run mphd pair.")
                        .type(.detail).foregroundStyle(Theme.secondary)
                }
                .multilineTextAlignment(.center)
                Button(action: startScanning) {
                    HStack(spacing: Space.x8) {
                        if connecting { Spinner() } else { Icon(.camera) }
                        Text(connecting ? "Connecting…" : "Scan")
                    }
                }
                .buttonStyle(.pill(connecting ? .standard : .primary))
                .disabled(!Capture.hasCamera)
            }
            .padding(.horizontal, Space.x20)
            .padding(.top, 32)
            .padding(.bottom, Space.x20)
            .panel(Theme.card)
            CardSection(title: String(localized: "Without a code")) {
                CardGroup {
                    Button(action: paste) {
                        CardRow(
                            symbol: .clipboardPaste, title: String(localized: "Paste a link"),
                            detail: String(localized: "The one Copy link gives you"))
                    }
                    Button {
                        model.path.append(.connectOverSsh(replaces?.id))
                    } label: {
                        CardRow(
                            symbol: .keyRound, title: String(localized: "Connect over SSH"),
                            detail: String(localized: "For a server you sign in to")
                        ) { Leads() }
                    }
                }
                .buttonStyle(.cardRow)
            }
            if let pasted { ErrorLine(text: pasted) }
        }
        .disabled(connecting)
    }

    /// The camera starts with this tap, never by itself; that is also when
    /// the system asks whether it may.
    private func startScanning() {
        Task {
            if await Capture.cameraAllowed() { scans = true } else { problem = .camera }
        }
    }

    private func paste() {
        let text = UIPasteboard.general.string ?? ""
        if case .foreign? = Problem(reading: text) {
            // Nothing has begun yet: said where it was tried.
            problem = nil
            pasted = String(
                localized: "Paste the link that Copy link gives you. This is something else.")
        } else {
            connect(text)
        }
    }

    private func connect(_ text: String) {
        guard !connecting else { return }
        pasted = nil
        problem = nil
        if let unreadable = Problem(reading: text) {
            problem = unreadable
            return
        }
        link = text
        connecting = true
        attempt += 1
        work = Task { [attempt] in
            do {
                let machine = try await model.enroll(text) { said in
                    if attempt == self.attempt { access = said }
                }
                model.invitation = nil
                // The page may have been left meanwhile; the machine is there.
                if model.path.contains(where: \.isAddMachine) {
                    model.connected(to: machine, asked: replaces)
                }
            } catch {
                guard attempt == self.attempt else { return }
                model.invitation = nil
                problem = Problem(error)
            }
            if attempt == self.attempt { (connecting, access) = (false, .free) }
        }
    }
}

/// Why a code did not lead to a machine, and what helps.
enum Problem: Equatable {
    /// Used, or out of date.
    case used
    case unreachable
    case foreign
    /// Miniphant there is too old, or the code is from such a one.
    case tooOld
    /// The code is from a later version than this app.
    case newer
    case camera
    case other(String)

    /// What is wrong with the text itself; `nil` for an invitation.
    init?(reading text: String) {
        do {
            _ = try invitationMachineId(link: text.trimmingCharacters(in: .whitespacesAndNewlines))
            return nil
        } catch {
            self.init(error)
        }
    }

    init(_ error: any Error) {
        self =
            switch error {
            case EnrollError.Link(let link): Problem(link)
            case EnrollError.Used: .used
            case EnrollError.Unreachable: .unreachable
            case EnrollError.HubTooOld: .tooOld
            case EnrollError.Failed(let reason): .other(reason)
            case let link as LinkError: Problem(link)
            default: .other(error.userMessage)
            }
    }

    private init(_ error: LinkError) {
        self =
            switch error {
            case .Old: .tooOld
            case .Newer: .newer
            case .Unknown, .Invitation, .Login: .foreign
            }
    }

    var symbol: Symbol {
        switch self {
        case .used: .clock
        case .unreachable: .wifiOff
        case .foreign: .qrCode
        case .tooOld: .monitor
        case .newer: .smartphone
        case .camera: .camera
        case .other: .circleAlert
        }
    }

    var title: String {
        switch self {
        case .used: String(localized: "Scan a new code")
        case .unreachable: String(localized: "Check the machine and the network")
        case .foreign: String(localized: "Scan a code of Miniphant, or paste a link")
        case .tooOld: String(localized: "Update Miniphant there")
        case .newer: String(localized: "Update Miniphant on this phone")
        case .camera: String(localized: "Allow the camera")
        case .other: String(localized: "Scan a new code?")
        }
    }

    var detail: String {
        switch self {
        case .used:
            String(
                localized:
                    "Choose New code on the computer. Each one works once, for 10 minutes."
            )
        case .unreachable:
            String(
                localized:
                    "It has to be on, and both on the same network or on Tailscale. The same code still works."
            )
        case .foreign:
            String(localized: "The code of Add a phone or computer, or of mphd pair")
        case .tooOld: String(localized: "Run this line on it, then scan again.")
        case .newer:
            String(localized: "The code is from a newer version. Update, then scan again.")
        case .camera: String(localized: "Allow it in the system's settings, or paste a link.")
        case .other(let reason): reason
        }
    }
}

/// While iOS keeps the app from the machine. It goes on by itself once it no
/// longer does.
private struct KeptBackPage: View {
    let access: LocalNetworkAccess

    var body: some View {
        MiddlePage(
            symbol: .wifiOff,
            title: access == .denied
                ? String(localized: "Allow the local network")
                : String(localized: "Waiting for your answer"),
            detail: access.sentence(japanese: speaksJapanese) ?? ""
        ) {
            if access == .denied {
                Button("Open settings", action: openSystemSettings).buttonStyle(.pill(.primary))
            }
        }
    }
}

private struct ProblemPage: View {
    let problem: Problem
    let busy: Bool
    let scan: () -> Void
    let paste: () -> Void
    let again: () -> Void

    var body: some View {
        MiddlePage(symbol: problem.symbol, title: problem.title, detail: problem.detail) {
            switch problem {
            case .unreachable:
                // The code was not used: the same one still does.
                Button(action: again) {
                    HStack(spacing: Space.x8) {
                        if busy { Spinner() }
                        Text("Try again")
                    }
                }
                .buttonStyle(.pill(.primary))
                .disabled(busy)
            case .camera:
                Button("Open settings", action: openSystemSettings)
                    .buttonStyle(.pill(.primary))
                Button("Paste a link", action: paste).buttonStyle(.pill)
            default:
                if problem == .tooOld { InstallLine() }
                Button(action: scan) {
                    HStack(spacing: Space.x8) {
                        Icon(.camera)
                        Text("Scan again")
                    }
                }
                .buttonStyle(.pill(.primary))
                .disabled(!Capture.hasCamera)
                if problem == .foreign {
                    Button("Paste a link", action: paste).buttonStyle(.pill)
                }
            }
        }
    }
}

/// Before a link is taken that came from outside the app: any page on the web
/// can open one, and it need not lead to a machine of the user's.
private struct ConfirmPage: View {
    let busy: Bool
    let agree: () -> Void
    let refuse: () -> Void

    var body: some View {
        MiddlePage(
            symbol: .link, title: String(localized: "Connect to this machine?"),
            detail: String(
                localized:
                    "The link gives this phone access to it. Go on only if it comes from a machine of your own."
            )
        ) {
            Button(action: agree) {
                HStack(spacing: Space.x8) {
                    if busy { Spinner() }
                    Text(busy ? "Connecting…" : "Connect")
                }
            }
            .buttonStyle(.pill(.primary))
            Button("Not now", action: refuse).buttonStyle(.pill)
        }
        .disabled(busy)
    }
}

/// One thing to say in the middle of a page, and what to do about it.
private struct MiddlePage<Actions: View>: View {
    let symbol: Symbol
    let title: String
    let detail: String
    @ViewBuilder let actions: Actions

    var body: some View {
        ScrollView {
            VStack(spacing: Space.x16) {
                Badge(symbol: symbol, size: 72)
                VStack(spacing: Space.x6) {
                    Text(verbatim: title).type(.headline).foregroundStyle(Theme.ink)
                        .accessibilityAddTraits(.isHeader)
                    Text(verbatim: detail).type(.detail).foregroundStyle(Theme.secondary)
                        .padding(.horizontal, Space.x12)
                }
                .multilineTextAlignment(.center)
                VStack(spacing: Space.x8) { actions }
            }
            .padding(.horizontal, Space.x16)
            .padding(.bottom, 40)
            .measured(Size.alone)
            .containerRelativeFrame(.vertical)
        }
        .scrollBounceBehavior(.basedOnSize)
    }
}

/// The camera over the whole screen, until it sees an invitation. Any other
/// code is named as such, and it goes on looking.
struct ScanPage: View {
    let found: (String) -> Void
    @ViewState private var foreign = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ZStack {
            QRScanner { text in
                if Problem(reading: text) == .foreign { foreign = true } else { found(text) }
            }
            .ignoresSafeArea()
            .accessibilityHidden(true)
            VStack(spacing: 0) {
                ZStack {
                    Text("Scan the code").type(.title).accessibilityAddTraits(.isHeader)
                    HStack {
                        Button {
                            dismiss()
                        } label: {
                            Icon(.x, size: 22)
                                .frame(width: Size.iconButton, height: Size.iconButton)
                                .background(.black.opacity(0.45), in: Circle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Close")
                        Spacer()
                    }
                }
                .padding(.horizontal, Space.x16)
                .frame(height: 56)
                Spacer(minLength: 0)
                RoundedRectangle(cornerRadius: 24).strokeBorder(.white, lineWidth: 3)
                    .aspectRatio(1, contentMode: .fit)
                    .frame(maxWidth: 264)
                Spacer(minLength: 0)
                Text(
                    foreign
                        ? "Look for the code of Add a phone, or of mphd pair. This is another kind."
                        : "The code of Add a phone or computer, or of mphd pair"
                )
                .type(.detail)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 32)
                .padding(.bottom, Space.x24)
            }
            .foregroundStyle(.white)
            .shadow(color: .black.opacity(0.4), radius: 6)
        }
        .background(.black)
        .statusBarHidden(false)
        .environment(\.colorScheme, .dark)
        .onChange(of: foreign) { _, foreign in
            if foreign {
                AccessibilityNotification.Announcement(
                    String(
                        localized:
                            "Look for the code of Add a phone, or of mphd pair. This is another kind."
                    )
                ).post()
            }
        }
    }
}

/// A machine was added: it, and those that came along with it.
struct ConnectedPage: View {
    let model: AppModel
    let machine: HubSession
    /// The one the user wanted connected again, when this is another.
    let notReplaced: HubSession?
    /// The machines that came by themselves while this was on screen: listed
    /// here, they are told of.
    @ViewState private var came: [String] = []

    var body: some View {
        let others = model.arrivals[machine.id] ?? []
        let along = model.shown.filter {
            $0.id != machine.id && $0.machineId.map(came.contains) == true
        }
        ScrollView {
            VStack(spacing: Space.x14) {
                Badge(symbol: .check, size: 72, color: Theme.addedText)
                VStack(spacing: Space.x4) {
                    Text("Connected to \(model.name(of: machine))").type(.headline)
                        .foregroundStyle(Theme.ink)
                        .accessibilityAddTraits(.isHeader)
                    if let notReplaced {
                        Text(
                            "This is another machine than \(model.name(of: notReplaced)), whose entry stays as it was."
                        )
                        .type(.detail).foregroundStyle(Theme.secondary)
                    }
                    if !along.isEmpty || others.contains(where: { $0.machine != nil }) {
                        Text("The other machines of \(model.name(of: machine)) came along.")
                            .type(.detail).foregroundStyle(Theme.secondary)
                    }
                }
                .multilineTextAlignment(.center)
                CardGroup {
                    here(machine)
                    ForEach(along) { here($0) }
                    ForEach(others) { other in
                        if let id = other.machine {
                            if let machine = model.machine(id: id) { here(machine) }
                        } else if let reason = other.missed {
                            CardRow(symbol: .server, title: other.name, detail: reason) {
                                Icon(.wifiOff).foregroundStyle(Theme.tertiary)
                            }
                            .accessibilityElement(children: .combine)
                        } else {
                            CardRow(
                                symbol: .server, title: other.name,
                                detail: String(localized: "Connecting…")
                            ) { Spinner() }
                        }
                    }
                }
                .padding(.top, 6)
                if model.ssh(of: machine) == nil, !model.isOnTailscale(machine) {
                    CardGroup {
                        Button {
                            model.path.append(.anywhere(machine.id))
                        } label: {
                            CardRow(
                                symbol: .globe, title: String(localized: "Works at home"),
                                detail: String(localized: "Set it up for everywhere")
                            ) { Leads() }
                        }
                        .buttonStyle(.cardRow)
                    }
                }
            }
            .padding(.horizontal, Space.x16)
            .padding(.top, 72)
            .padding(.bottom, Space.x24)
            .measured(Size.form + 2 * Space.x16)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            BottomButton {
                model.page = .sessions
                model.path = []
            } label: {
                Text("Show sessions")
            }
        }
        .page(back: nil) { EmptyView() }
        .toolbar(.hidden, for: .navigationBar)
        .sensoryFeedback(.success, trigger: machine.id)
        .onChange(of: model.devices.added, initial: true) { _, added in
            guard !added.isEmpty else { return }
            came += added.compactMap(\.machine).filter { !came.contains($0) }
            model.devices.told(added)
        }
    }

    /// It is this phone's now, whether or not it answers at this moment.
    private func here(_ machine: HubSession) -> some View {
        CardRow(
            symbol: model.symbol(of: machine), title: model.name(of: machine),
            detail: detail(of: machine)
        ) { Icon(.check).foregroundStyle(Theme.addedText) }
        .accessibilityElement(children: .combine)
    }

    private func detail(of machine: HubSession) -> String {
        guard machine.state == .connected else { return model.stateText(of: machine) }
        let sessions = String(localized: "\(machine.sessions.count) sessions")
        return machine.control ? sessions : String(localized: "\(sessions) · only watches")
    }
}
