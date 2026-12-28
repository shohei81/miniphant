import Foundation
import MphantFFI

/// What a session is started with.
struct StartRun: Codable, Hashable {
    /// What the hub calls the harness; `nil` is a shell.
    var agent: String?
    /// `nil` leaves it to the harness.
    var model: String?
    var effort: String?
}

/// What was started from this phone, to begin the next session with.
struct StartMemory: Codable, Equatable {
    private struct InFolder: Codable, Equatable {
        let machine: UUID
        let folder: String
        let run: StartRun
    }

    /// What ran last in each folder, the latest first.
    private var folders: [InFolder] = []
    /// What each agent ran with last, the latest first.
    private var agents: [StartRun] = []

    private static let mostFolders = 200

    func run(in folder: String, on machine: UUID) -> StartRun? {
        folders.first { $0.machine == machine && $0.folder == folder }?.run
    }

    func run(of agent: String?) -> StartRun? { agents.first { $0.agent == agent } }

    /// What was started last, wherever that was.
    var last: StartRun? { agents.first }

    mutating func keep(_ run: StartRun, in folder: String, on machine: UUID) {
        folders.removeAll { $0.machine == machine && $0.folder == folder }
        folders.insert(InFolder(machine: machine, folder: folder, run: run), at: 0)
        folders.removeLast(max(folders.count - Self.mostFolders, 0))
        agents.removeAll { $0.agent == run.agent }
        agents.insert(run, at: 0)
    }

    mutating func forget(_ machine: UUID) {
        folders.removeAll { $0.machine == machine }
    }
}

/// What the user chose on the page of a new session; the rest is filled in.
/// A choice holds whatever folder is chosen then.
struct StartPicks: Equatable {
    /// `.some(nil)` is a shell, and what the harness itself takes.
    private(set) var agent: String??
    var model: String??
    var effort: String??
    /// It is to have a working tree of its own.
    var worktree = false
    /// The branch of that; empty when the hub is to name one.
    var branch = ""
    /// The repository found by browsing, which may be none of the folders the
    /// machine knows.
    var repository: String?

    /// Another agent has other models.
    mutating func take(agent: String?) {
        self = StartPicks(
            agent: .some(agent), worktree: worktree, branch: branch, repository: repository)
    }
}

/// What *Start* would start now, of what the machine has on offer.
struct StartPlan {
    /// `nil` is a shell.
    let harness: Harness?
    let model: AgentModel?
    let effort: String?
    /// The folder is known to be in a repository, so that a working tree can
    /// be made of it.
    let inRepository: Bool
    let worktree: NewWorktree?
    /// What to begin with the next time. Not a shell that runs only because no
    /// agent is ready there: that says nothing about other machines.
    let kept: StartRun?

    /// What was chosen here, else what the folder ran last, else what ran
    /// last anywhere, as far as it is still there.
    init(
        _ picks: StartPicks, options: StartOptions, folder: String?, machine: UUID,
        memory: StartMemory
    ) {
        inRepository =
            folder != nil && folder == picks.repository
            || options.folders.contains { $0.path == folder && $0.repo }
        let branch = picks.branch.trimmingCharacters(in: .whitespaces)
        worktree =
            inRepository && picks.worktree
            ? NewWorktree(branch: branch.isEmpty ? nil : branch) : nil
        let inFolder = folder.flatMap { memory.run(in: $0, on: machine) }
        let wanted = [picks.agent, inFolder.map(\.agent), memory.last.map(\.agent)]
        let ready = options.harnesses.filter(\.isReady)
        var harness = ready.first
        for case .some(let name) in wanted {
            guard let name else {
                harness = nil
                break
            }
            if let known = ready.first(where: { $0.name == name }) {
                harness = known
                break
            }
        }
        let before =
            inFolder.flatMap { $0.agent == harness?.name ? $0 : nil }
            ?? memory.run(of: harness?.name)
        let modelId = picks.model ?? before?.model
        let effort = picks.effort ?? before?.effort
        self.harness = harness
        model = harness?.models.first { $0.id == modelId }
        let runs = model ?? harness?.ownModel
        self.effort = effort.flatMap { runs?.efforts.contains($0) == true ? $0 : nil }
        // While its models are still being read, none is gone.
        let unread = harness?.models.isEmpty == true
        kept =
            ready.isEmpty
            ? nil
            : StartRun(
                agent: harness?.name, model: unread ? modelId : model?.id,
                effort: unread ? effort : self.effort)
    }

    /// The model it runs, as far as that is known.
    var runs: AgentModel? { model ?? harness?.ownModel }
}

extension Harness {
    var isReady: Bool { installed && account != .signedOut }

    /// What it needs before it can be used.
    var needs: String? {
        if !installed { return String(localized: "Install") }
        return account == .signedOut ? String(localized: "Sign in") : nil
    }

    /// What the hub can do about that.
    var step: SetUpStep? {
        let step: SetUpStep = installed ? .signIn : .install
        return !isReady && steps.contains(step) ? step : nil
    }

    /// What it runs when no model is chosen, when that is one it lists.
    var ownModel: AgentModel? { models.first { $0.id == defaultModel } }

    /// The effort it runs `model` with when none is chosen.
    func ownEffort(_ model: AgentModel) -> String? {
        defaultEffort.flatMap { model.efforts.contains($0) ? $0 : nil } ?? model.defaultEffort
    }
}

extension SetUpStep {
    var title: String {
        switch self {
        case .install: String(localized: "Install")
        case .signIn: String(localized: "Sign in")
        }
    }

    func title(of agent: String) -> String {
        switch self {
        case .install: String(localized: "Install \(agent)")
        case .signIn: String(localized: "Sign in to \(agent)")
        }
    }
}
