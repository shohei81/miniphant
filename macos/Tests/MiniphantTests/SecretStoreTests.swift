import Foundation
import Testing

@testable import Miniphant

/// A folder of its own, gone when the test is done.
private func withStore(_ run: (SecretStore) throws -> Void) rethrows {
    let folder = FileManager.default.temporaryDirectory
        .appending(path: "miniphant-test-\(UUID().uuidString)/access")
    defer { try? FileManager.default.removeItem(at: folder.deletingLastPathComponent()) }
    try run(SecretStore(folder: folder))
}

private func mode(_ url: URL) throws -> Int? {
    try FileManager.default.attributesOfItem(atPath: url.path)[.posixPermissions] as? Int
}

@Test func onlyTheUserCanReadALogin() throws {
    try withStore { store in
        // A folder somebody made readable is closed again.
        try FileManager.default.createDirectory(
            at: store.folder, withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o755])
        let machine = UUID()
        try store.save(.init(login: "one"), for: machine)
        try store.save(.init(login: "two", key: Data([1, 2])), for: machine)
        #expect(store.access(to: machine) == .init(login: "two", key: Data([1, 2])))
        #expect(try mode(store.folder) == 0o700)
        let names = try FileManager.default.contentsOfDirectory(atPath: store.folder.path)
        #expect(names == ["\(machine.uuidString).json"])
        #expect(try mode(store.folder.appending(path: names[0])) == 0o600)

        #expect(store.access(to: UUID()) == nil)
        store.remove(machine)
        #expect(store.access(to: machine) == nil)
    }
}

@Test func theKeyOfThisMacIsMadeOnce() throws {
    try withStore { store in
        #expect(try store.deviceKey { Data([7]) } == Data([7]))
        #expect(try store.deviceKey { Data([8]) } == Data([7]))
        // One that is there and cannot be read is no reason for a new one.
        let file = store.folder.appending(path: "device-key")
        try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: file.path)
        #expect(throws: (any Error).self) { try store.deviceKey { Data([9]) } }
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
        #expect(try store.deviceKey { Data([9]) } == Data([7]))
    }
}
