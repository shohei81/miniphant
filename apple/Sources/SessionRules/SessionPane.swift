/// What a session's right pane shows.
public enum PaneTab: String, CaseIterable, Codable, Sendable {
    case terminal, files, diff

    public var label: String {
        switch self {
        case .terminal: "Terminal"
        case .files: "Files"
        case .diff: "Diff"
        }
    }

    /// The tabs a session's pane offers. The terminal is an independent
    /// user shell, so it is offered beside a conversation and without one.
    public static func offered(chat: Bool) -> [PaneTab] {
        allCases
    }
}

/// A session's right pane as the user left it: open or closed, on which
/// tab, and how much of the window it takes.
public struct SessionPaneState: Codable, Equatable, Sendable {
    public var open = false
    public var tab = PaneTab.terminal
    /// The share of the session's width, as `Layout.pane` reads it.
    public var share = 0.45

    public init() {}

    /// The tab shown: the chosen one.
    public func shown(chat: Bool) -> PaneTab {
        tab
    }
}
