import Foundation
import Testing

@testable import CodeRules

private let fingerprint = String(repeating: "0123456789abcdef", count: 4)
private let secret = String(repeating: "fedcba9876543210", count: 4)

@Test(arguments: [
    "mphant://100.64.0.7:4747/mph1.\(fingerprint).\(secret)",
    "mphant://192.168.1.20:4747/mph1.\(fingerprint).\(secret)?relay=relay.example:8443",
    "mphant:///mph1.\(fingerprint).\(secret)?relay=relay.example",
])
func theCodeReadsBackAsTheExactPairingLink(link: String) throws {
    let modules = qrModules(of: link)
    try #require(!modules.isEmpty)
    // Square, with the finder pattern's dark corner where a scanner looks for it.
    #expect(modules.allSatisfy { $0.count == modules.count })
    #expect(modules[0][0] && modules[0].last! && modules.last![0])
    #expect(qrText(of: modules) == link, "\(picture(of: modules))")
}

@Test func textTooLongForACodeHasNoModules() {
    // 2331 bytes are the most a level-M code holds.
    #expect(qrModules(of: String(repeating: "x", count: 2332)).isEmpty)
    #expect(qrModules(of: String(repeating: "x", count: 4000)).isEmpty)
}

@Test func textBeyondASCIIReadsBack() {
    let text = "mphant://hub.example/?name=Café 🐘 日本"
    let modules = qrModules(of: text)
    #expect(qrText(of: modules) == text, "\(picture(of: modules))")
}

// Core Image draws nothing on a Mac without a GPU, such as a CI virtual
// machine, so the codes are worked out without it.
@Test func theCodesDoNotNeedCoreImage() throws {
    let sources = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Sources/CodeRules")
    let files = try FileManager.default.contentsOfDirectory(at: sources, includingPropertiesForKeys: nil)
    #expect(!files.isEmpty)
    for file in files where file.pathExtension == "swift" {
        let imports = try String(contentsOf: file, encoding: .utf8)
            .split(separator: "\n").filter { $0.hasPrefix("import ") }
        #expect(!imports.contains { $0.contains("CoreImage") || $0.contains("CoreGraphics") }, "\(file.lastPathComponent)")
    }
}

// Codes of every size class: from version 7 they carry version information,
// and from version 10 longer length fields.
@Test(arguments: [1, 17, 60, 120, 154, 180, 400, 900, 1500, 2331])
func codesOfEverySizeReadBack(length: Int) {
    let text = String(String(repeating: "mphant://Relay.example:8443/?", count: 81).prefix(length))
    let modules = qrModules(of: text)
    #expect(qrText(of: modules) == text, "\(picture(of: modules))")
}

/// The modules as text, to show in a failure.
private func picture(of modules: [[Bool]]) -> String {
    "\(modules.count) rows:\n" + modules.map { $0.map { $0 ? "#" : "." }.joined() }.joined(separator: "\n")
}
