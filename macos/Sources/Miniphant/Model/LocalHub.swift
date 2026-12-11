import Foundation
import Observation

/// Where the pieces of this Mac's hub are. Everything outside the bundle is
/// named after the app's bundle identifier, so a copy of the app with
/// another identifier has a launch agent, binaries and settings of its own.
enum HubInstall {
    static let appID = Bundle.main.bundleIdentifier ?? "dev.miniphant.app"
    /// The launch agent's name in launchd.
    static let label = "\(appID).hub"
    /// The name the app pairs itself under.
    static let device = appID
    static let defaultListen = "127.0.0.1:4747"

    /// The hub and the command line the bundle carries; `nil` when the app
    /// does not run from a bundle that `build-app.sh` assembled.
    static let bundled: URL? = {
        let helpers = Bundle.main.bundleURL.appending(path: "Contents/Helpers")
        let hub = helpers.appending(path: "mphd").path
        return FileManager.default.isExecutableFile(atPath: hub) ? helpers : nil
    }()

    static let programs = ["mphd", "mph"]

    private static var library: URL {
        FileManager.default.homeDirectoryForCurrentUser.appending(path: "Library")
    }
    static var support: URL { library.appending(path: "Application Support/\(appID)") }
    /// The copy launchd runs. It stays where it is while the app is moved,
    /// replaced by an update, or run from a disk image.
    static var bin: URL { support.appending(path: "bin") }
    static var log: URL { library.appending(path: "Logs/\(appID)/hub.log") }
    /// launchd loads what is in this directory at login.
    static var loginAgent: URL { library.appending(path: "LaunchAgents/\(label).plist") }
    /// The agent of a hub that does not start at login.
    static var manualAgent: URL { support.appending(path: "\(label).plist") }
    static var domain: String { "gui/\(getuid())" }
}

/// The hub on this Mac, as far as the app looks after it: installing it as
/// a launch agent, starting and stopping it, pairing devices with it. A hub
/// the user runs themselves is seen and left alone.
@MainActor
@Observable
final class LocalHub {
    enum State: Equatable {
        /// No hub is set up here and none answers.
        case absent
        /// A hub answers that the app did not set up.
        case foreign(address: String)
        /// Set up by the app, and not loaded into launchd.
        case stopped
        /// Loaded, and not answering: on its way up, or failing to start.
        case starting
        case running
    }

    /// A device paired with the hub.
    struct Device: Identifiable, Equatable {
        let name: String
        let control: Bool
        var id: String { name }
    }

    struct Problem: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    private(set) var state = State.absent
    private(set) var startsAtLogin = false
    /// The address the hub is told to listen on.
    private(set) var listen: String
    /// This Mac's address on its tailnet, while Tailscale is on.
    private(set) var tailscale: String?
    /// The directory `mph` and `mphd` are linked into, if the user asked.
    private(set) var commandLine: String?
    /// False when that directory is not on the shell's search path.
    private(set) var commandLineOnPath = true
    private(set) var devices: [Device] = []
    /// The relay the hub uses (`mphd relay`), if any.
    private(set) var relay: String?
    /// Whether the hub is registered at that relay, as it last said.
    private(set) var relayRegistered = false
    /// True while something the user asked for is under way.
    private(set) var busy = false
    /// Why the last thing the user asked for did not happen.
    private(set) var failure: String?

    /// Whether the app carries a hub at all.
    let available = HubInstall.bundled != nil

    @ObservationIgnored private let defaults = UserDefaults.standard
    @ObservationIgnored private let files = FileManager.default
    /// The shell's search path, asked for once per run.
    @ObservationIgnored private var shellPath: [String]?
    /// The last answer of a hub the app did not set up.
    @ObservationIgnored private var foreignProbe: (address: String, at: Date, answers: Bool)?
    /// When the app last had launchd start the hub.
    @ObservationIgnored private var bootstrapped: Date?

    private enum DefaultsKey {
        static let listen = "hubListen"
        /// Not offered in the app: variables added to the hub's environment,
        /// e.g. `MPHANT_HOME` for a second copy of the app with a hub of
        /// its own.
        static let environment = "hubEnvironment"
    }

    init() {
        listen = defaults.string(forKey: DefaultsKey.listen) ?? HubInstall.defaultListen
    }

    // MARK: - What is there

    private var extraEnvironment: [String: String] {
        defaults.dictionary(forKey: DefaultsKey.environment) as? [String: String] ?? [:]
    }

    /// The hub's directory: bots, conversations, devices, its identity.
    private var home: URL {
        extraEnvironment["MPHANT_HOME"].map { URL(fileURLWithPath: $0) }
            ?? files.homeDirectoryForCurrentUser.appending(path: ".mphant")
    }

    /// The hub's directory as the user would write it.
    var homeName: String { Self.abbreviated(home.path) }
    var logName: String { Self.abbreviated(HubInstall.log.path) }

    var isInstalled: Bool {
        files.fileExists(atPath: HubInstall.loginAgent.path)
            || files.fileExists(atPath: HubInstall.manualAgent.path)
    }

    /// Whether there is a hub here that devices can be paired with.
    var canPair: Bool {
        switch state {
        case .absent: false
        case .foreign, .stopped, .starting, .running: available
        }
    }

    /// Where this Mac reaches the hub.
    var ownAddress: String {
        if case .foreign(let address) = state { return Self.reachable(address) }
        return Self.reachable(listen)
    }

    /// The address to put into another device's pairing link, or `nil` when
    /// the hub listens where only this Mac can reach it.
    var addressForDevices: String? {
        let address = if case .foreign(let address) = state { address } else { listen }
        let (host, port) = Self.split(address)
        if HubAddress.isLoopback(address) { return nil }
        if Self.unspecified.contains(host) { return tailscale.map { "\($0):\(port)" } }
        return address
    }

    /// The loopback address with the port the hub uses.
    var loopbackListen: String { "127.0.0.1:\(Self.split(listen).port)" }
    /// The tailnet address with the port the hub uses.
    var tailscaleListen: String? { tailscale.map { "\($0):\(Self.split(listen).port)" } }

    /// Looks at what is on this Mac now.
    func refresh() async {
        tailscale = LocalNetwork.tailscaleAddress
        startsAtLogin = files.fileExists(atPath: HubInstall.loginAgent.path)
        commandLine = linkedDirectory()
        readRelay()
        if isInstalled {
            // Asked of launchd and the hub's files: a connection to the hub
            // would be a failed handshake in its log, every time.
            switch await jobState() {
            case nil: state = .stopped
            case "running" where hubListens(since: nil): state = .running
            default: state = .starting
            }
        } else if let address = runningAddress, await foreignAnswers(at: address) {
            state = .foreign(address: address)
        } else {
            state = .absent
        }
    }

    /// Whether a hub the app did not set up answers. Asked again at most
    /// every half minute, since each question is a line in that hub's log.
    private func foreignAnswers(at address: String) async -> Bool {
        if let probe = foreignProbe, probe.address == address,
            Date().timeIntervalSince(probe.at) < 30
        {
            return probe.answers
        }
        let answers = await LocalNetwork.answers(Self.reachable(address))
        foreignProbe = (address, Date(), answers)
        return answers
    }

    /// Whether the hub wrote that it listens where it is told to, after
    /// `date` if one is given. It writes that once it is bound.
    private func hubListens(since date: Date?) -> Bool {
        let file = home.appending(path: "listen")
        guard runningAddress == listen else { return false }
        guard let date else { return true }
        let written = (try? files.attributesOfItem(atPath: file.path)[.modificationDate]) as? Date
        return written.map { $0 > date.addingTimeInterval(-1) } ?? false
    }

    /// The same, unless something the user asked for is changing it.
    func poll() async {
        if !busy { await refresh() }
    }

    /// Where the hub of this directory last said it listens.
    private var runningAddress: String? {
        (try? String(contentsOf: home.appending(path: "listen"), encoding: .utf8))?
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// What `relay.toml` names, and what the running hub last wrote about
    /// it in `relay-state`: the host, then `registered` or `waiting`.
    private func readRelay() {
        let settings = try? String(contentsOf: home.appending(path: "relay.toml"), encoding: .utf8)
        relay =
            settings?.split(whereSeparator: \.isNewline).lazy.compactMap { line in
                let parts = line.split(separator: "=", maxSplits: 1)
                guard parts.count == 2, parts[0].trimmingCharacters(in: .whitespaces) == "host"
                else { return nil }
                return parts[1].trimmingCharacters(in: CharacterSet(charactersIn: " \"'"))
            }.first
        let state = try? String(contentsOf: home.appending(path: "relay-state"), encoding: .utf8)
        let fields = state?.split(separator: "\t").map(String.init) ?? []
        relayRegistered = relay.map { Array(fields.prefix(2)) == [$0, "registered"] } ?? false
    }

    // MARK: - What the user asks for

    /// Runs one of the actions below for the user: one at a time, and what
    /// fails is kept as a sentence to show. Returns whether it went through.
    @discardableResult
    func perform(_ action: () async throws -> Void) async -> Bool {
        guard !busy else { return false }
        busy = true
        failure = nil
        defer { busy = false }
        do {
            try await action()
            await refresh()
            return true
        } catch {
            failure = error.userMessage
            await refresh()
            return false
        }
    }

    /// When the app starts: a hub the app set up gets the binaries of this
    /// version of the app, and is started again if they changed under it.
    func launch() async {
        await refresh()
        guard available, isInstalled || commandLine != nil else { return }
        await perform {
            let changed = try installPrograms()
            guard isInstalled else { return }
            try await writeAgent(atLogin: startsAtLogin)
            if changed, await isLoaded() {
                try await unload()
                try await load()
            }
        }
    }

    /// Makes sure a hub runs here: sets one up as a launch agent that
    /// starts at login, or starts the one set up earlier. A hub the user
    /// runs themselves is left as it is.
    func setUp() async throws {
        await refresh()
        switch state {
        case .foreign, .running:
            return
        case .starting:
            try await waitUntilAnswering()
        case .stopped:
            try await start()
        case .absent:
            try await refuseIfTaken()
            try installPrograms()
            try await writeAgent(atLogin: true)
            try await load()
        }
    }

    func start() async throws {
        try await refuseIfTaken()
        try await load()
    }

    func stop() async throws {
        try await unload()
    }

    /// Moves the agent into or out of the directory launchd loads at login.
    /// The running hub is not touched.
    func setStartsAtLogin(_ atLogin: Bool) async throws {
        try await writeAgent(atLogin: atLogin)
    }

    /// Has the hub listen on another address. If it does not come up
    /// there, it goes back to where it listened.
    func setListen(_ address: String) async throws {
        let previous = listen
        guard address != previous else { return }
        try await move(to: address)
        do {
            try await waitIfLoaded()
        } catch {
            try? await move(to: previous)
            try? await waitIfLoaded()
            throw error
        }
    }

    private func move(to address: String) async throws {
        listen = address
        defaults.set(address, forKey: DefaultsKey.listen)
        guard isInstalled else { return }
        let loaded = await isLoaded()
        if loaded { try await unload() }
        try await writeAgent(atLogin: startsAtLogin)
        if loaded { try await bootstrap() }
    }

    private func waitIfLoaded() async throws {
        if await isLoaded() { try await waitUntilAnswering() }
    }

    /// Takes off this Mac everything the app put there for the hub. The
    /// hub's own directory, with the bots in it, stays.
    func uninstall() async throws {
        try await unload()
        try removeCommandLine()
        for url in [
            HubInstall.loginAgent, HubInstall.manualAgent, HubInstall.support,
            HubInstall.log.deletingLastPathComponent(),
        ] where files.fileExists(atPath: url.path) {
            try files.removeItem(at: url)
        }
        defaults.removeObject(forKey: DefaultsKey.listen)
        listen = HubInstall.defaultListen
    }

    // MARK: - Devices

    /// Pairs a device and returns its pairing link, which the hub cannot
    /// show again. The protocol has no command for this, so the hub's own
    /// program does it, on the hub's directory. `replacing` first revokes a
    /// device of the same name.
    func pair(device: String, control: Bool, address: String, replacing: Bool = false)
        async throws -> String
    {
        if replacing, try await pairedDevices().contains(where: { $0.name == device }) {
            try await hub(["revoke", device])
        }
        var arguments = ["pair", device, "--addr", address]
        if !control { arguments.append("--read-only") }
        let link = try await hub(arguments).trimmingCharacters(in: .whitespacesAndNewlines)
        devices = (try? await pairedDevices()) ?? devices
        return link
    }

    func revoke(_ device: Device) async throws {
        try await hub(["revoke", device.name])
        devices = try await pairedDevices()
    }

    func loadDevices() async {
        guard canPair, let devices = try? await pairedDevices() else { return }
        self.devices = devices
    }

    private func pairedDevices() async throws -> [Device] {
        try await hub(["devices"]).split(whereSeparator: \.isNewline).compactMap { line in
            let fields = line.split(separator: "\t")
            guard fields.count == 2 else { return nil }
            return Device(name: String(fields[0]), control: fields[1] == "control")
        }
    }

    /// Has the hub use the relay `host`, or none. The running hub follows
    /// within a second, and tells its devices.
    func setRelay(_ host: String?) async throws {
        if let host {
            try await hub(["relay", host])
        } else {
            try await hub(["relay", "off"])
        }
    }

    /// Runs the hub's program for one of its commands and returns what it
    /// printed. A pairing link it prints goes nowhere but to the caller.
    @discardableResult
    private func hub(_ arguments: [String]) async throws -> String {
        guard let bundled = HubInstall.bundled else {
            throw Problem(message: "This copy of Miniphant does not carry a hub.")
        }
        let output = try await Tool.run(
            bundled.appending(path: "mphd"), arguments, environment: extraEnvironment)
        guard output.succeeded else {
            let complaint = output.complaint
            throw Problem(message: complaint.prefix(1).uppercased() + complaint.dropFirst() + ".")
        }
        return output.stdout
    }

    // MARK: - Command line

    /// Links `mph` and `mphd` into a directory for programs, so they can be
    /// typed in a terminal. Nothing that is already there is replaced.
    func installCommandLine() async throws {
        try installPrograms()
        let directory =
            files.isWritableFile(atPath: "/usr/local/bin")
            ? "/usr/local/bin"
            : files.homeDirectoryForCurrentUser.appending(path: ".local/bin").path
        try files.createDirectory(atPath: directory, withIntermediateDirectories: true)
        let links = HubInstall.programs.map { name in
            (path: "\(directory)/\(name)", target: HubInstall.bin.appending(path: name).path)
        }
        let missing = try links.filter { link in
            if let existing = try? files.destinationOfSymbolicLink(atPath: link.path) {
                guard existing == link.target else {
                    throw Problem(
                        message:
                            "\(Self.abbreviated(link.path)) already leads to another program, and was left alone."
                    )
                }
                return false
            }
            guard !files.fileExists(atPath: link.path) else {
                throw Problem(
                    message: "\(Self.abbreviated(link.path)) already exists, and was left alone.")
            }
            return true
        }
        for link in missing {
            try files.createSymbolicLink(atPath: link.path, withDestinationPath: link.target)
        }
        commandLineOnPath = await searchPath().contains(directory)
    }

    /// Removes the links, and only links that lead to this app's programs.
    func removeCommandLine() throws {
        guard let directory = linkedDirectory() else { return }
        for name in HubInstall.programs {
            let path = "\(directory)/\(name)"
            if (try? files.destinationOfSymbolicLink(atPath: path))
                == HubInstall.bin.appending(path: name).path
            {
                try files.removeItem(atPath: path)
            }
        }
    }

    /// The command line's directory as the user would write it.
    var commandLineName: String? { commandLine.map(Self.abbreviated) }

    private func linkedDirectory() -> String? {
        let target = HubInstall.bin.appending(path: "mph").path
        return [
            "/usr/local/bin", files.homeDirectoryForCurrentUser.appending(path: ".local/bin").path,
        ]
        .first { (try? files.destinationOfSymbolicLink(atPath: "\($0)/mph")) == target }
    }

    // MARK: - Files

    /// Copies the bundle's programs to where launchd runs them, if they are
    /// not the same there already. Returns whether anything changed.
    @discardableResult
    private func installPrograms() throws -> Bool {
        guard let bundled = HubInstall.bundled else {
            throw Problem(message: "This copy of Miniphant does not carry a hub.")
        }
        try files.createDirectory(at: HubInstall.bin, withIntermediateDirectories: true)
        var changed = false
        for name in HubInstall.programs {
            let source = bundled.appending(path: name)
            let destination = HubInstall.bin.appending(path: name)
            if files.contentsEqual(atPath: source.path, andPath: destination.path) { continue }
            // Beside it first and then renamed over it: a hub that is
            // running keeps the file it was started from.
            let fresh = HubInstall.bin.appending(path: ".\(name).new")
            try? files.removeItem(at: fresh)
            try files.copyItem(at: source, to: fresh)
            guard rename(fresh.path, destination.path) == 0 else {
                throw CocoaError(
                    .fileWriteUnknown, userInfo: [NSFilePathErrorKey: destination.path])
            }
            changed = true
        }
        return changed
    }

    /// Writes the launch agent where `atLogin` says, and removes it from
    /// the other place. A file that already says the same is not rewritten.
    private func writeAgent(atLogin: Bool) async throws {
        var environment = extraEnvironment
        environment["MPHANT_LISTEN"] = listen
        // launchd gives an agent the system's directories only. The hub
        // finds the harnesses of the bots, and those find their own tools,
        // where the user's shell would.
        environment["PATH"] = await searchPath().joined(separator: ":")
        let agent: [String: Any] = [
            "Label": HubInstall.label,
            "ProgramArguments": [HubInstall.bin.appending(path: "mphd").path],
            "EnvironmentVariables": environment,
            "RunAtLoad": true,
            // Started again unless it ends by itself without an error.
            "KeepAlive": ["SuccessfulExit": false],
            "StandardOutPath": HubInstall.log.path,
            "StandardErrorPath": HubInstall.log.path,
            // Lets System Settings list the agent under the app's name.
            "AssociatedBundleIdentifiers": [HubInstall.appID],
        ]
        let data = try PropertyListSerialization.data(
            fromPropertyList: agent, format: .xml, options: 0)
        let (place, other) =
            atLogin
            ? (HubInstall.loginAgent, HubInstall.manualAgent)
            : (HubInstall.manualAgent, HubInstall.loginAgent)
        if files.contents(atPath: place.path) != data {
            try files.createDirectory(
                at: place.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: place, options: .atomic)
        }
        if files.fileExists(atPath: other.path) { try files.removeItem(at: other) }
        startsAtLogin = atLogin
    }

    /// The directories the user's shell looks for programs in, as an
    /// interactive login shell has them, and the usual ones after them.
    private func searchPath() async -> [String] {
        if let shellPath { return shellPath }
        var directories: [String] = []
        let shell = ProcessInfo.processInfo.environment["SHELL"] ?? "/bin/zsh"
        // Whatever the shell's start-up files print comes first; the path
        // is the last line. A shell that hangs on them is given up on.
        if let output = try? await Tool.run(
            URL(fileURLWithPath: shell), ["-ilc", "/usr/bin/printenv PATH"], timeout: 5),
            let line = output.stdout.split(whereSeparator: \.isNewline).last
        {
            directories = line.split(separator: ":").map(String.init)
        }
        let home = files.homeDirectoryForCurrentUser.path
        directories += [
            "\(home)/.local/bin", "\(home)/.cargo/bin", "/opt/homebrew/bin", "/usr/local/bin",
            "/usr/bin", "/bin", "/usr/sbin", "/sbin",
        ]
        var seen = Set<String>()
        let path = directories.filter { $0.hasPrefix("/") && seen.insert($0).inserted }
        shellPath = path
        return path
    }

    // MARK: - launchd

    private func launchctl(_ arguments: String...) async throws -> Tool.Output {
        try await Tool.run(URL(fileURLWithPath: "/bin/launchctl"), arguments)
    }

    private var service: String { "\(HubInstall.domain)/\(HubInstall.label)" }

    private func isLoaded() async -> Bool {
        await jobState() != nil
    }

    /// What launchd says the hub's job is doing (`running`, `not running`,
    /// `spawn scheduled`, …); `nil` while it is not loaded.
    private func jobState() async -> String? {
        guard let output = try? await launchctl("print", service), output.succeeded else {
            return nil
        }
        let line = output.stdout.split(whereSeparator: \.isNewline).first {
            $0.trimmingCharacters(in: .whitespaces).hasPrefix("state = ")
        }
        return line.map { String($0.trimmingCharacters(in: .whitespaces).dropFirst(8)) } ?? ""
    }

    /// Loads the agent, which starts the hub, and waits for it to answer.
    private func load() async throws {
        try await bootstrap()
        try await waitUntilAnswering()
    }

    private func bootstrap() async throws {
        guard await !isLoaded() else { return }
        rotateLog()
        bootstrapped = Date()
        let agent = startsAtLogin ? HubInstall.loginAgent : HubInstall.manualAgent
        let output = try await launchctl("bootstrap", HubInstall.domain, agent.path)
        guard output.succeeded else {
            throw Problem(
                message:
                    "macOS did not start the hub (\(output.complaint)). If Miniphant is switched off under System Settings › General › Login Items, switch it on there."
            )
        }
    }

    /// Unloads the agent, which ends the hub, and waits until it is gone.
    private func unload() async throws {
        guard await isLoaded() else { return }
        _ = try await launchctl("bootout", service)
        for _ in 0..<50 {
            if await !isLoaded() { return }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw Problem(message: "The hub did not stop.")
    }

    private func waitUntilAnswering() async throws {
        let address = Self.reachable(listen)
        for _ in 0..<75 {
            if await jobState() == "running", hubListens(since: bootstrapped) { return }
            try await Task.sleep(for: .milliseconds(200))
        }
        throw Problem(
            message: "The hub was started and does not answer at \(address). Its log is \(logName)."
        )
    }

    /// A second hub on the same address would fail to start, again and
    /// again; one on the same directory would write over the other's files.
    private func refuseIfTaken() async throws {
        let address = Self.reachable(listen)
        guard await !isLoaded(), await LocalNetwork.answers(address) else { return }
        throw Problem(
            message:
                "Something already answers at \(address): a hub started outside Miniphant, or another program. Stop it first."
        )
    }

    /// Keeps one earlier log, so the file cannot grow without end.
    private func rotateLog() {
        let log = HubInstall.log
        try? files.createDirectory(
            at: log.deletingLastPathComponent(), withIntermediateDirectories: true)
        guard let size = try? files.attributesOfItem(atPath: log.path)[.size] as? Int,
            size > 1 << 20
        else { return }
        let earlier = log.appendingPathExtension("1")
        try? files.removeItem(at: earlier)
        try? files.moveItem(at: log, to: earlier)
    }

    // MARK: - Addresses

    private static let unspecified: Set<String> = ["0.0.0.0", "::", "[::]"]

    private static func split(_ address: String) -> (host: String, port: String) {
        guard let colon = address.lastIndex(of: ":") else { return (address, "") }
        return (String(address[..<colon]), String(address[address.index(after: colon)...]))
    }

    /// An address this Mac can connect to: a hub that listens on every
    /// interface is reached on the loopback one.
    private static func reachable(_ address: String) -> String {
        let (host, port) = split(address)
        return unspecified.contains(host) ? "127.0.0.1:\(port)" : address
    }

    private static func abbreviated(_ path: String) -> String {
        (path as NSString).abbreviatingWithTildeInPath
    }
}
