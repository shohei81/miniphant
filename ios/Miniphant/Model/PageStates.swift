import CoreGraphics
import Observation

// What the user did on the pages that stand beside a session. Not in their
// views: such a page is made anew when it moves from one column to another.

/// How far down a scroll view is.
@MainActor
final class ScrollPlace {
    /// The part of its content that is above.
    var above: CGFloat = 0
    var left: CGFloat = 0
}

/// Which row of a `RowList` is the first in sight.
@MainActor
final class RowPlace {
    /// `nil` at the end of a list that keeps it in sight, and before it was seen.
    var row: AnyHashable?
    /// How much of the row is above.
    var read: CGFloat = 0
}

@MainActor
@Observable
final class FilesState {
    struct Opened: Equatable {
        let path: String
        var line: UInt32?
    }

    /// Each search begins anew.
    var searches = false {
        didSet { if !searches { (query, searchesText) = ("", false) } }
    }
    var query = ""
    var searchesText = false
    /// The folder.
    var path = ""
    var opened: Opened? {
        didSet { if opened != oldValue { reading = FileReading() } }
    }
    @ObservationIgnored private(set) var reading = FileReading()
    @ObservationIgnored private var places: [String: RowPlace] = [:]

    /// Where one is in the folder that is shown.
    var place: RowPlace {
        if let place = places[path] { return place }
        let place = RowPlace()
        places[path] = place
        return place
    }
}

/// How a file is read.
@MainActor
@Observable
final class FileReading {
    /// What a drawn one is written as.
    var showsSource = false
    @ObservationIgnored let drawn = ScrollPlace()
    @ObservationIgnored let source = ScrollPlace()
}

@MainActor
@Observable
final class ChangesState {
    var turn: UInt32?
    var folded: Set<String> = []
    /// The file that is read whole.
    var opened: String?
    @ObservationIgnored let place = RowPlace()
}

@MainActor
@Observable
final class ExecutionState {
    var filter = StepFilter.all
    var opened: OpenedStep?
    @ObservationIgnored let place = RowPlace()
}

/// How a conversation is read.
@MainActor
@Observable
final class ConversationReading {
    /// The folded steps that are not as the settings have them.
    var turned: Set<ChatEntry.ID> = []
    @ObservationIgnored let place = RowPlace()
}

@MainActor
@Observable
final class SubagentState {
    let search = ConversationSearch()
    var step: OpenedStep?
    @ObservationIgnored let reading = ConversationReading()
}
