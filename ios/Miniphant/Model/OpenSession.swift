import HubSession
import MphantFFI
import Observation

/// A session that is open in this app: its live terminal and what its
/// screens share, kept while any of them is on the way from the list.
@MainActor
@Observable
final class OpenSession {
    let ref: SessionRef
    @ObservationIgnored let machine: HubSession
    let live = LiveTerminal()
    let search = ConversationSearch()
    let subagents = Subagents()
    /// What was last heard of it, for when it has ended.
    @ObservationIgnored var last: Session?
    /// The agent's field has been gone for longer than a change of screens.
    var lost = false
    /// The user put the agent's dialog away, or asked for it although the
    /// card asks the same.
    var hidesDialog = false
    var wantsDialog = false

    init(_ ref: SessionRef, on machine: HubSession) {
        self.ref = ref
        self.machine = machine
        last = machine.session(id: ref.session)
    }

    func close() {
        live.close()
        machine.leave(session: ref.session)
    }
}
