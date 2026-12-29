import Foundation
import Testing

@testable import Miniphant

private let new = "dev.miniphant.Miniphant"
private let old = MovingIn.earlier

/// A Mac of its own, where the app was used under its earlier name.
private final class Mac {
    let home = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    /// What launchd has, by its label, and the program it runs.
    var loaded: [String: String] = [:]
    var loads: [String] = []
    var isOpen = false
    var quits = true
    var sessions = false
    private let files = FileManager.default

    init(hub: Bool = true, atLogin: Bool = true) throws {
        try write("key", "Library/Application Support/\(old)/access/device-key")
        try write("login", "Library/Application Support/\(old)/access/1.json")
        try write("hub", "Library/Application Support/\(old)/bin/mphd")
        try write("cli", "Library/Application Support/\(old)/bin/mph")
        try write("said", "Library/Logs/\(old)/hub.log")
        try write("x", "Library/HTTPStorages/\(old)/httpstorages.sqlite")
        try write("x", "Library/Caches/\(old)/Cache.db")
        try save(["appLanguage": "ja", "hubListen": "127.0.0.1:4800", "size": [1.5, 2]], old)
        let agent: NSDictionary = [
            "Label": "\(old).hub", "ProgramArguments": [path("bin/mphd", of: old)],
            "EnvironmentVariables": ["PATH": "/a:/usr/bin", "MPHANT_HOME": "/dev.miniphant.apps"],
            "StandardOutPath": home.path + "/Library/Logs/\(old)/hub.log",
            "AssociatedBundleIdentifiers": [old], "RunAtLoad": true,
        ]
        let place =
            atLogin
            ? "Library/LaunchAgents/\(old).hub.plist"
            : "Library/Application Support/\(old)/\(old).hub.plist"
        try write("", place)
        #expect(agent.write(to: url(place), atomically: true))
        if hub { loaded["\(old).hub"] = path("bin/mphd", of: old) }
        for name in ["mph", "mphd"] {
            try files.createDirectory(at: url(".local/bin"), withIntermediateDirectories: true)
            try files.createSymbolicLink(
                atPath: url(".local/bin/\(name)").path,
                withDestinationPath: path("bin/\(name)", of: old))
        }
    }

    /// One on which the app never was.
    init(empty: Void) throws {
        try files.createDirectory(at: home, withIntermediateDirectories: true)
    }

    deinit { try? files.removeItem(at: home) }

    func url(_ path: String) -> URL { home.appending(path: path) }
    func path(_ file: String, of app: String) -> String {
        home.path + "/Library/Application Support/\(app)/\(file)"
    }
    func read(_ path: String) -> String? { try? String(contentsOf: url(path), encoding: .utf8) }
    func link(_ path: String) -> String? {
        try? files.destinationOfSymbolicLink(atPath: url(path).path)
    }
    func write(_ text: String, _ path: String) throws {
        let file = url(path)
        try files.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(text.utf8).write(to: file)
    }
    func settings(_ app: String) -> NSDictionary? {
        NSDictionary(contentsOf: url("Library/Preferences/\(app).plist"))
    }
    func save(_ settings: [String: Any], _ app: String) throws {
        try write("", "Library/Preferences/\(app).plist")
        #expect(
            (settings as NSDictionary).write(
                to: url("Library/Preferences/\(app).plist"), atomically: true))
    }

    /// Everything here that has the earlier name.
    var leftovers: [String] {
        let all = files.enumerator(atPath: home.path)?.allObjects as? [String] ?? []
        return all.filter { ($0 as NSString).lastPathComponent.contains(old) }
    }

    func moving(_ did: @escaping (MovingIn.Step) throws -> Void = { _ in }) -> MovingIn {
        MovingIn(
            app: new, home: home,
            system: .init(
                quit: { [self] in
                    if quits { isOpen = false }
                    return !isOpen
                },
                settings: { [self] in settings($0) as? [String: Any] },
                settle: { [self] in
                    try save((settings($1) as? [String: Any] ?? [:]).merging($0) { $1 }, $1)
                },
                isLoaded: { [self] in loaded[$0] != nil },
                unload: { [self] in loaded[$0] = nil },
                load: { [self] in
                    guard let agent = NSDictionary(contentsOf: $0),
                        let label = agent["Label"] as? String,
                        let program = (agent["ProgramArguments"] as? [String])?.first,
                        files.fileExists(atPath: program)
                    else { return }
                    loaded[label] = program
                    loads.append(label)
                },
                isInUse: { [self] _ in sessions }),
            programs: [url(".local/bin")], did: did)
    }

    func expectMoved(hub: Bool = true, atLogin: Bool = true) {
        #expect(read("Library/Application Support/\(new)/access/device-key") == "key")
        #expect(read("Library/Application Support/\(new)/access/1.json") == "login")
        #expect(read("Library/Logs/\(new)/hub.log") == "said")
        #expect(settings(new)?["hubListen"] as? String == "127.0.0.1:4800")
        #expect(settings(new)?["size"] as? [Double] == [1.5, 2])
        #expect(loaded == (hub ? ["\(new).hub": path("bin/mphd", of: new)] : [:]))
        let place = atLogin ? "LaunchAgents" : "Application Support/\(new)"
        let agent = NSDictionary(contentsOf: url("Library/\(place)/\(new).hub.plist"))
        #expect(agent?["Label"] as? String == "\(new).hub")
        #expect(agent?["AssociatedBundleIdentifiers"] as? [String] == [new])
        #expect(
            agent?["StandardOutPath"] as? String == home.path + "/Library/Logs/\(new)/hub.log")
        #expect(
            agent?["EnvironmentVariables"] as? [String: String]
                == ["PATH": "/a:/usr/bin", "MPHANT_HOME": "/dev.miniphant.apps"])
        #expect(link(".local/bin/mph") == path("bin/mph", of: new))
        #expect(link(".local/bin/mphd") == path("bin/mphd", of: new))
        #expect(read("Library/Application Support/\(new)/.moving") == nil)
    }
}

@Test(arguments: [(true, true), (true, false), (false, true), (false, false)])
func theAppBringsEverythingToItsNewName(hub: Bool, atLogin: Bool) throws {
    let mac = try Mac(hub: hub, atLogin: atLogin)
    mac.isOpen = true
    try mac.moving().move()
    mac.expectMoved(hub: hub, atLogin: atLogin)
    #expect(!mac.isOpen && mac.leftovers.isEmpty)
    #expect(mac.loads == (hub ? ["\(new).hub"] : []), "one hub, started once")
}

private struct Cut: Error {}

@Test(arguments: MovingIn.Step.allCases, [true, false])
func aMoveThatWasCutShortIsFinishedByTheNextStart(after step: MovingIn.Step, atLogin: Bool) throws {
    let mac = try Mac(atLogin: atLogin)
    #expect(throws: Cut.self) {
        try mac.moving { if $0 == step { throw Cut() } }.move()
    }
    // Never two of them, whenever launchd looks.
    let agents =
        (try? FileManager.default.contentsOfDirectory(
            atPath: mac.url("Library/LaunchAgents").path)) ?? []
    #expect(agents.count == (atLogin ? 1 : 0) && mac.loaded.count <= 1)
    try mac.moving().move()
    mac.expectMoved(atLogin: atLogin)
    #expect(mac.leftovers.isEmpty)
}

/// Cut short at every step, one after the other.
@Test func aMoveMayBeCutShortAgainAndAgain() throws {
    let mac = try Mac()
    for step in MovingIn.Step.allCases {
        #expect(throws: Cut.self) {
            try mac.moving { if $0 == step { throw Cut() } }.move()
        }
    }
    try mac.moving().move()
    mac.expectMoved()
    #expect(mac.leftovers.isEmpty)
}

@Test func nothingMovesWhileTheEarlierAppStaysOpen() throws {
    let mac = try Mac()
    (mac.isOpen, mac.quits) = (true, false)
    let before = mac.leftovers
    #expect(throws: MovingIn.Trouble.self) { try mac.moving().move() }
    mac.moving().startHubAgain()
    #expect(mac.leftovers == before && mac.settings(new) == nil)
    #expect(mac.loaded == ["\(old).hub": mac.path("bin/mphd", of: old)] && mac.loads.isEmpty)
}

@Test func theHubRunsAgainWhereMovingFails() throws {
    let mac = try Mac()
    #expect(throws: Cut.self) {
        try mac.moving { if $0 == .hubEnded { throw Cut() } }.move()
    }
    mac.moving().startHubAgain()
    #expect(mac.loaded == ["\(old).hub": mac.path("bin/mphd", of: old)])
}

@Test func aMacWithoutTheEarlierAppIsLeftAlone() throws {
    let mac = try Mac(empty: ())
    try mac.moving { _ in Issue.record("nothing is there") }.move()
    mac.moving().clear()
    #expect(try FileManager.default.contentsOfDirectory(atPath: mac.home.path).isEmpty)
}

/// Somebody opens an older app once more: it begins anew under its name.
@Test func anOlderAppTakesNothingFromTheNewOne() throws {
    let mac = try Mac()
    try mac.moving().move()
    try mac.write("other", "Library/Application Support/\(old)/access/device-key")
    try mac.save(["appLanguage": "en"], old)
    try mac.moving { _ in Issue.record("it has moved in already") }.move()
    mac.moving().clear()
    mac.expectMoved()
    #expect(mac.read("Library/Application Support/\(old)/access/device-key") == "other")
    #expect(mac.settings(old)?["appLanguage"] as? String == "en")
    #expect(mac.settings(new)?["appLanguage"] as? String == "ja")
}

/// macOS writes settings down some seconds after an app has quit.
@Test func settingsThatComeLateGoWithTheNextStart() throws {
    let mac = try Mac()
    try mac.moving().move()
    try mac.save(["appLanguage": "ja"], old)
    try mac.moving().move()
    mac.moving().clear()
    mac.expectMoved()
    #expect(mac.leftovers.isEmpty)
}

@Test func whatIsInTheWayIsSetAside() throws {
    let mac = try Mac()
    try mac.write("mine", "Library/Application Support/\(new)/notes")
    try mac.write("a file", "Library/Logs/\(new)")
    try FileManager.default.removeItem(at: mac.url(".local/bin/mphd"))
    try mac.write("another program", ".local/bin/mphd")
    try mac.moving().move()
    #expect(mac.read("Library/Application Support/\(new).before-1/notes") == "mine")
    #expect(mac.read("Library/Logs/\(new).before-1") == "a file")
    #expect(mac.read(".local/bin/mphd") == "another program")
    #expect(mac.read("Library/Application Support/\(new)/access/device-key") == "key")
    #expect(mac.read("Library/Logs/\(new)/hub.log") == "said")
}

/// A folder of somebody else's, or one that is locked.
@Test func nobodyIsKeptOutForACacheOrALog() throws {
    let mac = try Mac()
    let stuck = ["Library/Caches", "Library/HTTPStorages", "Library/Logs"].map(mac.url)
    let files = FileManager.default
    for folder in stuck {
        try files.setAttributes([.posixPermissions: 0o500], ofItemAtPath: folder.path)
    }
    defer {
        for folder in stuck {
            try? files.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path)
        }
    }
    try mac.moving().move()
    #expect(mac.read("Library/Application Support/\(new)/access/device-key") == "key")
    #expect(mac.loaded == ["\(new).hub": mac.path("bin/mphd", of: new)])
    #expect(mac.read("Library/Application Support/\(new)/.moving") == nil)
    // It has moved in: what is left there does not make it begin again.
    try mac.moving { _ in Issue.record("it has moved in already") }.move()
}

/// An agent that was started before calls `mph` at the old place as long as it runs.
@Test func sessionsFindTheProgramsUntilTheyEnd() throws {
    let mac = try Mac()
    mac.sessions = true
    try mac.moving().move()
    mac.moving().clear()
    mac.expectMoved()
    #expect(mac.leftovers == ["Library/Application Support/\(old)"])
    #expect(mac.read("Library/Application Support/\(old)/bin/mph") == "cli")
    // An older app that is opened now writes beside the logins, not over them.
    try mac.write("other", "Library/Application Support/\(old)/access/device-key")
    #expect(mac.read("Library/Application Support/\(new)/access/device-key") == "key")
    mac.sessions = false
    try mac.moving().move()
    mac.moving().clear()
    #expect(mac.leftovers.isEmpty)
    #expect(mac.read("Library/Application Support/\(new)/bridge/access/device-key") == "other")
}

@Test func theBridgeGoesWithNothingLeftOfIt() throws {
    let mac = try Mac()
    mac.sessions = true
    try mac.moving().move()
    mac.sessions = false
    mac.moving().clear()
    #expect(!FileManager.default.fileExists(atPath: mac.path("bridge", of: new)))
    #expect(mac.read("Library/Application Support/\(new)/bin/mph") == "cli")
}

@Test func noFolderOfTheReleasedAppPassesForAnApplication() {
    #expect(!HubInstall.released.hasSuffix(".app"))
}
