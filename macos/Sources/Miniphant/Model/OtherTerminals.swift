import AppKit
import MphantFFI

/// What the user has set in other terminals. It is read when they ask for it,
/// never by itself, and not on the main thread.
enum OtherTerminals {
    static func find() async -> DeskImports {
        let (places, mac) = await (places, ThisMac())
        return await Task.detached { deskFindImports(places: places, mac: mac) }.value
    }

    static func open(_ file: String) async -> DeskImports {
        let (places, mac) = await (places, ThisMac())
        let path = (file as NSString).expandingTildeInPath
        return await Task.detached {
            deskOpenImport(path: path, places: places, mac: mac)
        }.value
    }

    /// What Ghostty is set to: a few small files, read at once.
    @MainActor static func ghostty() -> DeskImports {
        deskGhosttyImport(places: places, mac: ThisMac())
    }

    @MainActor static var places: DeskPlaces {
        let environment = ProcessInfo.processInfo.environment
        let home = NSHomeDirectory()
        func folder(_ name: String, _ usual: String) -> String {
            environment[name].flatMap { $0.hasPrefix("/") ? $0 : nil } ?? "\(home)/\(usual)"
        }
        let ghostty = NSWorkspace.shared.urlForApplication(
            withBundleIdentifier: "com.mitchellh.ghostty")
        let resources = [
            ghostty?.appending(path: "Contents/Resources"), Bundle.main.resourceURL,
        ]
        return DeskPlaces(
            home: home, config: folder("XDG_CONFIG_HOME", ".config"),
            data: folder("XDG_DATA_HOME", ".local/share"), shared: [],
            themes: resources.compactMap { $0?.appending(path: "ghostty/themes").path },
            mac: true)
    }

    private final class ThisMac: FontsAndKeys {
        private let layout = KeyLayout.current()

        @MainActor init() {}

        func family(font: String) -> String? { NSFont(name: font, size: 12)?.familyName }
        func shifted(key: String) -> String? { layout?.shifted(key) }
    }
}
