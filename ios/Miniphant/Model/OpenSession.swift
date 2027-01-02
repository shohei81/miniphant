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
    /// What programs of the session served when that was asked for last.
    var served: [Page] = []
    /// What was last heard of it, for when it has ended.
    @ObservationIgnored var last: Session?
    /// The agent's field has been gone for longer than a change of screens.
    var lost = false
    /// The user put the agent's dialog away, or asked for it although the
    /// card asks the same.
    var hidesDialog = false
    var wantsDialog = false
    /// What was written when the user closed the commands offered for it.
    var declined: String?
    /// What the user did on each of its pages.
    @ObservationIgnored private var pages: [Screen: AnyObject] = [:]

    init(_ ref: SessionRef, on machine: HubSession) {
        self.ref = ref
        self.machine = machine
        last = machine.session(id: ref.session)
    }

    func state<State: AnyObject>(of screen: Screen, _ make: () -> State) -> State {
        if let state = pages[screen] as? State { return state }
        let state = make()
        pages[screen] = state
        return state
    }

    /// A page that was left begins anew the next time.
    func forget(but path: [Screen]) {
        pages = pages.filter { path.contains($0.key) }
    }

    func close() {
        live.close()
        machine.leave(session: ref.session)
    }
}
