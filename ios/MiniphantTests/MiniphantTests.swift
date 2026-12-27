import Foundation
import MphantFFI
import NotificationRules
import Testing
import UIKit

@testable import Miniphant

@Suite(.serialized)
struct SecretStoreTests {
    @Test func aSecretIsKeptReplacedAndForgotten() throws {
        let machine = UUID()
        defer { SecretStore.logins.remove(machine) }
        #expect(SecretStore.logins.text(machine) == nil)
        try SecretStore.logins.save("login a", for: machine)
        #expect(SecretStore.logins.text(machine) == "login a")
        try SecretStore.logins.save("login b", for: machine)
        #expect(SecretStore.logins.text(machine) == "login b")
        #expect(SecretStore.logins.ids().contains(machine))
        // A machine's password is no login.
        #expect(SecretStore.passwords.text(machine) == nil)
        SecretStore.logins.remove(machine)
        #expect(SecretStore.logins.text(machine) == nil)
    }
}

@MainActor
struct NotificationTargetTests {
    @Test func aTappedNotificationOpensItsSession() {
        let target = NotificationTarget.session(machine: UUID(), session: "12")
        let info: [AnyHashable: Any] = Notifier.userInfo(for: target)
        #expect(Notifier.target(of: info) == target)
    }

    @Test func aNotificationAboutNothingOpensNothing() {
        #expect(Notifier.target(of: Notifier.userInfo(for: nil)) == nil)
    }
}

struct SessionListTests {
    private func session(_ status: SessionStatus = .idle, agent: String? = "claude") -> Session {
        Session(
            id: "3", agent: agent, name: "web", status: status, title: "Fixing the login",
            cwd: "/Users/a/src/web", chat: true, repo: "web", branch: "login", activeAt: nil,
            changes: nil)
    }

    @Test func everyWordHasToBeSomewhere() {
        #expect(session().matches(""))
        #expect(session().matches("CLAUDE login"))
        #expect(!session().matches("claude logout"))
    }

    @Test func eachFilterShowsItsOwn() {
        #expect(SessionFilter.waiting.admits(.blocked) && !SessionFilter.waiting.admits(.working))
        #expect(SessionFilter.finished.admits(.done) && !SessionFilter.finished.admits(.idle))
        #expect(SessionFilter.all.admits(.unknown))
    }

    @Test func aHomeFolderIsShort() {
        #expect(shortenedPath("/Users/a/src") == "~/src")
        #expect(shortenedPath("/home/a") == "~")
        #expect(shortenedPath("/srv/www") == "/srv/www")
    }
}

@MainActor
struct DraftTests {
    @Test func filesGoInFrontOfTheTextOneALine() {
        #expect(
            Draft.message(" look \n", paths: ["/t/a.jpg", "/t/b.txt"]) == "/t/a.jpg\n/t/b.txt\nlook"
        )
        #expect(Draft.message("", paths: ["/t/a.jpg"]) == "/t/a.jpg")
    }

    @Test func nothingIsNotReadyToSend() {
        let draft = Draft()
        draft.text = " \n"
        #expect(!draft.isReady)
        draft.text = "go"
        #expect(draft.isReady)
    }

    @Test(.timeLimit(.minutes(1)))
    func aFileTakenOutWhileItIsSentIsNotKept() async throws {
        let draft = Draft()
        let machine = UUID()
        let picture = UIGraphicsImageRenderer(size: CGSize(width: 9, height: 9)).image { _ in }
        let data = try #require(picture.pngData())
        func attach(_ name: String, meanwhile: @escaping @MainActor () -> Void) {
            let file = PickedFile(name: name, data: data, picture: picture)
            draft.attach(file, to: machine) { name, _ in
                meanwhile()
                return "/u/\(name)"
            }
        }
        struct Gone: Error {}
        // Without its machine: the tile, or one made of the file once that is
        // written.
        func kept(_ path: String) async -> UIImage? {
            let key = SentFiles.Key(machine: machine, path: path, size: UInt64(data.count))
            return try? await SentFiles.shared.makePicture(key) { throw Gone() }
        }
        attach("out.png") { draft.remove(draft.attachments[0]) }
        attach("stays.png") {}
        while !draft.isReady { await Task.yield() }
        #expect(draft.paths == ["/u/stays.png"])
        while await kept("/u/stays.png") == nil { try await Task.sleep(for: .milliseconds(5)) }
        #expect(await kept("/u/out.png") == nil)
    }

    @Test func aFileTakenOutIsNotSentToItsEnd() async {
        let draft = Draft()
        var isSent = false
        var ended: (any Error)?
        let film = PickedFile(name: "film.mov", data: Data("film".utf8), picture: nil)
        draft.attach(film, to: UUID()) { _, _ in
            isSent = true
            do { try await Task.sleep(for: .seconds(60)) } catch {
                ended = error
                throw error
            }
            return "/u/film.mov"
        }
        while !isSent { await Task.yield() }
        draft.remove(draft.attachments[0])
        for _ in 0..<1000 where ended == nil { await Task.yield() }
        #expect(ended is CancellationError)
    }

    @Test func aPhotoIsMadeSmallEnoughForAgents() throws {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let large = UIGraphicsImageRenderer(
            size: CGSize(width: 3000, height: 1500), format: format
        ).jpegData(withCompressionQuality: 0.5) { $0.fill(CGRect(x: 0, y: 0, width: 9, height: 9)) }
        let photo = try PickedFile.photo(large, name: "Photo 1")
        #expect(photo.name == "Photo 1.jpg")
        #expect(UIImage(data: photo.data)?.size == CGSize(width: 2048, height: 1024))
        #expect(throws: PickedFile.Failure.unreadable) {
            try PickedFile.photo(Data("no picture".utf8), name: "x")
        }
    }
}

@MainActor
struct ConversationSearchTests {
    private let messages = ["build it", "Built", "no", "rebuild"].enumerated().map { index, text in
        ChatMessage(
            seq: UInt64(index), at: 0, role: .agent, text: text, done: true, failed: false,
            step: nil)
    }

    @Test func matchesAreGoneThroughFromTheNewest() {
        let search = ConversationSearch()
        search.isOpen = true
        search.query = "BUIL"
        let matches = search.matches(in: messages)
        #expect(matches == [0, 1, 3])
        #expect(search.current(among: matches) == 3)
        search.step(-1, among: matches)
        #expect(search.current(among: matches) == 1)
        search.step(1, among: matches)
        search.step(1, among: matches)
        #expect(search.current(among: matches) == 0)
    }

    @Test func closedItFindsNothing() {
        let search = ConversationSearch()
        search.isOpen = true
        search.query = "build"
        search.isOpen = false
        #expect(search.matches(in: messages).isEmpty)
    }
}

struct QuickPromptTests {
    @Test func theUsersPromptsAreKept() throws {
        let name = "QuickPromptTests"
        let defaults = try #require(UserDefaults(suiteName: name))
        // One that did not come to its end may have left something.
        defaults.removePersistentDomain(forName: name)
        defer { defaults.removePersistentDomain(forName: name) }
        #expect(!QuickPrompts.load(from: defaults).isEmpty)
        QuickPrompts.save([QuickPrompt(name: "Ship", text: "ship it")], to: defaults)
        #expect(QuickPrompts.load(from: defaults).map(\.name) == ["Ship"])
        // Taking the last one away does not bring the first ones back.
        QuickPrompts.save([], to: defaults)
        #expect(QuickPrompts.load(from: defaults).isEmpty)
    }

    @Test func onesKeptBeforeTheyHadNamesAreCalledByTheirFirstLine() throws {
        let kept =
            #"[{"id":"6F9619FF-8B86-D011-B42D-00CF4FC964FF","text":"Look again\nand again"}]"#
        let prompts = try JSONDecoder().decode([QuickPrompt].self, from: Data(kept.utf8))
        #expect(prompts.map(\.name) == ["Look again"])
        #expect(prompts.map(\.text) == ["Look again\nand again"])
    }
}

struct SshKeyTests {
    /// `ssh-keygen -lf` says the same of it.
    @Test func aFingerprintIsTheOneSshShows() {
        let line =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl github"
        #expect(
            SshKey.fingerprint(of: line) == "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU")
        #expect(SshKey.fingerprint(of: "no key") == nil)
    }
}

struct RowKeyTests {
    @Test func aKeptRowKeepsItsOrderAndDropsWhatIsGone() {
        #expect(RowKey.named(["paste", "gone", "esc"]).map(\.id) == ["paste", "esc"])
        #expect(Set(RowKey.all.map(\.id)).count == RowKey.all.count)
    }
}

struct ProblemTests {
    /// What was scanned or pasted is told apart before anything is tried.
    @Test func aTextThatIsNoInvitationIsNamed() {
        #expect(Problem(reading: "https://example.com") == .foreign)
        #expect(Problem(reading: "") == .foreign)
        // A login is no invitation: it could stand for this very phone.
        let code = String(repeating: "0a", count: 32)
        #expect(Problem(reading: "mphant://127.0.0.1:4747/mph1.\(code).\(code)") != nil)
        // From before machines found each other by themselves.
        #expect(Problem(reading: "mphant://192.168.1.20:4747/mph1.a.b") != nil)
    }

    @Test func whatHelpsFollowsFromWhatWentWrong() {
        #expect(Problem(EnrollError.Used) == .used)
        #expect(Problem(EnrollError.Unreachable(reason: "timed out")) == .unreachable)
        #expect(Problem(EnrollError.Link(link: .Old)) == .tooOld)
        #expect(Problem(EnrollError.Link(link: .Newer)) == .newer)
        #expect(Problem(EnrollError.Link(link: .Login)) == .foreign)
        #expect(
            Problem(EnrollError.Failed(reason: "The disk is full")) == .other("The disk is full"))
    }
}
