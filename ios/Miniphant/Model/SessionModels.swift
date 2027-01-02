import Foundation
import MphantFFI

extension Session: @retroactive Identifiable {}

extension Session {
    /// Where it works: the repository and branch, else the folder with the
    /// home directory shortened as a shell would.
    var place: String? {
        if let repo {
            guard let branch else { return repo }
            return String(localized: "\(repo) on \(branch)")
        }
        return cwd.flatMap { $0.isEmpty ? nil : shortenedPath($0) }
    }

    /// What runs in it, as people call it.
    var runs: String { agent.map(agentTitle) ?? String(localized: "Shell") }

    /// What is under its name in a list: what it is about, while there is
    /// something, else what runs there and where; `briefly` only where, as its
    /// mark says what runs.
    func about(briefly: Bool = false) -> String {
        if status == .blocked { return String(localized: "Waits for you") }
        if let title, !title.isEmpty, title != name {
            return title.map(asLetter).joined()
        }
        if status == .working { return String(localized: "Working") }
        if briefly, let place { return place }
        return [runs, place].compactMap { $0 }.joined(separator: " · ")
    }

    /// What is under its name at the top of its own screens.
    var headerDetail: String {
        [runs, cwd.map(FolderSearch.name(of:))].compactMap { $0 }.joined(separator: " · ")
    }
}

/// What people call the agent the hub calls `name`.
func agentTitle(_ name: String) -> String {
    switch name {
    case "claude": "Claude Code"
    case "codex": "Codex"
    case "grok": "Grok Build"
    case "agy": "Antigravity"
    case "gemini": "Gemini CLI"
    case "copilot": "GitHub Copilot"
    case "cursor": "Cursor"
    case "amp": "Amp"
    default: name
    }
}

/// The agents a hub can start, as Settings offers them before any machine
/// was asked.
let knownAgents = [
    "claude", "codex", "omp", "pi", "opencode", "grok", "agy", "gemini", "copilot", "cursor", "amp",
]

/// `path` with the home directory of whoever it belongs to as `~`.
func shortenedPath(_ path: String) -> String {
    path.replacing(/^\/(Users|home)\/[^\/]+/, with: "~")
}

/// A session on one of the paired machines.
struct SessionRef: Hashable, Codable {
    let machine: UUID
    let session: String
}

/// A screen pushed over the list of sessions or of machines.
enum Screen: Hashable {
    /// Its conversation, or the terminal of one that has none.
    case session(SessionRef)
    case terminal(SessionRef)
    case execution(SessionRef)
    case subagents(SessionRef)
    /// The conversation of one of them.
    case subagent(SessionRef, id: String)
    case files(SessionRef)
    case changes(SessionRef)
    /// What `OpenPage` has of the session.
    case page(SessionRef)
    /// On `machine` and in `folder` where they are given.
    case newSession(machine: UUID?, folder: String?)
    /// Those that agents kept; `query` is looked for first.
    case earlier(query: String)
    case machine(UUID)
    /// How to reach the machine away from home.
    case anywhere(UUID)
    case check(UUID)
    case diagnostics(UUID)
    /// A new one, or connecting this one again.
    case addMachine(UUID?)
    /// The same by signing in to it.
    case connectOverSsh(UUID?)
    /// Just added.
    case connected(UUID, notReplacing: UUID?)
    /// A shell over SSH, without a hub.
    case sshTerminal(SshShell)
    case settings(SettingsPage)

    var isAddMachine: Bool {
        switch self {
        case .addMachine, .connectOverSsh: true
        default: false
        }
    }

    var isSession: Bool {
        if case .session = self { true } else { false }
    }

    var startsSession: Bool {
        if case .newSession = self { true } else { false }
    }

    /// The session it shows something of.
    var session: SessionRef? {
        switch self {
        case .session(let ref), .terminal(let ref), .execution(let ref), .files(let ref),
            .changes(let ref), .page(let ref), .subagents(let ref), .subagent(let ref, _):
            ref
        default: nil
        }
    }

    var machine: UUID? {
        switch self {
        case .newSession(let machine, _): machine
        case .machine(let machine), .anywhere(let machine), .check(let machine),
            .diagnostics(let machine):
            machine
        case .addMachine(let machine), .connectOverSsh(let machine): machine
        case .connected(let machine, _): machine
        default: session?.machine
        }
    }
}

/// The pages of Settings; `root` lists the others.
enum SettingsPage: Hashable {
    case root
    case appearance, colours, agents, conversation, terminal, notifications, devices, security,
        about
    /// One of the user's other devices, by its id.
    case device(String)
    case quickPrompts, keys, sshKeys
    case sshKey(UUID)
    case licences, log
}

/// The two lists the app begins with.
enum HomePage: CaseIterable {
    case sessions, machines
}

/// Which sessions Home lists.
enum SessionFilter: CaseIterable {
    case all, waiting, working, finished

    var title: LocalizedStringResource {
        switch self {
        case .all: "All"
        case .waiting: "Waiting"
        case .working: "Working"
        case .finished: "Finished"
        }
    }

    func admits(_ status: SessionStatus) -> Bool {
        switch self {
        case .all: true
        case .waiting: status == .blocked
        case .working: status == .working
        case .finished: status == .done
        }
    }
}

extension Session {
    /// Whether every word of `query` is somewhere in what is known of the
    /// session, in any case.
    func matches(_ query: String) -> Bool {
        hasWords(query, in: [name, agent, title, repo, branch, cwd])
    }
}

/// Whether every word of `query` is somewhere in what is known, in any case.
func hasWords(_ query: String, in known: [String?]) -> Bool {
    let known = known.compactMap { $0 }.joined(separator: "\n")
    return query.split(whereSeparator: \.isWhitespace).allSatisfy {
        known.localizedStandardContains($0)
    }
}
