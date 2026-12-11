/// What a session shows: its conversation, or its terminal.
public enum SessionView: String, CaseIterable, Codable, Sendable {
    case chat, terminal

    public var label: String {
        switch self {
        case .chat: "Chat"
        case .terminal: "Terminal"
        }
    }

    /// What a pane shows of a session: what was chosen in that pane, else
    /// what sessions open in. Only the terminal when the hub cannot read
    /// the session's conversation.
    public static func shown(chosen: SessionView?, opening: SessionView, chat: Bool) -> SessionView
    {
        chat ? chosen ?? opening : .terminal
    }
}
