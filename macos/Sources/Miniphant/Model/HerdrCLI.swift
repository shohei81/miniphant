import Foundation

/// The herdr command line on this Mac, used to attach to local sessions.
enum HerdrCLI {
    /// Located once: `PATH` first, then the usual install locations, since an
    /// app launched from Finder does not inherit the shell's `PATH`.
    static let executable: String? = {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let path = ProcessInfo.processInfo.environment["PATH"] ?? ""
        let directories =
            path.split(separator: ":").map(String.init) + [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "\(home)/.local/bin",
                "\(home)/.cargo/bin",
            ]
        return directories.lazy
            .map { "\($0)/herdr" }
            .first(where: FileManager.default.isExecutableFile(atPath:))
    }()

    /// The agent kinds `herdr agent start` accepts, as of herdr 0.9.5. Hubs
    /// do not report which ones their herdr can start.
    static let agentKinds = [
        "claude", "codex", "opencode", "gemini", "pi", "cursor", "devin", "agy", "cline", "omp",
        "mastracode", "copilot", "kimi", "kiro", "droid", "amp", "grok", "hermes", "kilo",
        "qodercli", "qwen", "letta", "maki", "muse",
    ]

    /// A shell command line that attaches to one agent terminal, or `nil` if
    /// herdr is not installed here.
    static func attachCommand(paneID: String) -> String? {
        executable.map { "\(shellQuoted($0)) agent attach \(shellQuoted(paneID))" }
    }

    /// The environment that points herdr at the server a hub follows.
    static func environment(socket: String) -> [String: String] {
        ["HERDR_SOCKET_PATH": socket]
    }

    /// The pane id comes from the hub; quoting keeps it one argument whatever
    /// it contains.
    private static func shellQuoted(_ argument: String) -> String {
        "'" + argument.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
}
