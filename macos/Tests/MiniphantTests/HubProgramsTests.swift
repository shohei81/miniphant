import Foundation
import Testing

@testable import Miniphant

/// A Mac with a place for the hub's programs, and apps that bring theirs.
private struct Place {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    var bin: URL { root.appending(path: "bin") }

    func app(_ version: String, bytes: String) throws -> HubPrograms {
        let source = root.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: source, withIntermediateDirectories: true)
        for name in HubInstall.programs {
            try Data("\(name) \(bytes)".utf8).write(to: source.appending(path: name))
        }
        return HubPrograms(source: source, bin: bin, version: version)
    }

    /// What an app does with the programs when it starts.
    func start(_ app: HubPrograms, copies: [NewerMiniphant.Copy] = []) throws -> NewerMiniphant? {
        let newer = NewerMiniphant.than(
            app.version, programs: HubPrograms.version(in: bin), copies: copies)
        if newer == nil { _ = try app.install() }
        return newer
    }

    var hub: String? {
        try? String(contentsOf: bin.appending(path: "mphd"), encoding: .utf8)
    }

    func remove() { try? FileManager.default.removeItem(at: root) }
}

@Test func anOlderAppLeavesANewerHubAsItIs() throws {
    let place = Place()
    defer { place.remove() }
    #expect(try place.start(place.app("0.1.13", bytes: "new")) == nil)
    let newer = try place.start(place.app("0.1.6", bytes: "old"))
    #expect(newer == NewerMiniphant(version: "0.1.13", app: nil))
    #expect(place.hub == "mphd new" && HubPrograms.version(in: place.bin) == "0.1.13")
}

@Test func aNewerAppReplacesAnOlderHub() throws {
    let place = Place()
    defer { place.remove() }
    _ = try place.start(place.app("0.1.9", bytes: "old"))
    #expect(try place.start(place.app("0.1.13", bytes: "new")) == nil)
    #expect(place.hub == "mphd new" && HubPrograms.version(in: place.bin) == "0.1.13")
}

@Test func otherBytesOfTheSameVersionAreReplaced() throws {
    let place = Place()
    defer { place.remove() }
    let first = try place.app("0.1.13", bytes: "one")
    #expect(try first.install())
    #expect(try !first.install(), "nothing changed, and the hub goes on")
    #expect(try place.app("0.1.13", bytes: "two").install())
    #expect(place.hub == "mphd two")
}

/// As the versions before this one left them, or with something else written there.
@Test(arguments: [nil, "", "unknown", "13"])
func programsOfNoKnownVersionAreReplaced(said: String?) throws {
    let place = Place()
    defer { place.remove() }
    _ = try place.app("9.9.9", bytes: "some").install()
    let note = place.bin.appending(path: "version")
    try FileManager.default.removeItem(at: note)
    if let said { try Data(said.utf8).write(to: note) }
    #expect(try place.start(place.app("0.1.13", bytes: "mine")) == nil)
    #expect(place.hub == "mphd mine")
}

@Test func aVersionWithoutProgramsKeepsNothingOut() throws {
    let place = Place()
    defer { place.remove() }
    _ = try place.app("0.1.13", bytes: "new").install()
    try FileManager.default.removeItem(at: place.bin.appending(path: "mphd"))
    #expect(HubPrograms.version(in: place.bin) == nil)
}

@Test func theNewestCopyOfTheAppIsOffered() {
    func copy(_ version: String) -> NewerMiniphant.Copy {
        .init(version: version, url: URL(filePath: "/\(version)/Miniphant.app"))
    }
    func newer(_ mine: String, _ programs: String?, _ copies: String...) -> NewerMiniphant? {
        NewerMiniphant.than(mine, programs: programs, copies: copies.map(copy))
    }
    let latest = NewerMiniphant(version: "0.1.13", app: copy("0.1.13").url)
    #expect(newer("0.1.6", "0.1.6", "0.1.6", "0.1.13", "0.1.9") == latest)
    #expect(newer("0.1.6", "0.1.13", "0.1.13") == latest)
    #expect(newer("0.1.6", nil, "0.1.13") == latest)
    #expect(newer("0.1.13", "0.1.6", "0.1.6", "0.1.13") == nil)
    // That one would ask the same.
    #expect(newer("0.1.6", "0.1.13", "0.1.9") == NewerMiniphant(version: "0.1.13", app: nil))
    // What is no release: a build with a suffix comes before its release, and
    // what cannot be compared says nothing.
    #expect(newer("0.1.13-beta.1", nil, "0.1.13") == latest)
    #expect(newer("0.1.13", "0.1.13-beta.1", "0.1.13-beta.1") == nil)
    #expect(newer("0.1.13", "unknown", "0", "dev") == nil)
}
