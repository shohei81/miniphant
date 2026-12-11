import AppKit
import GhosttyKit

/// The process-wide libghostty app: configuration, the event loop tick, and
/// the C callbacks that route back to surface views.
@MainActor
final class GhosttyRuntime {
    /// Created on first use and kept for the life of the process; `nil` if
    /// libghostty could not start.
    static let shared: GhosttyRuntime? = GhosttyRuntime()

    /// Posted when the app switches between its light and dark appearance.
    static let appearanceDidChange = Notification.Name("GhosttyRuntime.appearance")

    private(set) var app: ghostty_app_t?
    private var config: ghostty_config_t
    /// The configuration's keys for panes, looked up again when it is re-read.
    private(set) lazy var paneKeys = PaneKey.keys(in: config)

    /// How much of its brightness a terminal that is not focused keeps.
    var unfocusedSplitOpacity: Double {
        var opacity = 0.7
        let key = "unfocused-split-opacity"
        _ = ghostty_config_get(config, &opacity, key, UInt(key.utf8.count))
        return opacity
    }

    /// What a terminal that is not focused is dimmed towards: the
    /// configuration's `unfocused-split-fill`, else its background.
    var unfocusedSplitFill: (red: Double, green: Double, blue: Double) {
        var color = ghostty_config_color_s()
        let key = "unfocused-split-fill"
        if !ghostty_config_get(config, &color, key, UInt(key.utf8.count)) {
            let background = "background"
            _ = ghostty_config_get(config, &color, background, UInt(background.utf8.count))
        }
        return (Double(color.r) / 255, Double(color.g) / 255, Double(color.b) / 255)
    }
    private var systemAppearance: NSKeyValueObservation?

    private init?() {
        Self.exportResourcesDirectory()
        guard ghostty_init(0, nil) == GHOSTTY_SUCCESS, let config = Self.loadConfig() else {
            return nil
        }
        self.config = config

        // The callbacks find this object through `userdata`, never through
        // `shared`: libghostty may call back while `shared` is still being set.
        var runtime = ghostty_runtime_config_s(
            userdata: Unmanaged.passUnretained(self).toOpaque(),
            supports_selection_clipboard: false,
            wakeup_cb: wakeupCallback,
            action_cb: actionCallback,
            read_clipboard_cb: readClipboardCallback,
            confirm_read_clipboard_cb: confirmReadClipboardCallback,
            write_clipboard_cb: writeClipboardCallback,
            close_surface_cb: closeSurfaceCallback
        )
        guard let app = ghostty_app_new(&runtime, config) else {
            ghostty_config_free(config)
            return nil
        }
        self.app = app
        ghostty_app_set_focus(app, NSApp.isActive)
        observeApplication()
    }

    /// Whether the app is in its dark appearance: the system's, or the one
    /// chosen in the app's settings. A `light:…,dark:…` theme follows it.
    var colorScheme: ghostty_color_scheme_e {
        let dark = NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        return dark ? GHOSTTY_COLOR_SCHEME_DARK : GHOSTTY_COLOR_SCHEME_LIGHT
    }

    func tick() {
        guard let app else { return }
        ghostty_app_tick(app)
    }

    /// Handles an action libghostty asks the host to perform. Returning
    /// `false` lets a `performable:` keybind fall through to the terminal.
    func perform(_ action: ghostty_action_s, target: ghostty_target_s) -> Bool {
        if target.tag == GHOSTTY_TARGET_SURFACE,
            let surface = target.target.surface,
            let view = GhosttySurfaceView.owner(of: surface),
            view.perform(action)
        {
            return true
        }
        switch action.tag {
        case GHOSTTY_ACTION_RELOAD_CONFIG:
            reloadConfig(soft: action.action.reload_config.soft)
            return true
        default:
            return false
        }
    }

    /// Re-reads the user's Ghostty configuration, or with `soft` re-applies
    /// the loaded one (libghostty asks for that when the color scheme flips).
    private func reloadConfig(soft: Bool) {
        guard let app else { return }
        if soft {
            ghostty_app_update_config(app, config)
            return
        }
        guard let fresh = Self.loadConfig() else { return }
        ghostty_app_update_config(app, fresh)
        ghostty_config_free(config)
        config = fresh
        paneKeys = PaneKey.keys(in: fresh)
    }

    /// The runtime lives as long as the process, so these stay registered.
    private func observeApplication() {
        observe(NSApplication.didBecomeActiveNotification) { ghostty_app_set_focus($0, true) }
        observe(NSApplication.didResignActiveNotification) { ghostty_app_set_focus($0, false) }
        // Key translation depends on the layout, e.g. after switching input sources.
        observe(NSTextInputContext.keyboardSelectionDidChangeNotification) {
            ghostty_app_keyboard_changed($0)
        }
        ghostty_app_set_color_scheme(app, colorScheme)
        systemAppearance = NSApp.observe(\.effectiveAppearance) { [weak self] _, _ in
            MainActor.assumeIsolated {
                guard let self, let app = self.app else { return }
                ghostty_app_set_color_scheme(app, self.colorScheme)
                NotificationCenter.default.post(name: Self.appearanceDidChange, object: nil)
            }
        }
    }

    private func observe(
        _ name: Notification.Name, _ body: @escaping @MainActor @Sendable (ghostty_app_t) -> Void
    ) {
        _ = NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
            [weak self] _ in
            MainActor.assumeIsolated {
                if let app = self?.app { body(app) }
            }
        }
    }

    /// The user's Ghostty configuration (font, theme, keybinds) with the few
    /// settings that cannot apply to a pane inside this window overridden.
    private static func loadConfig() -> ghostty_config_t? {
        guard let config = ghostty_config_new() else { return nil }
        ghostty_config_load_default_files(config)
        ghostty_config_load_recursive_files(config)
        if let overrides = overridesFile() {
            ghostty_config_load_file(config, overrides.path)
        }
        ghostty_config_finalize(config)
        return config
    }

    /// libghostty only takes overrides as a file loaded after the user's own.
    private static func overridesFile() -> URL? {
        // The window is opaque, so a translucent terminal would have nothing
        // of the desktop to show and would only wash out its theme.
        let overrides = "background-opacity = 1\n"
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("dev.miniphant.app.ghostty-overrides.conf")
        do {
            try overrides.write(to: url, atomically: true, encoding: .utf8)
            return url
        } catch {
            return nil
        }
    }

    /// Points libghostty at themes and terminfo before it starts: the copy in
    /// the app bundle, which matches the embedded engine, or an installed
    /// Ghostty when running outside a bundle.
    private static func exportResourcesDirectory() {
        let candidates = [
            Bundle.main.resourceURL?.appendingPathComponent("ghostty"),
            URL(fileURLWithPath: "/Applications/Ghostty.app/Contents/Resources/ghostty"),
        ]
        for case let candidate? in candidates {
            let themes = candidate.appendingPathComponent("themes").path
            if FileManager.default.fileExists(atPath: themes) {
                setenv("GHOSTTY_RESOURCES_DIR", candidate.path, 1)
                return
            }
        }
    }
}

// MARK: - C callbacks

private func runtime(from userdata: UnsafeMutableRawPointer) -> GhosttyRuntime {
    Unmanaged<GhosttyRuntime>.fromOpaque(userdata).takeUnretainedValue()
}

/// Called from any thread when libghostty has work for the main thread.
private func wakeupCallback(_ userdata: UnsafeMutableRawPointer?) {
    guard let userdata else { return }
    nonisolated(unsafe) let pointer = userdata
    DispatchQueue.main.async {
        MainActor.assumeIsolated { runtime(from: pointer).tick() }
    }
}

/// Called on the main thread, from inside a tick or an input call.
private func actionCallback(
    _ app: ghostty_app_t?, _ target: ghostty_target_s, _ action: ghostty_action_s
) -> Bool {
    guard let app, let userdata = ghostty_app_userdata(app) else { return false }
    nonisolated(unsafe) let pointer = userdata
    return MainActor.assumeIsolated {
        runtime(from: pointer).perform(action, target: target)
    }
}

private func readClipboardCallback(
    _ userdata: UnsafeMutableRawPointer?,
    _ location: ghostty_clipboard_e,
    _ state: UnsafeMutableRawPointer?,
    _ mimes: UnsafePointer<UnsafePointer<CChar>?>?,
    _ mimeCount: Int,
    _ list: Bool
) -> ghostty_clipboard_read_result_e {
    guard let userdata, location == GHOSTTY_CLIPBOARD_STANDARD else {
        return GHOSTTY_CLIPBOARD_READ_UNSUPPORTED
    }
    let requested = (0..<mimeCount).compactMap { index in
        mimes?[index].map { String(cString: $0) }
    }
    nonisolated(unsafe) let pointer = userdata
    nonisolated(unsafe) let state = state
    return MainActor.assumeIsolated {
        GhosttySurfaceView.view(from: pointer)
            .readClipboard(requested: requested, list: list, state: state)
    }
}

private func confirmReadClipboardCallback(
    _ userdata: UnsafeMutableRawPointer?,
    _ confirm: UnsafePointer<ghostty_clipboard_confirm_s>?,
    _ state: UnsafeMutableRawPointer?,
    _ request: ghostty_clipboard_request_e
) {
    guard let userdata, let confirm else { return }
    // The payload is only valid during the callback.
    let contents = ClipboardContent.copy(
        confirm.pointee.contents, count: confirm.pointee.contents_len)
    nonisolated(unsafe) let pointer = userdata
    nonisolated(unsafe) let state = state
    MainActor.assumeIsolated {
        GhosttySurfaceView.view(from: pointer)
            .confirmClipboardRead(contents, request: request, state: state)
    }
}

private func writeClipboardCallback(
    _ userdata: UnsafeMutableRawPointer?,
    _ location: ghostty_clipboard_e,
    _ contents: UnsafePointer<ghostty_clipboard_content_s>?,
    _ count: Int,
    _ confirm: Bool
) {
    guard let userdata, location == GHOSTTY_CLIPBOARD_STANDARD else { return }
    let contents = ClipboardContent.copy(contents, count: count)
    nonisolated(unsafe) let pointer = userdata
    MainActor.assumeIsolated {
        GhosttySurfaceView.view(from: pointer).writeClipboard(contents, confirm: confirm)
    }
}

private func closeSurfaceCallback(_ userdata: UnsafeMutableRawPointer?, _ processAlive: Bool) {
    guard let userdata else { return }
    nonisolated(unsafe) let pointer = userdata
    MainActor.assumeIsolated {
        GhosttySurfaceView.view(from: pointer).childDidExit()
    }
}

/// One clipboard representation, copied out of libghostty's memory.
struct ClipboardContent {
    static let plainText = "text/plain"

    let mime: String
    let data: Data

    var text: String? {
        mime.hasPrefix(Self.plainText) ? String(data: data, encoding: .utf8) : nil
    }

    static func copy(
        _ contents: UnsafePointer<ghostty_clipboard_content_s>?, count: Int
    ) -> [ClipboardContent] {
        guard let contents else { return [] }
        return (0..<count).compactMap { index in
            let entry = contents[index]
            guard let mime = entry.mime else { return nil }
            let data = entry.data.map { Data(bytes: $0, count: entry.len) } ?? Data()
            return ClipboardContent(mime: String(cString: mime), data: data)
        }
    }
}
