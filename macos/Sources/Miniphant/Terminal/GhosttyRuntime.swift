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

    /// Posted when the user's own configuration was read anew: its keys, and
    /// how it has terminals look.
    static let configDidChange = Notification.Name("GhosttyRuntime.config")

    /// Starts with the first thing terminals wear.
    private(set) var app: ghostty_app_t?
    /// The user's configuration as it was read. What terminals wear goes over
    /// a copy, as nothing can be taken out of one again.
    private var read: ghostty_config_t
    /// What terminals have.
    private var config: ghostty_config_t?
    /// How the user's configuration has terminals look, apart from the font,
    /// which it does not tell.
    private(set) var users: DeskTerminalLook

    /// What terminals wear instead of what the user's configuration says.
    struct Wear: Equatable {
        var colors: TerminalColors?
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

    /// The configuration's keys for splits, without those of Ghostty's own that
    /// one of the app's `commands` has.
    func splitKeys(beside commands: [DeskCommand]) -> [DeskBinding] {
        guard let config, let plain = ghostty_config_new() else { return [] }
        ghostty_config_finalize(plain)
        defer { ghostty_config_free(plain) }
        return SplitKeys.wanted(
            SplitKeys.all(in: config), ghosttys: SplitKeys.all(in: plain), beside: commands)
    }

    /// Whether ⌥, the one that is held, is Alt in the user's terminals; `nil`
    /// where the configuration leaves that to the keyboard's layout.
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
        guard ghostty_init(0, nil) == GHOSTTY_SUCCESS, let read = Self.usersConfig(),
            let users = Self.look(of: read)
        else { return nil }
        self.read = read
        self.users = users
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
    /// chosen in the app's settings. A `light:…,dark:…` theme follows it.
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

    /// Re-reads the user's Ghostty configuration, or with `soft` re-applies
    /// the loaded one (libghostty asks for that when the color scheme flips).
    private func reloadConfig(soft: Bool) {
        guard let app else { return }
        if soft {
            ghostty_app_update_config(app, config)
            return
        }
        if let read = Self.usersConfig() {
            ghostty_config_free(self.read)
            self.read = read
            if let users = Self.look(of: read) { self.users = users }
        }
        if let wear { putOn(wear) }
        NotificationCenter.default.post(name: Self.configDidChange, object: nil)
    }

    /// Dresses every terminal, those that run too.
    func put(on wear: Wear) {
        guard wear != self.wear else { return }
        self.wear = wear
        putOn(wear)
    }

    private func putOn(_ wear: Wear) {
        guard let fresh = Self.config(read, in: wear) else { return }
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

    /// The user's Ghostty configuration (font, theme, keybinds) with the few
    /// settings that cannot apply inside this window overridden, and with what
    /// terminals wear instead.
    private static func config(_ read: ghostty_config_t, in wear: Wear) -> ghostty_config_t? {
        guard let config = ghostty_config_clone(read) else { return nil }
        if let overrides = overridesFile(wear) {
            ghostty_config_load_file(config, overrides.path)
        }
        ghostty_config_finalize(config)
        return config
    }

    /// Not finalized: only then can more be loaded over a copy.
    private static func usersConfig() -> ghostty_config_t? {
        guard let config = ghostty_config_new() else { return nil }
        ghostty_config_load_default_files(config)
        ghostty_config_load_recursive_files(config)
        return config
    }

    /// Colours count as the user's when they are not Ghostty's own.
    private static func look(of read: ghostty_config_t) -> DeskTerminalLook? {
        guard let plain = ghostty_config_new(), let users = ghostty_config_clone(read) else {
            return nil
        }
        ghostty_config_finalize(plain)
        ghostty_config_finalize(users)
        defer { ghostty_config_free(plain) }
        let themed = colors(of: users) != colors(of: plain)
        let blur = value("background-blur", in: users, Int16(0)) ?? 0
        let opacity = value("background-opacity", in: users, 1.0)
        let size = value("font-size", in: users, Float(0))
        // Frees the configuration when it is done.
        let halves = ThemeHalves(of: users)
        return DeskTerminalLook(
            light: themed ? halves.light : nil, dark: themed ? halves.dark : nil, opacity: opacity,
            // Below 0 are the kinds of glass of a system this window is not made of.
            blur: blur < 0 ? 20 : UInt32(blur), font: nil, fontSize: size.map(Double.init))
    }

    /// A value of the configuration, by its name there and of the C type it
    /// has.
    private static func value<Value: BitwiseCopyable>(
        _ key: String, in config: ghostty_config_t, _ initial: Value
    ) -> Value? {
        var value = initial
        return ghostty_config_get(config, &value, key, UInt(key.utf8.count)) ? value : nil
    }

    fileprivate static func colors(of config: ghostty_config_t) -> TerminalColors? {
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
            cursor: color("cursor-color"), cursorText: color("cursor-text"),
            selection: color("selection-background"),
            selectionText: color("selection-foreground"))
    }

    private static func rgb(_ color: ghostty_config_color_s) -> UInt32 {
        UInt32(color.r) << 16 | UInt32(color.g) << 8 | UInt32(color.b)
    }

    /// libghostty only takes overrides as a file loaded after the user's own.
    private static func overridesFile(_ wear: Wear) -> URL? {
        // The window itself has the ground, evenly behind everything, and the
        // room around the characters.
        var lines = [
            "background-opacity = 0", "window-padding-x = 0", "window-padding-y = 0",
            "window-padding-balance = false", "background-blur = \(wear.blur)",
        ]
        if let font = wear.font {
            // The first line empties the list, which others would go on.
            lines += ["font-family = \"\"", "font-family = \"\(font)\""]
        }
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
            .appendingPathComponent("\(HubInstall.appID).ghostty-overrides.conf")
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

    /// Points libghostty at themes and terminfo before it starts: the copy in
    /// the app bundle, which matches the embedded engine.
    private static func exportResourcesDirectory() {
        guard let own = Bundle.main.resourceURL?.appending(path: "ghostty") else { return }
        setenv("GHOSTTY_RESOURCES_DIR", own.path, 1)
    }
}

/// Both halves of a `light:…,dark:…` theme, which libghostty only tells an app
/// that changes between the two. This one has no terminals. Takes the
/// configuration over.
private final class ThemeHalves {
    private(set) var light: TerminalColors?
    private(set) var dark: TerminalColors?
    private var told: TerminalColors?
    private let config: ghostty_config_t

    @MainActor
    init(of config: ghostty_config_t) {
        self.config = config
        var runtime = ghostty_runtime_config_s(
            userdata: Unmanaged.passUnretained(self).toOpaque(),
            supports_selection_clipboard: false,
            wakeup_cb: { _ in },
            action_cb: { app, _, action in
                guard let app, let userdata = ghostty_app_userdata(app) else { return false }
                nonisolated(unsafe) let pointer = userdata
                nonisolated(unsafe) let place = app
                nonisolated(unsafe) let action = action
                return MainActor.assumeIsolated {
                    Unmanaged<ThemeHalves>.fromOpaque(pointer).takeUnretainedValue()
                        .perform(action, in: place)
                }
            },
            read_clipboard_cb: { _, _, _, _, _, _ in GHOSTTY_CLIPBOARD_READ_UNSUPPORTED },
            confirm_read_clipboard_cb: { _, _, _, _ in },
            write_clipboard_cb: { _, _, _, _, _ in },
            close_surface_cb: { _, _ in }
        )
        guard let app = ghostty_app_new(&runtime, config) else { return }
        defer { ghostty_app_free(app) }
        // An app begins with the light one, and tells of a change alone.
        ghostty_app_set_color_scheme(app, GHOSTTY_COLOR_SCHEME_DARK)
        dark = told
        ghostty_app_set_color_scheme(app, GHOSTTY_COLOR_SCHEME_LIGHT)
        light = told
    }

    deinit { ghostty_config_free(config) }

    @MainActor
    private func perform(_ action: ghostty_action_s, in app: ghostty_app_t) -> Bool {
        switch action.tag {
        case GHOSTTY_ACTION_RELOAD_CONFIG: ghostty_app_update_config(app, config)
        case GHOSTTY_ACTION_CONFIG_CHANGE:
            told = action.action.config_change.config.flatMap(GhosttyRuntime.colors)
        default: return false
        }
        return true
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
