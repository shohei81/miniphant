import Foundation
import MphantFFI
import Testing

@testable import Miniphant

struct StartChoiceTests {
    private let mac = UUID()
    private let studio = UUID()

    private func model(_ id: String, _ efforts: [String] = ["low", "high"]) -> AgentModel {
        AgentModel(
            id: id, title: id.capitalized, detail: nil, efforts: efforts,
            defaultEffort: efforts.first)
    }

    private func harness(
        _ name: String, installed: Bool = true, account: AgentAccount = .unknown,
        models: [AgentModel] = [], steps: [SetUpStep] = []
    ) -> Harness {
        Harness(
            name: name, title: name, installed: installed, version: nil, account: account,
            models: models, defaultModel: models.first?.id, defaultEffort: nil, detail: nil,
            steps: steps)
    }

    private func options(_ harnesses: [Harness], more: Bool = false) -> StartOptions {
        StartOptions(home: "/Users/a", harnesses: harnesses, folders: [], more: more)
    }

    private var both: StartOptions {
        options([
            harness("claude", models: [model("opus"), model("haiku", [])]),
            harness("codex", models: [model("gpt")]),
        ])
    }

    private func plan(
        _ picks: StartPicks = StartPicks(), _ options: StartOptions? = nil, in folder: String?,
        on machine: UUID? = nil, _ memory: StartMemory
    ) -> StartPlan {
        StartPlan(
            picks, options: options ?? both, folder: folder, machine: machine ?? mac, memory: memory
        )
    }

    @Test func aFolderStartsWithWhatItRanLast() {
        var memory = StartMemory()
        memory.keep(StartRun(agent: "claude", model: "opus", effort: "high"), in: "/a", on: mac)
        memory.keep(StartRun(agent: "codex", model: "gpt", effort: "low"), in: "/b", on: mac)

        let known = plan(in: "/a", memory)
        #expect(known.kept == StartRun(agent: "claude", model: "opus", effort: "high"))
        #expect(known.model?.id == "opus" && known.effort == "high")
        // Another folder, and the same one of another machine: what ran last.
        #expect(
            plan(in: "/c", memory).kept == StartRun(agent: "codex", model: "gpt", effort: "low"))
        #expect(plan(in: "/a", on: studio, memory).harness?.name == "codex")

        memory.keep(StartRun(agent: nil), in: "/a", on: mac)
        #expect(plan(in: "/a", memory).harness == nil)
        memory.forget(mac)
        #expect(memory.run(in: "/a", on: mac) == nil)
    }

    @Test func anAgentChosenHereComesWithItsOwnModel() {
        var memory = StartMemory()
        memory.keep(StartRun(agent: "claude", model: "opus", effort: "high"), in: "/a", on: mac)
        memory.keep(StartRun(agent: "codex"), in: "/b", on: mac)
        var picks = StartPicks()
        picks.take(agent: "claude")
        let chosen = plan(picks, in: "/b", memory)
        #expect(chosen.kept == StartRun(agent: "claude", model: "opus", effort: "high"))

        // Its own model again; and one without efforts takes none.
        picks.model = .some(nil)
        #expect(plan(picks, in: "/b", memory).model == nil)
        #expect(plan(picks, in: "/b", memory).effort == "high")
        picks.model = "haiku"
        #expect(plan(picks, in: "/b", memory).effort == nil)
        picks.take(agent: "codex")
        #expect(plan(picks, in: "/b", memory).kept == StartRun(agent: "codex"))
    }

    @Test func whatIsNoLongerOnOfferIsNotAskedFor() {
        var memory = StartMemory()
        memory.keep(StartRun(agent: "claude", model: "gone", effort: "high"), in: "/a", on: mac)
        #expect(plan(in: "/a", memory).kept == StartRun(agent: "claude", effort: "high"))

        // Not yet read is not gone, but it is not passed on either.
        let reading = plan(StartPicks(), options([harness("claude")], more: true), in: "/a", memory)
        #expect(reading.model == nil && reading.effort == nil)
        #expect(reading.kept == StartRun(agent: "claude", model: "gone", effort: "high"))
    }

    @Test func anAgentThatCannotBeUsedIsPassedOver() {
        var memory = StartMemory()
        memory.keep(StartRun(agent: "grok"), in: "/a", on: mac)
        let out = harness("grok", account: .signedOut, steps: [.signIn])
        let missing = harness("opencode", installed: false)
        let ready = harness("codex", account: .signedIn(with: "ChatGPT"))
        #expect(
            plan(StartPicks(), options([out, missing, ready]), in: "/a", memory).harness == ready)
        #expect(plan(StartPicks(), options([out, missing]), in: "/a", memory).harness == nil)
        #expect(out.step == .signIn && missing.step == nil && ready.step == nil)
        // The shell that is left is no choice to go by elsewhere.
        #expect(plan(StartPicks(), options([out, missing]), in: "/a", memory).kept == nil)
    }

    @Test func onlyARepositoryGivesAWorkingTree() {
        var options = both
        options.folders = [
            KnownFolder(path: "/a", usedAt: nil, repo: true), KnownFolder(path: "/b", usedAt: nil),
        ]
        var picks = StartPicks()
        #expect(plan(picks, options, in: "/a", StartMemory()).worktree == nil)
        picks.worktree = true
        picks.branch = " "
        #expect(plan(picks, options, in: "/a", StartMemory()).worktree == NewWorktree(branch: nil))
        picks.branch = " fix/it "
        // Another agent works in it just as well.
        picks.take(agent: "codex")
        let chosen = plan(picks, options, in: "/a", StartMemory())
        #expect(chosen.worktree == NewWorktree(branch: "fix/it"))
        for folder in ["/b", "/unknown", nil] {
            let plan = plan(picks, options, in: folder, StartMemory())
            #expect(!plan.inRepository && plan.worktree == nil)
        }
        // Found by browsing, it is none the machine knows; an agent chosen
        // afterwards changes nothing about that.
        picks.repository = "/found"
        picks.take(agent: "claude")
        #expect(plan(picks, options, in: "/found", StartMemory()).worktree?.branch == "fix/it")
        #expect(plan(picks, options, in: "/b", StartMemory()).worktree == nil)
        #expect(plan(picks, options, in: nil, StartMemory()).worktree == nil)
    }

    @Test func aModelIsFoundByItsProviderToo() {
        var opus = model("anthropic/opus")
        opus.detail = "Anthropic"
        let models = [opus, model("openai/gpt")]
        #expect(ModelSheet.matches("", in: models) == models)
        #expect(ModelSheet.matches("anthropic OPUS", in: models) == [opus])
        #expect(ModelSheet.matches("anthropic gpt", in: models).isEmpty)
    }

    @Test @MainActor func itIsThereAtTheNextStart() throws {
        let name = "StartChoiceTests"
        let defaults = try #require(UserDefaults(suiteName: name))
        // One that did not come to its end may have left something.
        defaults.removePersistentDomain(forName: name)
        defer { defaults.removePersistentDomain(forName: name) }
        let run = StartRun(agent: "claude", model: "opus", effort: "high")
        Preferences(defaults).started.keep(run, in: "/a", on: mac)
        let again = Preferences(defaults).started
        #expect(again.run(in: "/a", on: mac) == run && again.last == run)
    }
}
