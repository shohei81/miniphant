import AppKit

/// Up to 0.1.18 the released app was `dev.miniphant.app`. Its folders have that
/// name, and macOS takes a folder that ends in `.app` for an application. The first
/// start under the new name brings everything over: before anything reads the
/// settings or the keys, and in steps that the next start goes on with when they are
/// cut short.
struct MovingIn {
    static let earlier = "dev.miniphant.app"

    enum Step: CaseIterable {
        case noted, settled, hubEnded, foldersMoved, agentMoved, linksTurned, hubStarted, forgotten
    }

    /// What the steps need of the Mac beside its files.
    struct System {
        /// Has the earlier app quit. False when it did not go.
        var quit: () -> Bool
        var settings: (_ app: String) -> [String: Any]?
        /// Returns once they are on the disk.
        var settle: (_ settings: [String: Any], _ app: String) throws -> Void
        var isLoaded: (_ agent: String) -> Bool
        /// Returns once the hub is gone.
        var unload: (_ agent: String) throws -> Void
        var load: (_ agent: URL) -> Void
        /// Whether a program of a session goes on that was started from `folder`.
        var isInUse: (_ folder: URL) -> Bool
    }

    enum Trouble: Error {
        case stillOpen
        case hubStays
        case settingsNotWritten
    }

    let app: String
    let home: URL
    let system: System
    /// Where the links to the hub's programs may be.
    var programs: [URL]
    /// Told of each step that is done.
    var did: (Step) throws -> Void = { _ in }

    private let files = FileManager.default
    private var library: URL { home.appending(path: "Library") }
    private func support(_ app: String) -> URL {
        library.appending(path: "Application Support/\(app)")
    }
    private func logs(_ app: String) -> URL { library.appending(path: "Logs/\(app)") }
    private func agents(_ app: String) -> [URL] {
        [library.appending(path: "LaunchAgents"), support(self.app)].map {
            $0.appending(path: "\(app).hub.plist")
        }
    }
    private var preferences: URL { library.appending(path: "Preferences/\(Self.earlier).plist") }
    /// macOS makes these itself, and what is in them is fetched again.
    private var kept: [URL] {
        ["HTTPStorages", "Caches"].map { library.appending(path: "\($0)/\(Self.earlier)") }
            + [
                library.appending(path: "HTTPStorages/\(Self.earlier).binarycookies"),
                library.appending(path: "Saved Application State/\(Self.earlier).savedState"),
            ]
    }

    /// In the folder that moves, so it is either here or there: the move has begun.
    /// It says whether the hub ran.
    private static let note = ".moving"
    /// What leads from the old place to the programs, for the sessions that go on: their
    /// agents call `mph` where it was when they began.
    private static let bridge = "bridge"

    /// Whether there is something to bring over. An app that has a key of its own has
    /// moved in, and what an older one left since is not its own.
    private var isDue: Bool {
        if hasBegun { return true }
        guard !exists(support(app).appending(path: "access/device-key")) else { return false }
        return
            ([support(Self.earlier), logs(Self.earlier), preferences] + agents(Self.earlier)
            + kept).contains(where: isThere)
    }

    private var hasBegun: Bool { noted != nil }
    private var noted: URL? {
        [app, Self.earlier].map { support($0).appending(path: Self.note) }.first(where: exists)
    }

    /// Brings over what the earlier app left. Every step looks at what is there, so all of
    /// them can be done again.
    func move() throws {
        guard isDue else { return }
        guard system.quit() else { throw Trouble.stillOpen }
        let old = Self.earlier
        if !hasBegun {
            try files.createDirectory(at: support(old), withIntermediateDirectories: true)
            try write(
                Data((system.isLoaded("\(old).hub") ? "hub" : "").utf8),
                to: support(old).appending(path: Self.note))
        }
        let ran = noted.flatMap { try? String(contentsOf: $0, encoding: .utf8) } == "hub"
        try did(.noted)

        if let settings = system.settings(old), !settings.isEmpty {
            try system.settle(settings, app)
        }
        try did(.settled)

        if system.isLoaded("\(old).hub") { try system.unload("\(old).hub") }
        try did(.hubEnded)

        try move(support(old), to: support(app))
        // What the app can do without keeps nobody from it.
        try? move(logs(old), to: logs(app))
        try? buildBridge()
        try did(.foldersMoved)

        for (from, to) in zip(agents(old), agents(app)) where exists(from) {
            // First what it says, then its name: there is never a second one.
            if let agent = NSDictionary(contentsOf: from) {
                try write(
                    PropertyListSerialization.data(
                        fromPropertyList: renamed(agent), format: .xml, options: 0), to: from)
            }
            try rename(from, to)
        }
        try did(.agentMoved)

        for link in programs.flatMap({ [$0.appending(path: "mphd"), $0.appending(path: "mph")] }) {
            let program = support(app).appending(path: "bin/\(link.lastPathComponent)")
            let before = support(old).appending(path: "bin/\(link.lastPathComponent)")
            guard destination(of: link) == before.path else { continue }
            // A folder that takes no writing any more keeps its link.
            let fresh = link.deletingLastPathComponent()
                .appending(path: ".\(link.lastPathComponent).new")
            try? files.removeItem(at: fresh)
            try? files.createSymbolicLink(atPath: fresh.path, withDestinationPath: program.path)
            try? rename(fresh, link)
        }
        try did(.linksTurned)

        if ran, !system.isLoaded("\(app).hub"), let agent = agents(app).first(where: exists) {
            system.load(agent)
        }
        try did(.hubStarted)

        // The settings by their file: asked to drop them, macOS writes an empty one later.
        for left in kept + [preferences] where isThere(left) { try? files.removeItem(at: left) }
        try did(.forgotten)
        if let noted { try files.removeItem(at: noted) }
    }

    /// Starts the hub again where moving stopped, as whichever app it still is.
    func startHubAgain() {
        guard noted.flatMap({ try? String(contentsOf: $0, encoding: .utf8) }) == "hub",
            !system.isLoaded("\(Self.earlier).hub"), !system.isLoaded("\(app).hub")
        else { return }
        let manual = support(Self.earlier).appending(path: "\(Self.earlier).hub.plist")
        let all = agents(app) + agents(Self.earlier) + [manual]
        if let agent = all.first(where: exists) { system.load(agent) }
    }

    /// Takes away what had to stay for a while: settings that macOS wrote down only after
    /// the earlier app had quit, and the bridge once no session needs it.
    func clear() {
        let old = support(Self.earlier)
        // An older app that was opened since has a key there, and keeps its settings.
        if exists(preferences), !files.fileExists(atPath: old.path + "/access/device-key") {
            try? files.removeItem(at: preferences)
        }
        guard isBridge(old), !system.isInUse(old) else { return }
        try? files.removeItem(at: old)
        let bridge = support(app).appending(path: Self.bridge)
        try? files.removeItem(at: bridge.appending(path: "bin"))
        // Only when it is empty: an older app that was opened meanwhile wrote there.
        rmdir(bridge.path)
    }

    // MARK: - Files

    private func buildBridge() throws {
        let old = support(Self.earlier)
        guard !exists(old), system.isInUse(old) else { return }
        let bridge = support(app).appending(path: Self.bridge)
        try files.createDirectory(at: bridge, withIntermediateDirectories: true)
        let bin = bridge.appending(path: "bin")
        if !exists(bin) {
            try files.createSymbolicLink(atPath: bin.path, withDestinationPath: "../bin")
        }
        try files.createSymbolicLink(
            atPath: old.path, withDestinationPath: "\(app)/\(Self.bridge)")
    }

    private func isBridge(_ place: URL) -> Bool {
        destination(of: place) == "\(app)/\(Self.bridge)"
    }

    private func destination(of link: URL) -> String? {
        try? files.destinationOfSymbolicLink(atPath: link.path)
    }

    /// Also a link that leads nowhere.
    private func exists(_ file: URL) -> Bool {
        (try? files.attributesOfItem(atPath: file.path)) != nil
    }

    private func isThere(_ file: URL) -> Bool { exists(file) && !isBridge(file) }

    /// Whole, by one rename. What is in the way is set aside.
    private func move(_ from: URL, to: URL) throws {
        guard isThere(from) else { return }
        if exists(to) {
            let aside = (1...).lazy.map { to.appendingPathExtension("before-\($0)") }
                .first { !exists($0) }!
            try rename(to, aside)
        }
        try rename(from, to)
    }

    private func rename(_ from: URL, _ to: URL) throws {
        guard Darwin.rename(from.path, to.path) == 0 else {
            throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
        }
    }

    /// Whole or not at all, and on the disk before anything goes on.
    private func write(_ data: Data, to file: URL) throws {
        try data.write(to: file, options: .atomic)
        try Self.keep(file)
    }

    /// Waits until the disk itself has it.
    static func keep(_ file: URL) throws {
        let handle = try FileHandle(forUpdating: file)
        defer { try? handle.close() }
        if fcntl(handle.fileDescriptor, F_FULLFSYNC) != 0 { try handle.synchronize() }
    }

    /// The same with the new name in every text: the label, the paths, the search path.
    private func renamed(_ value: Any) -> Any {
        switch value {
        case let text as String:
            text.components(separatedBy: "/").map { part in
                part == Self.earlier || part == "\(Self.earlier).hub"
                    ? part.replacingOccurrences(of: Self.earlier, with: app) : part
            }.joined(separator: "/")
        case let list as [Any]: list.map(renamed)
        case let table as [String: Any]: table.mapValues(renamed)
        default: value
        }
    }
}

// MARK: - On this Mac

extension MovingIn {
    /// Before anything else when the released app starts; no other copy moves.
    @MainActor
    static func run() {
        guard Bundle.main.bundleIdentifier == HubInstall.released else { return }
        let home = FileManager.default.homeDirectoryForCurrentUser
        let moving = MovingIn(
            app: HubInstall.released, home: home, system: .mac(home: home),
            programs: [URL(filePath: "/usr/local/bin"), home.appending(path: ".local/bin")])
        do {
            try moving.move()
            moving.clear()
        } catch {
            moving.startHubAgain()
            say(error)
            exit(0)
        }
    }

    /// Starting without them would be starting anew: the user is told, and nothing else
    /// happens.
    @MainActor
    private static func say(_ error: any Error) {
        let settings = UserDefaults.standard.persistentDomain(forName: earlier)
        let chosen = (settings?["appLanguage"] as? String).flatMap(AppLanguage.init)
        let lang = (chosen ?? .stored).resolved
        let alert = NSAlert()
        switch error {
        case Trouble.stillOpen:
            alert.messageText = lang.t(
                "Quit the Miniphant that is still open, then open this one again.",
                "開いたままのMiniphantを終了してから、もう一度開いてください。")
        default:
            alert.messageText = lang.t(
                "Make some room on the disk or restart this Mac, then open Miniphant again to finish the update.",
                "ディスクの空きを増やすか、このMacを再起動してから、Miniphantをもう一度開くと、アップデートが完了します。")
            alert.informativeText = error.localizedDescription
        }
        alert.addButton(withTitle: lang.t("Quit", "終了"))
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
        alert.runModal()
    }
}

extension MovingIn.System {
    static func mac(home: URL) -> Self {
        let domain = "gui/\(getuid())"
        func isLoaded(_ agent: String) -> Bool {
            run("/bin/launchctl", "print", "\(domain)/\(agent)") != nil
        }
        func wait(seconds: Int, until isDone: () -> Bool) -> Bool {
            for _ in 0..<seconds * 10 {
                if isDone() { return true }
                usleep(100_000)
            }
            return isDone()
        }
        return Self(
            quit: {
                let open = NSRunningApplication.runningApplications(
                    withBundleIdentifier: MovingIn.earlier)
                open.forEach { $0.terminate() }
                return wait(seconds: 15) { open.allSatisfy { kill($0.processIdentifier, 0) != 0 } }
            },
            settings: { UserDefaults.standard.persistentDomain(forName: $0) },
            settle: { settings, app in
                let now = UserDefaults.standard.persistentDomain(forName: app) ?? [:]
                UserDefaults.standard.setPersistentDomain(
                    now.merging(settings) { $1 }, forName: app)
                CFPreferencesAppSynchronize(app as CFString)
                // macOS writes them when it likes.
                let file = home.appending(path: "Library/Preferences/\(app).plist")
                let isWritten = wait(seconds: 15) {
                    let written = NSDictionary(contentsOf: file) as? [String: Any]
                    return written.map { settings.keys.allSatisfy($0.keys.contains) } ?? false
                }
                guard isWritten else { throw MovingIn.Trouble.settingsNotWritten }
                try MovingIn.keep(file)
            },
            isLoaded: isLoaded,
            unload: { agent in
                _ = run("/bin/launchctl", "bootout", "\(domain)/\(agent)")
                guard wait(seconds: 15, until: { !isLoaded(agent) }) else {
                    throw MovingIn.Trouble.hubStays
                }
            },
            load: { _ = run("/bin/launchctl", "bootstrap", domain, $0.path) },
            isInUse: { folder in
                let hub = "\(folder.path)/bin/mphd terminals serve"
                let all = (run("/bin/ps", "-axww", "-o", "pid=,ppid=,command=") ?? "")
                    .split(separator: "\n")
                    .map { $0.split(separator: " ", maxSplits: 2, omittingEmptySubsequences: true) }
                    .filter { $0.count == 3 }
                // The process that holds the terminals lives with the hub: only with a
                // program in it does it need what is there.
                let holders = Set(all.filter { $0[2].contains(hub) }.map { $0[0] })
                return all.contains { holders.contains($0[1]) }
            })
    }

    /// What it printed; nil when it failed.
    private static func run(_ program: String, _ arguments: String...) -> String? {
        let process = Process()
        process.executableURL = URL(filePath: program)
        process.arguments = arguments
        let out = Pipe()
        process.standardOutput = out
        process.standardError = FileHandle.nullDevice
        guard (try? process.run()) != nil else { return nil }
        let said = out.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        return process.terminationStatus == 0 ? String(decoding: said, as: UTF8.self) : nil
    }
}
