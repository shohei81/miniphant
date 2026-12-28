import AppKit
import GhosttyKit
import MphantFFI

/// The process-wide libghostty app: configuration, the event loop tick, and
/// the C callbacks that route back to surface views.
@MainActor
final class GhosttyRuntime {
    /// Created on first use and kept for the life of the process; `nil` if
    /// libghostty could not start, and outside an app bundle, where terminals
    /// have nothing to run and libghostty's crash reporter has macOS end tests.
    static let shared: GhosttyRuntime? = HubInstall.bundled.flatMap { _ in GhosttyRuntime() }

    /// Posted when the app switches between its light and dark appearance.
    static let appearanceDidChange = Notification.Name("GhosttyRuntime.appearance")

    /// Starts with the first thing terminals wear.
    private(set) var app: ghostty_app_t?
    /// What terminals have.
    private var config: ghostty_config_t?

    /// What the app's settings have terminals wear. What it does not name is as
    /// libghostty has it by itself.
    struct Wear: Equatable {
        var colors: TerminalColors?
        /// One family, or several with commas between them.
        var font: String?
        var fontSize: Double?
        var blur: UInt32 = 0
        var cursor = DeskCursor.block
        /// `nil` as the program has it.
        var blink: Bool?
        var optionAsAlt = DeskOptionAsAlt.auto
        /// Times what the font has.
        var lineHeight = 1.0
        var features: [String] = []
        /// In lines; `nil` for what fits in the 50 MB libghostty takes.
        var scrollback: UInt32?
    }

    private var wear: Wear?

    /// Whether ⌥, the one that is held, is Alt in terminals; `nil` where the
    /// settings leave that to the keyboard's layout.
    func optionIsAlt(_ flags: NSEvent.ModifierFlags) -> Bool? {
        guard let config,
            let set = Self.value("macos-option-as-alt", in: config, UnsafePointer<CChar>?.none),
            let set
        else { return nil }
        let held = { (side: Int32) in flags.rawValue & UInt(side) != 0 }
        return switch String(cString: set) {
        case "true": true
        case "left": held(NX_DEVICELALTKEYMASK)
        case "right": held(NX_DEVICERALTKEYMASK)
        default: false
        }
    }

    private var systemAppearance: NSKeyValueObservation?

    private init?() {
        Self.exportResourcesDirectory()
        guard ghostty_init(0, nil) == GHOSTTY_SUCCESS else { return nil }
    }

    private func start(with config: ghostty_config_t) {
        // The callbacks find this object through `userdata`, never through
        // `shared`: libghostty may call back while `app` is still being set.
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
        guard let app = ghostty_app_new(&runtime, config) else { return }
        self.app = app
        ghostty_app_set_focus(app, NSApp.isActive)
        observeApplication()
    }

    /// Whether the app is in its dark appearance: the system's, or the one
    /// chosen in the app's settings.
    var colorScheme: ghostty_color_scheme_e {
        Self.dark ? GHOSTTY_COLOR_SCHEME_DARK : GHOSTTY_COLOR_SCHEME_LIGHT
    }

    private static var dark: Bool {
        NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    }

    /// Blurs what shows through the ground of a window, as Ghostty does, by as
    /// much as terminals wear.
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
        default:
            return false
        }
    }

    /// Applies the configuration once more, which libghostty asks for when the
    /// color scheme flips, or without `soft` for a key of its own: there is no
    /// file to read anew.
    private func reloadConfig(soft: Bool) {
        guard let app else { return }
        if soft {
            ghostty_app_update_config(app, config)
        } else if let wear {
            putOn(wear)
        }
    }

    /// Dresses every terminal, those that run too.
    func put(on wear: Wear) {
        guard wear != self.wear else { return }
        self.wear = wear
        putOn(wear)
    }

    private func putOn(_ wear: Wear) {
        guard let fresh = Self.config(in: wear) else { return }
        let old = config
        config = fresh
        if let app { ghostty_app_update_config(app, fresh) } else { start(with: fresh) }
        if let old { ghostty_config_free(old) }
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

    /// What libghostty has by itself, and over it what terminals wear. No file of
    /// a Ghostty on this Mac is read.
    static func config(in wear: Wear) -> ghostty_config_t? {
        guard let config = ghostty_config_new() else { return nil }
        if let worn = file(of: wear) { ghostty_config_load_file(config, worn.path) }
        ghostty_config_finalize(config)
        return config
    }

    /// A value of the configuration, by its name there and of the C type it
    /// has.
    static func value<Value: BitwiseCopyable>(
        _ key: String, in config: ghostty_config_t, _ initial: Value
    ) -> Value? {
        var value = initial
        return ghostty_config_get(config, &value, key, UInt(key.utf8.count)) ? value : nil
    }

    /// libghostty takes settings only from a file.
    private static func file(of wear: Wear) -> URL? {
        // The window itself has the ground, evenly behind everything, and the
        // room around the characters.
        var lines = [
            "background-opacity = 0", "window-padding-x = 0", "window-padding-y = 0",
            "window-padding-balance = false", "background-blur = \(wear.blur)",
        ]
        lines += Look.families(wear.font).map { "font-family = \"\($0)\"" }
        if let size = wear.fontSize { lines.append("font-size = \(size)") }
        lines += terminal(wear)
        if let colors = wear.colors {
            func hex(_ color: UInt32) -> String { String(format: "#%06x", color) }
            lines += [
                "background = \(hex(colors.background))", "foreground = \(hex(colors.foreground))",
            ]
            lines += colors.ansi.enumerated().map { "palette = \($0)=\(hex($1))" }
            if let cursor = colors.cursor { lines.append("cursor-color = \(hex(cursor))") }
            if let text = colors.cursorText { lines.append("cursor-text = \(hex(text))") }
            if let selection = colors.selection {
                let text = colors.selectionText ?? colors.foreground
                lines.append("selection-background = \(hex(selection))")
                lines.append("selection-foreground = \(hex(text))")
            }
        }
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(HubInstall.appID).terminals.conf")
        do {
            try (lines.joined(separator: "\n") + "\n")
                .write(to: url, atomically: true, encoding: .utf8)
            return url
        } catch {
            return nil
        }
    }

    /// What the settings have of terminals beside colours and font, where it is
    /// another than libghostty has by itself.
    private static func terminal(_ wear: Wear) -> [String] {
        var lines = wear.features.map { "font-feature = \($0)" }
        switch wear.cursor {
        case .block: break
        case .bar: lines.append("cursor-style = bar")
        case .underline: lines.append("cursor-style = underline")
        }
        if let blink = wear.blink { lines.append("cursor-style-blink = \(blink)") }
        switch wear.optionAsAlt {
        case .auto: break
        case .left: lines.append("macos-option-as-alt = left")
        case .right: lines.append("macos-option-as-alt = right")
        case .both: lines.append("macos-option-as-alt = true")
        case .off: lines.append("macos-option-as-alt = false")
        }
        if wear.lineHeight != 1 {
            let more = ((wear.lineHeight - 1) * 100).rounded()
            lines.append("adjust-cell-height = \(Int(more))%")
        }
        if let kept = wear.scrollback {
            lines += ["scrollback-limit-lines = \(kept)", "scrollback-limit-bytes = unlimited"]
        }
        return lines
    }

    /// Points libghostty at terminfo before it starts: the copy in the app
    /// bundle, which matches the embedded engine.
    private static func exportResourcesDirectory() {
        guard let own = Bundle.main.resourceURL?.appending(path: "ghostty") else { return }
        setenv("GHOSTTY_RESOURCES_DIR", own.path, 1)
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
