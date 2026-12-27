import Foundation
import HubSession
import MphantFFI
import Observation

/// What each machine can start sessions with, and the vendor's own command that
/// installs an agent or signs the user in to it, in a terminal over whatever
/// asked for that.
@MainActor
@Observable
final class Agents {
    /// As each machine said last.
    private(set) var options: [UUID: StartOptions] = [:]
    /// The one that is being set up over the settings or the first start.
    private(set) var setUp: SetUp?

    struct SetUp {
        let id = UUID()
        let machine: UUID
        /// The mark and the name of the agent.
        let harness: String
        let title: String
        let step: SetUpStep
        fileprivate(set) var session: SessionRef?
        fileprivate(set) var terminal: SessionTerminal?
        fileprivate(set) var problem: String?
    }

    /// Runs with what a machine said.
    @ObservationIgnored var onOptions: ((UUID, StartOptions) -> Void)?
    /// How large a character of the terminals is, when that is known.
    @ObservationIgnored var cell: () -> CGSize? = { nil }

    /// Sessions that set an agent up, and whether their machine listed them yet.
    @ObservationIgnored private var watched: [SessionRef: Bool] = [:]
    @ObservationIgnored private var loading: [UUID: Task<Void, Never>] = [:]

    /// Asks the machine, again while it says that there is more to come.
    func load(of machine: HubSession) {
        let id = machine.id
        guard machine.state == .connected, loading[id] == nil else { return }
        loading[id] = Task { [weak self, weak machine] in
            defer { self?.loading[id] = nil }
            // Some of the vendors' programs take their time.
            for _ in 0..<30 {
                guard let options = try? await machine?.startOptions(), !Task.isCancelled else {
                    return
                }
                self?.heard(options, of: id)
                guard options.more else { return }
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    private func heard(_ options: StartOptions, of machine: UUID) {
        if self.options[machine] != options { self.options[machine] = options }
        onOptions?(machine, options)
    }

    func forget(_ machine: UUID) {
        loading.removeValue(forKey: machine)?.cancel()
        options[machine] = nil
        watched = watched.filter { $0.key.machine != machine }
        if setUp?.machine == machine { dropSetUp() }
    }

    /// The size of the terminal that sets an agent up.
    static let room = CGSize(width: 616, height: 340)

    func setUp(_ harness: String, title: String, _ step: SetUpStep, on machine: HubSession) {
        guard setUp == nil || setUp?.problem != nil else { return }
        let begun = SetUp(machine: machine.id, harness: harness, title: title, step: step)
        setUp = begun
        let cell = cell() ?? CGSize(width: 8, height: 17)
        let viewport = Viewport(
            cols: UInt16(Self.room.width / cell.width), rows: UInt16(Self.room.height / cell.height),
            dark: DeskModel.dark)
        Task {
            do {
                let opened = try await machine.setUpAgent(harness, step: step, viewport: viewport)
                let session = SessionRef(machine: machine.id, session: opened.session)
                // Put away before it was there; another may stand in its place.
                guard setUp?.id == begun.id else {
                    try await machine.close(session: session.session)
                    return
                }
                watch(session)
                let terminal = SessionTerminal(
                    control: machine.control, cell: self.cell(), follows: true
                ) {
                    try machine.terminalPipe(
                        session: session.session, dark: DeskModel.dark, follows: true, listener: $0)
                }
                terminal.stage.onWindow = { [weak terminal] in terminal?.focus() }
                setUp?.session = session
                setUp?.terminal = terminal
            } catch {
                if setUp?.id == begun.id { setUp?.problem = error.userMessage }
            }
        }
    }

    /// Puts the terminal away, and ends what runs in it: nobody would see it
    /// wait.
    func closeSetUp(on machine: HubSession?) {
        guard let session = setUp?.session else { return dropSetUp() }
        dropSetUp()
        Task { try? await machine?.close(session: session.session) }
    }

    private func dropSetUp() {
        setUp?.terminal?.close()
        setUp = nil
    }

    /// Asks for what there is to start with once this session has ended.
    func watch(_ session: SessionRef) { watched[session] = false }

    func sessionsChanged(on machine: HubSession) {
        for (session, seen) in watched where session.machine == machine.id {
            if machine.session(id: session.session) != nil {
                watched[session] = true
            } else if seen, machine.knowsSessions, machine.state == .connected {
                watched[session] = nil
                if setUp?.session == session { dropSetUp() }
                load(of: machine)
            }
        }
    }
}
