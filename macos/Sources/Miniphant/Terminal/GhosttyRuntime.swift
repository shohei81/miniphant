import AppKit
import GhosttyKit
import MphantFFI

/// The process-wide libghostty app: configuration, the event loop tick, and
/// the C callbacks that route back to surface views.
@MainActor
final class GhosttyRuntime {
    /// Created on first use and kept for the life of the process; `nil` if
    /// libghostty could not start.
    static let shared: GhosttyRuntime? = GhosttyRuntime()

    /// Posted when the app switches between its light and dark appearance.
    static let appearanceDidChange = Notification.Name("GhosttyRuntime.appearance")

    /// Posted when what the configuration says changed: its keys, its
    /// colours, how much of the desktop shows through.
    static let configDidChange = Notification.Name("GhosttyRuntime.config")

    private(set) var app: ghostty_app_t?
    private var config: ghostty_config_t
    /// The terminals' colours as they are now.
    private(set) var colors: TerminalColors
    /// How the user's configuration has the ground of a window.
    private(set) var ground: Ground
    /// Whether the colours are those of the user's own theme.
    private(set) var themed: Bool
    /// Whether the user's theme counts, or Miniphant's own.
    var takesTheme = true {
        didSet { if oldValue != takesTheme { reloadConfig(soft: false) } }
    }

    /// The ground of a window: how opaque it is, from 0 to 1, and whether
    /// the desktop behind it is blurred.
    struct Ground: Equatable {
        var opacity = 1.0
        var blurred = false
    }

    /// The configuration's keys for splits.
    var splitKeys: [DeskBinding] { SplitKeys.all(in: config) }

    private var systemAppearance: NSKeyValueObservation?

    private init?() {
        Self.exportResourcesDirectory()
        guard ghostty_init(0, nil) == GHOSTTY_SUCCESS,
            let loaded = Self.load(theme: true, dark: Self.dark)
        else { return nil }
        let config = loaded.config
        self.config = config
        colors = loaded.colors
        ground = loaded.ground
        themed = loaded.themed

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
        Self.dark ? GHOSTTY_COLOR_SCHEME_DARK : GHOSTTY_COLOR_SCHEME_LIGHT
    }

    private static var dark: Bool {
        NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    }

    /// Blurs what shows through the ground of a window, as Ghostty does.
    func blur(behind window: NSWindow) {
        guard let app else { return }
        ghostty_set_window_background_blur(app, Unmanaged.passUnretained(window).toOpaque())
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
        case GHOSTTY_ACTION_CONFIG_CHANGE:
            // With the half of a `light:…,dark:…` theme that is on now.
            guard themed, target.tag == GHOSTTY_TARGET_APP,
                let config = action.action.config_change.config, let now = Self.colors(of: config),
                now != colors
            else { return true }
            colors = now
            NotificationCenter.default.post(name: Self.configDidChange, object: nil)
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
        guard let fresh = Self.load(theme: takesTheme, dark: Self.dark) else { return }
        // It tells of the colours at once, by the action above.
        let old = config
        config = fresh.config
        colors = fresh.colors
        ground = fresh.ground
        themed = fresh.themed
        ghostty_app_update_config(app, config)
        ghostty_config_free(old)
        NotificationCenter.default.post(name: Self.configDidChange, object: nil)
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
                if !self.themed { self.reloadConfig(soft: false) }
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

    private struct Loaded {
        let config: ghostty_config_t
        let colors: TerminalColors
        let ground: Ground
        let themed: Bool
    }

    /// The user's Ghostty configuration (font, theme, keybinds) with the few
    /// settings that cannot apply inside this window overridden, and with
    /// Miniphant's own colours unless the user chose some and they count.
    private static func load(theme: Bool, dark: Bool) -> Loaded? {
        guard let plain = ghostty_config_new(), let users = ghostty_config_new(),
            let config = ghostty_config_new()
        else { return nil }
        defer {
            ghostty_config_free(plain)
            ghostty_config_free(users)
        }
        ghostty_config_finalize(plain)
        for config in [users, config] {
            ghostty_config_load_default_files(config)
            ghostty_config_load_recursive_files(config)
        }
        ghostty_config_finalize(users)
        let chosen = colors(of: users)
        let themed = theme && chosen != nil && chosen != colors(of: plain)
        let own = ownColors(dark: dark)
        if let overrides = overridesFile(colors: themed ? nil : own) {
            ghostty_config_load_file(config, overrides.path)
        }
        ghostty_config_finalize(config)
        return Loaded(
            config: config, colors: themed ? chosen ?? own : own,
            // How much shows through was chosen for the user's colours.
            ground: theme
                ? Ground(
                    opacity: value("background-opacity", in: users, 1.0) ?? 1,
                    blurred: (value("background-blur", in: users, Int16(0)) ?? 0) != 0)
                : Ground(),
            themed: themed)
    }

    /// A value of the configuration, by its name there and of the C type it
    /// has.
    private static func value<Value: BitwiseCopyable>(
        _ key: String, in config: ghostty_config_t, _ initial: Value
    ) -> Value? {
        var value = initial
        return ghostty_config_get(config, &value, key, UInt(key.utf8.count)) ? value : nil
    }

    private static func colors(of config: ghostty_config_t) -> TerminalColors? {
        func color(_ key: String) -> UInt32? {
            value(key, in: config, ghostty_config_color_s()).map(rgb)
        }
        guard let background = color("background"), let foreground = color("foreground"),
            let palette = value("palette", in: config, ghostty_config_palette_s())
        else { return nil }
        let ansi = withUnsafeBytes(of: palette.colors) { bytes in
            bytes.bindMemory(to: ghostty_config_color_s.self).prefix(16).map(rgb)
        }
        return TerminalColors(
            background: background, foreground: foreground, ansi: ansi,
            cursor: color("cursor-color"), selection: color("selection-background"))
    }

    private static func rgb(_ color: ghostty_config_color_s) -> UInt32 {
        UInt32(color.r) << 16 | UInt32(color.g) << 8 | UInt32(color.b)
    }

    /// libghostty only takes overrides as a file loaded after the user's own.
    private static func overridesFile(colors: TerminalColors?) -> URL? {
        // The window itself has the ground, evenly behind everything, and the
        // room around the characters.
        var lines = [
            "background-opacity = 0", "window-padding-x = 0", "window-padding-y = 0",
            "window-padding-balance = false",
        ]
        if let colors {
            func hex(_ color: UInt32) -> String { String(format: "#%06x", color) }
            lines += [
                "background = \(hex(colors.background))", "foreground = \(hex(colors.foreground))",
            ]
            lines += colors.ansi.enumerated().map { "palette = \($0)=\(hex($1))" }
            if let cursor = colors.cursor { lines.append("cursor-color = \(hex(cursor))") }
            if let selection = colors.selection {
                lines.append("selection-background = \(hex(selection))")
                lines.append("selection-foreground = \(hex(colors.foreground))")
            }
        }
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(HubInstall.appID).ghostty-overrides.conf")
        do {
            try (lines.joined(separator: "\n") + "\n")
                .write(to: url, atomically: true, encoding: .utf8)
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
