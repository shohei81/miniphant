import Foundation
import HubSession
import MphantFFI
import Observation

/// How the list of sessions is narrowed down and where one is in it. Not in
/// its view, which is made anew when the window gets another number of columns.
@MainActor
@Observable
final class SessionList {
    var query = ""
    var filter = SessionFilter.all
    /// The one machine shown, when the user narrowed the list to it.
    var only: UUID?
    /// The waiting session whose card is open; the first until another is.
    var opened: SessionRef?
    @ObservationIgnored let place = ScrollPlace()

    /// Whether what waits stands in cards of its own.
    var showsWaiting: Bool { filter == .all || filter == .waiting }
    var isNarrowed: Bool { !query.isEmpty || filter != .all }
}

/// What the list has, from above.
extension AppModel {
    var listedMachines: [HubSession] {
        shown.filter { list.only == nil || $0.id == list.only }
    }

    /// Those that wait, which stand above all others.
    var listedWaiting: [SessionRef] {
        guard list.showsWaiting else { return [] }
        return waiting.filter { ref in
            (list.only == nil || ref.machine == list.only)
                && session(ref)?.matches(list.query) == true
        }
    }

    /// The pinned ones come first. Those that wait stand above already, unless
    /// the machine is gone.
    func listed(on machine: HubSession) -> [Session] {
        let shown = machine.sessions.filter {
            list.filter.admits($0.status) && $0.matches(list.query)
                && ($0.status != .blocked || machine.state != .connected || !list.showsWaiting)
        }
        return shown.filter(\.pinned) + shown.filter { !$0.pinned }
    }

    var listed: [SessionRef] {
        listedWaiting
            + listedMachines.flatMap { machine in
                listed(on: machine).map { SessionRef(machine: machine.id, session: $0.id) }
            }
    }
}
