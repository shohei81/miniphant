import HubSession
import MphantFFI
import SwiftUI

/// A card for each machine: how it is connected, what runs there, and a switch
/// that leaves it out; and under them what is left of the agents' limits.
struct MachinesView: View {
    let model: AppModel

    private struct InSight: Equatable {
        let active: Bool
        let connected: [UUID]
    }

    var body: some View {
        Group {
            if model.machines.isEmpty {
                VStack(spacing: Space.x12) {
                    NewsCards(model: model).padding(.horizontal, Space.x16)
                    EmptyPage(
                        symbol: .server, title: "Add your first machine",
                        detail: String(
                            localized:
                                "The one your agents run on, with the code it shows or over SSH.")
                    ) { EmptyView() }
                }
                .padding(.top, Space.x8)
            } else {
                ScrollView {
                    VStack(spacing: Space.x12) {
                        NewsCards(model: model)
                        CameAlongCards(model: model)
                        ForEach(model.machines) { machine in
                            MachineCard(model: model, machine: machine)
                        }
                        UsageSection(model: model)
                    }
                    .padding(.horizontal, Space.x16)
                    .padding(.top, Space.x8)
                    .padding(.bottom, Space.x16)
                    .keepsPlace(model.list.place)
                }
                .refreshable {
                    model.reconnectAll()
                    await model.refreshUsage()
                }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            BottomButton {
                model.open(.addMachine(nil))
            } label: {
                Icon(.plus)
                Text("Add a machine")
            }
        }
        .task(id: InSight(active: model.active, connected: model.connectedMachines)) {
            while model.active, !Task.isCancelled {
                await model.refreshUsage(lately: 45)
                try? await Task.sleep(for: .seconds(60))
            }
        }
    }
}

/// Which machines came with another while nobody watched, until it is read.
struct CameAlongCards: View {
    let model: AppModel

    var body: some View {
        ForEach(model.machines.filter { model.unannounced[$0.id] != nil }) { machine in
            let names = (model.unannounced[machine.id] ?? [])
                .compactMap(model.machine(id:)).map(model.name(of:))
            ToldCard(close: { model.announced(machine.id) }) {
                Text("The other machines of \(model.name(of: machine)) came along.")
                    .type(.detail).foregroundStyle(Theme.secondary)
                Text(
                    verbatim: names.joined(
                        separator: String(localized: "list.separator", defaultValue: ", "))
                )
                .type(.contentStrong).foregroundStyle(Theme.ink)
            }
        }
    }
}

private struct MachineCard: View {
    let model: AppModel
    let machine: HubSession

    var body: some View {
        let off = model.isOff(machine)
        let name = model.name(of: machine)
        let isOpen = !model.columns.isOne && model.path.first == .machine(machine.id)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.x12) {
                Icon(model.ssh(of: machine) == nil ? .laptop : .server).foregroundStyle(Theme.ink)
                Text(verbatim: name).type(.contentStrong).foregroundStyle(Theme.ink).lineLimit(1)
                Spacer(minLength: 0)
                Switch(
                    label: String(localized: "Show \(name)"),
                    isOn: Binding(get: { !off }, set: { model.setOff(machine, !$0) }))
            }
            HStack(spacing: Space.x8) {
                if !off {
                    Dot(color: machine.state == .connected ? Theme.addedText : Theme.tertiary)
                }
                Text(verbatim: state(off: off)).type(.control).foregroundStyle(Theme.secondary)
            }
            .padding(.leading, 20 + Space.x12)
            .padding(.top, Space.x4)
        }
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x14)
        .padding(.bottom, Space.x16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .panel(isOpen ? Theme.fill : Theme.card)
        .answersPointer(RoundedRectangle(cornerRadius: Radius.panel))
        .accessibilityAddTraits(isOpen ? .isSelected : [])
        .onTapGesture { model.open(.machine(machine.id)) }
        .accessibilityElement(children: .contain)
        .accessibilityAction(named: "Open \(name)") { model.open(.machine(machine.id)) }
    }

    private func state(off: Bool) -> String {
        let state = model.stateText(of: machine)
        guard !off, machine.state == .connected else { return state }
        return state + " · " + String(localized: "\(machine.sessions.count) sessions")
    }
}

/// One machine: how it is reached, what to start there, its name, and leaving
/// it.
struct MachinePage: View {
    @Bindable var model: AppModel
    let machine: HubSession
    @ViewState private var folders: [KnownFolder] = []
    @ViewState private var renames = false
    @ViewState private var name = ""
    @ViewState private var removes = false
    @ViewState private var removesEverywhere = false
    @ViewState private var trusts = false
    @ViewState private var busy = false
    @ViewState private var failure: String?

    private var controls: Bool { machine.control && machine.state == .connected }
    /// What the user's other devices know the machine by.
    private var id: String { model.machineId(of: machine) ?? "" }

    var body: some View {
        let isShared = model.devices.isShared(id)
        CardPage {
            if let failure { ErrorLine(text: failure) }
            trouble
            CardGroup {
                Button {
                    model.path.append(.check(machine.id))
                } label: {
                    CardRow(
                        symbol: .activity, title: String(localized: "Check the connection"),
                        detail: model.answeredIn[machine.id].map {
                            String(localized: "Answered in \($0) ms")
                        }
                    ) { Leads() }
                }
                Button {
                    model.path.append(.diagnostics(machine.id))
                } label: {
                    CardRow(symbol: .info, title: String(localized: "Diagnostics")) { Leads() }
                }
                reached
                if !model.isOff(machine), model.ssh(of: machine) == nil {
                    Button {
                        model.path.append(.anywhere(machine.id))
                    } label: {
                        CardRow(
                            symbol: .globe,
                            title: String(localized: "Use \(model.name(of: machine)) from anywhere")
                        ) { Leads() }
                    }
                }
                Button(action: openShell) {
                    CardRow(symbol: .squareTerminal, title: String(localized: "Open a shell")) {
                        Leads()
                    }
                }
                .disabled(!controls && model.ssh(of: machine) == nil || busy)
            }
            .buttonStyle(.cardRow)
            if !folders.isEmpty, controls {
                CardSection(title: String(localized: "Folders used last")) {
                    CardGroup {
                        ForEach(folders, id: \.path) { folder in
                            Button {
                                model.path.append(
                                    .newSession(machine: machine.id, folder: folder.path))
                            } label: {
                                FolderRow(folder: folder, machine: machine) {
                                    Icon(.plus, size: 18).foregroundStyle(Theme.tertiary)
                                }
                            }
                            .accessibilityHint("New session")
                        }
                    }
                    .buttonStyle(.cardRow)
                }
            }
            CardSection(
                title: String(localized: "This machine"),
                footer: isShared
                    ? String(
                        localized:
                            "Its sessions go on. Removed from this phone alone, it does not come back by itself."
                    ) : String(localized: "Its sessions go on. Only this phone forgets it.")
            ) {
                CardGroup {
                    Button {
                        name = machine.customName ?? ""
                        renames = true
                    } label: {
                        CardRow(symbol: .pencil, title: String(localized: "Rename"))
                    }
                    if let sharing = model.devices.sharing[id] {
                        Button {
                            model.devices.askToShare(id)
                        } label: {
                            CardRow(
                                symbol: .monitorSmartphone,
                                title: String(localized: "Give it to your other devices"),
                                detail: listed(sharing.others.map(\.name)))
                        }
                    }
                    Button {
                        removes = true
                    } label: {
                        CardRow(
                            symbol: .trash, title: String(localized: "Remove from this phone"),
                            destructive: true)
                    }
                    .modifier(
                        AsksToRemove(model: model, machine: machine, isAsked: $removes, at: true))
                    if isShared {
                        Button {
                            removesEverywhere = true
                        } label: {
                            CardRow(
                                symbol: .trash,
                                title: String(localized: "Remove from all my devices"),
                                destructive: true)
                        }
                        .modifier(
                            AsksToRemoveEverywhere(
                                model: model, machine: machine, isAsked: $removesEverywhere,
                                at: true))
                    }
                }
                .buttonStyle(.cardRow)
            }
        }
        .page(model.name(of: machine), detail: model.stateText(of: machine))
        .task(id: machine.state == .connected) {
            guard controls, let options = try? await machine.startOptions() else { return }
            folders = Array(options.folders.filter { $0.usedAt != nil }.prefix(5))
        }
        .alert("Rename", isPresented: $renames) {
            TextField(machine.hubName ?? "", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Save") { model.rename(machine, to: name) }
        } message: {
            Text("Only on this phone. Leave empty to use the machine’s own name.")
        }
        .modifier(AsksToRemove(model: model, machine: machine, isAsked: $removes, at: false))
        .modifier(
            AsksToRemoveEverywhere(
                model: model, machine: machine, isAsked: $removesEverywhere, at: false))
        .sheet(isPresented: $trusts) {
            if case .hostKeyChanged(let key, let fingerprint) = machine.state {
                HostKeySheet(
                    host: model.ssh(of: machine)?.host ?? model.name(of: machine), hostKey: key,
                    fingerprint: fingerprint, changed: true
                ) { model.trust(key, of: machine) }
            }
        }
    }

    /// How it is reached: over SSH as the user set it up, else as the two
    /// find each other now.
    @ViewBuilder
    private var reached: some View {
        if let ssh = model.ssh(of: machine) {
            Button {
                model.connectAgain(machine, from: .machine(machine.id))
            } label: {
                CardRow(
                    symbol: .waypoints, title: String(localized: "How it is reached"),
                    detail: String(localized: "\(ssh.user)@\(ssh.host), port \(String(ssh.port))"),
                    value: RowValue(text: "SSH")
                ) { Leads() }
            }
        } else if let route = machine.route {
            CardRow(
                symbol: .waypoints, title: String(localized: "How it is reached"),
                value: RowValue(text: route.name)
            )
            .accessibilityElement(children: .combine)
        }
    }

    /// What the user has to do something about, and the way to it.
    @ViewBuilder
    private var trouble: some View {
        if !model.isOff(machine) {
            if let kept = model.kept[machine.id], let said = kept.sentence(japanese: speaksJapanese)
            {
                VStack(alignment: .leading, spacing: Space.x12) {
                    ErrorLine(text: said)
                    if kept == .denied {
                        Button("Open settings", action: openSystemSettings).buttonStyle(.pill)
                    }
                }
            } else if shutOut == nil, let silence = model.silence(of: machine) {
                AwayCard(
                    model: model, machine: machine, silence: silence, from: .machine(machine.id))
            } else if shutOut == nil, case .retrying(_, let trouble) = machine.state {
                LoadingLine(text: trouble.reconnecting)
            } else if machine.state == .connected, !machine.control {
                VStack(alignment: .leading, spacing: Space.x12) {
                    Text(
                        "Watching only. To type from here, connect again with a code for May type."
                    )
                    .type(.control).foregroundStyle(Theme.secondary)
                    Button("Connect again") { model.connectAgain(machine, from: .machine(machine.id)) }.buttonStyle(.pill)
                }
            } else if let trouble = shutOut ?? machine.trouble {
                VStack(alignment: .leading, spacing: Space.x12) {
                    ErrorLine(text: trouble)
                    if case .hostKeyChanged = machine.state {
                        Button("Compare the fingerprint") { trusts = true }.buttonStyle(.pill)
                    } else if machine.needsConnecting {
                        Button("Connect again") { model.connectAgain(machine, from: .machine(machine.id)) }
                            .buttonStyle(.pill)
                    } else if machine.state == .hubStopped {
                        Button(action: startHub) {
                            HStack(spacing: Space.x8) {
                                if busy { Spinner() }
                                Text("Start it")
                            }
                        }
                        .buttonStyle(.pill)
                        .disabled(busy)
                    } else if machine.state == .outdated {
                        InstallLine()
                    }
                }
            }
        }
    }

    /// Why it lets this phone in no more, when one of the user's devices said so.
    private var shutOut: String? {
        machine.state == .connected
            ? nil : model.devices.shutOut(at: id).map { News.text(of: [$0]) }
    }

    private func startHub() {
        run { try await model.startHub(of: machine) }
    }

    /// A session on the hub, which outlives the connection; without a hub a
    /// shell over SSH, where that is the way there.
    private func openShell() {
        run {
            if controls {
                try await model.openShell(on: machine)
            } else if let access = model.ssh(of: machine) {
                let auth = try await model.auth(for: access, of: machine.id)
                model.path.append(.sshTerminal(model.sshShell(on: access, auth: auth)))
            }
        }
    }

    private func run(_ action: @escaping @MainActor () async throws -> Void) {
        busy = true
        Task {
            do {
                try await action()
                failure = nil
            } catch let error as SshError {
                let ssh = model.ssh(of: machine)
                failure = error.sentence(host: ssh?.host ?? "", withPassword: ssh?.key == nil)
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}

/// Asks before this phone forgets a machine, `at` its button or for the page.
private struct AsksToRemove: ViewModifier {
    let model: AppModel
    let machine: HubSession
    @Binding var isAsked: Bool
    let at: Bool

    func body(content: Content) -> some View {
        content.asks("Remove \(model.name(of: machine))?", isPresented: $isAsked, at: at) {
            Button("Remove from this phone", role: .destructive) {
                model.path.removeAll { $0.machine == machine.id }
                model.remove(machine)
            }
        } message: {
            if model.devices.isShared(model.machineId(of: machine) ?? "") {
                Text("Your other devices keep it. To have it here again, add it with a code.")
            } else {
                Text(
                    "To end this phone's access on the machine as well, remove it there in Settings › Devices, or run \"mphd revoke\"."
                )
            }
        }
    }
}

private struct AsksToRemoveEverywhere: ViewModifier {
    let model: AppModel
    let machine: HubSession
    @Binding var isAsked: Bool
    let at: Bool

    func body(content: Content) -> some View {
        content.asks(
            "Remove \(model.name(of: machine)) from all your devices?", isPresented: $isAsked,
            at: at
        ) {
            // The page goes with the machine.
            Button("Remove from all my devices", role: .destructive) {
                model.devices.removeMachine(model.machineId(of: machine) ?? "")
            }
        } message: {
            Text("None of them opens its sessions any more, which go on there.")
        }
    }
}

/// What this phone and the machine know of what may be wrong between them and
/// in its sessions, as one text to send along.
struct DiagnosticsPage: View {
    let model: AppModel
    let machine: HubSession
    @ViewState private var text: String?

    private struct InSight: Equatable {
        let active: Bool
        let state: HubSession.State
    }

    var body: some View {
        ScrollView {
            Group {
                if let text {
                    Text(verbatim: text).type(.mono).foregroundStyle(Theme.ink)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                } else if model.isOff(machine) {
                    Text(verbatim: model.stateText(of: machine)).type(.control)
                        .foregroundStyle(Theme.secondary)
                } else if machine.isStopped {
                    ErrorLine(text: machine.trouble ?? model.stateText(of: machine))
                } else {
                    LoadingLine(text: "Asking the machine…")
                }
            }
            .padding(Space.x16)
            .measured(Size.form + 2 * Space.x16)
        }
        .page(String(localized: "Diagnostics"), detail: model.name(of: machine))
        .toolbar {
            HeaderItem(.topBarTrailing) {
                Capsules {
                    CopyIcon(text: text ?? "").frame(
                        width: Size.iconButton, height: Size.iconButton)
                }
                .opacity(text == nil ? 0 : 1)
            }
        }
        .task(id: InSight(active: model.active, state: machine.state)) {
            while model.active, !Task.isCancelled {
                let diagnosis = await machine.diagnose()
                guard !Task.isCancelled else { return }
                text = diagnosis.map { diagnosisText(diagnosis: $0, japanese: speaksJapanese) }
                guard text != nil else { return }
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }
}

/// A folder to start in: its name, where it is and when it was used.
struct FolderRow<Control: View>: View {
    let folder: KnownFolder
    let machine: HubSession
    @ViewBuilder let control: Control

    var body: some View {
        // Hubs before protocol 21 only say it of those with a session.
        let repo =
            folder.repo || machine.sessions.contains { $0.cwd == folder.path && $0.repo != nil }
        CardRow(
            symbol: repo ? .folderGit : .folder, title: FolderSearch.name(of: folder.path),
            detail: detail
        ) { control }
    }

    private var detail: String {
        let parent = FolderSearch.parent(of: folder.path).map(shortenedPath)
        let age = folder.usedAt.map {
            ageText(seconds: Date.now.timeIntervalSince1970 - Double($0))
        }
        return [parent, age].compactMap { $0 }.joined(separator: " · ")
    }
}
