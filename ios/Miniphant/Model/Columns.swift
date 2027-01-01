import CoreGraphics

/// What stands side by side in the app's window, made out from what was opened
/// and how large that window is, whatever it is a window of.
struct Columns: Equatable {
    /// Where a page stands.
    enum Place: Equatable {
        /// Over the list, in the only column.
        case only
        case main(isFirst: Bool)
        case beside(isFirst: Bool)
    }

    /// One column, with everything over the list.
    let isOne: Bool
    /// Whether there is room for the list beside what is open.
    let fitsList: Bool
    /// Whether it stands there.
    let showsList: Bool
    /// A session with what leads to it, or all there is without one.
    let main: [Screen]
    /// What belongs to that session, where it has a column of its own.
    let beside: [Screen]

    static let listWidth: CGFloat = 320

    /// Whether the window is large enough for more than one.
    static func hasRoom(_ window: CGSize) -> Bool { window.width >= 700 && window.height >= 500 }

    /// `hasMachines`: without any there is no list to stand anywhere.
    init(
        path: [Screen], window: CGSize, listIsAway: Bool = false, hasMachines: Bool = true
    ) {
        isOne = !Self.hasRoom(window) || !hasMachines
        let end = path.firstIndex(where: \.isSession).map { $0 + 1 } ?? path.count
        let standsBeside = !isOne && window.width >= 900 && end < path.count
        main = standsBeside ? Array(path[..<end]) : path
        beside = standsBeside ? Array(path[end...]) : []
        fitsList = !isOne && (!standsBeside || window.width >= 1280)
        showsList = fitsList && !listIsAway
    }

    /// What nothing else covers, from the left.
    var inSight: [Screen] { [main.last, beside.last].compactMap { $0 } }

    func place(of screen: Screen) -> Place {
        if isOne { return .only }
        return beside.contains(screen)
            ? .beside(isFirst: screen == beside.first) : .main(isFirst: screen == main.first)
    }

    /// What is open once the first column has `main`: what stood beside a
    /// session goes with it.
    func path(main: [Screen]) -> [Screen] { main.last == self.main.last ? main + beside : main }

    /// What is open once the second column has `beside`.
    func path(beside: [Screen]) -> [Screen] { main + beside }
}

extension [Screen] {
    /// What is open once `screens` were opened from `screen`, in place of what
    /// was opened from there before; from the list, in place of everything.
    func opening(_ screens: [Screen], from screen: Screen?) -> [Screen] {
        guard let screen else { return screens }
        return (lastIndex(of: screen).map { self[...$0] } ?? self[...]) + screens
    }
}
