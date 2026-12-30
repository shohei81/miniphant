import AppKit
import Carbon.HIToolbox
import GhosttyKit

/// One libghostty surface running a command: the Metal-backed view plus the
/// keyboard, mouse, IME and clipboard plumbing libghostty leaves to its host.
/// The input handling follows Ghostty's own macOS surface view.
final class GhosttySurfaceView: NSView {
    /// Called once when the command's process ends, unless `close()` came
    /// first. The surface may be closed there.
    var onExit: (() -> Void)?
    /// Called when the size of a character, or how many fit, changed.
    var onGrid: (() -> Void)?
    /// Called before a click reaches the program.
    var onMouseDown: (() -> Void)?
    /// Called with a link that was clicked.
    var onLink: ((String) -> Void)?

    /// Without one, as in tests, the view never starts a surface.
    private let runtime: GhosttyRuntime?
    /// For a view of the size it is given.
    private let command: (CGSize) -> String
    /// Freed in `deinit`, which is why it is readable off the main actor.
    private nonisolated(unsafe) var surface: ghostty_surface_t?
    private var exited = false

    private var focused = false
    private var markedText = NSMutableAttributedString()
    /// Non-nil while a key-down is being interpreted; collects the text the
    /// input method commits for it.
    private var keyTextAccumulator: [String]?
    /// Timestamp of a command-key event AppKit is still routing; see
    /// `performKeyEquivalent`.
    private var lastPerformKeyEvent: TimeInterval?
    private var pointer = NSCursor.iBeam
    private var windowObservers: [NSObjectProtocol] = []

    init(runtime: GhosttyRuntime?, command: @escaping (CGSize) -> String) {
        self.runtime = runtime
        self.command = command
        super.init(frame: .zero)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("GhosttySurfaceView is created in code")
    }

    deinit {
        // The surface holds an unretained pointer to this view.
        if let surface { ghostty_surface_free(surface) }
    }

    static func view(from userdata: UnsafeMutableRawPointer) -> GhosttySurfaceView {
        Unmanaged<GhosttySurfaceView>.fromOpaque(userdata).takeUnretainedValue()
    }

    static func owner(of surface: ghostty_surface_t) -> GhosttySurfaceView? {
        ghostty_surface_userdata(surface).map(view(from:))
    }

    /// Ends the command's process and releases the surface.
    func close() {
        onExit = nil
        removeWindowObservers()
        guard let surface else { return }
        self.surface = nil
        ghostty_surface_free(surface)
    }

    // MARK: - Surface lifecycle

    /// The surface starts with the first layout inside a window: it needs the
    /// window's backing scale, and its real size right after creation.
    private func startIfReady() {
        guard surface == nil, !exited, let window, let app = runtime?.app,
            bounds.width > 0, bounds.height > 0
        else { return }

        var config = ghostty_surface_config_new()
        config.platform_tag = GHOSTTY_PLATFORM_MACOS
        config.platform.macos = ghostty_platform_macos_s(
            nsview: Unmanaged.passUnretained(self).toOpaque())
        config.userdata = Unmanaged.passUnretained(self).toOpaque()
        config.scale_factor = window.backingScaleFactor
        // The last output stays on screen until another `mph` draws it anew.
        config.wait_after_command = true
        surface = command(bounds.size).withCString { command in
            config.command = command
            return ghostty_surface_new(app, &config)
        }
        guard let surface else {
            childDidExit()
            return
        }
        updateColorScheme()
        updateDisplay()
        updateOcclusion()
        updateSize()
        ghostty_surface_set_focus(surface, focused)
    }

    func childDidExit() {
        guard !exited else { return }
        exited = true
        // libghostty tells from inside a call on the surface, which must not
        // be freed before that returns.
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated { self?.onExit?() }
        }
    }

    /// Surface-targeted actions from libghostty; `false` means not handled.
    func perform(_ action: ghostty_action_s) -> Bool {
        switch action.tag {
        case GHOSTTY_ACTION_SHOW_CHILD_EXITED:
            childDidExit()
            return true
        case GHOSTTY_ACTION_MOUSE_SHAPE:
            pointer = Self.cursor(for: action.action.mouse_shape)
            window?.invalidateCursorRects(for: self)
            return true
        case GHOSTTY_ACTION_MOUSE_VISIBILITY:
            NSCursor.setHiddenUntilMouseMoves(
                action.action.mouse_visibility == GHOSTTY_MOUSE_HIDDEN)
            return true
        case GHOSTTY_ACTION_OPEN_URL:
            let request = action.action.open_url
            guard let bytes = request.url else { return false }
            let text = String(
                decoding: UnsafeRawBufferPointer(start: bytes, count: Int(request.len)),
                as: UTF8.self)
            // Once libghostty has returned: what comes of it may take this view away.
            DispatchQueue.main.async { [weak self] in
                MainActor.assumeIsolated { self?.onLink?(text) }
            }
            // For whatever link: libghostty would open it itself.
            return true
        case GHOSTTY_ACTION_RING_BELL:
            NSSound.beep()
            return true
        case GHOSTTY_ACTION_CELL_SIZE:
            // Told while the surface is being made or sized, too.
            DispatchQueue.main.async { [weak self] in
                MainActor.assumeIsolated { self?.gridChanged() }
            }
            return true
        default:
            return false
        }
    }

    // MARK: - Geometry and appearance

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        removeWindowObservers()
        updateOcclusion()
        guard let window else { return }
        let center = NotificationCenter.default
        windowObservers = [
            center.addObserver(
                forName: NSWindow.didChangeScreenNotification, object: window, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.updateDisplay() }
            },
            // An occluded surface stops rendering.
            center.addObserver(
                forName: NSWindow.didChangeOcclusionStateNotification, object: window,
                queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.updateOcclusion() }
            },
            center.addObserver(
                forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.updateFocus() }
            },
            center.addObserver(
                forName: NSWindow.didResignKeyNotification, object: window, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.updateFocus() }
            },
            center.addObserver(
                forName: GhosttyRuntime.appearanceDidChange, object: nil, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.updateColorScheme() }
            },
        ]
        startIfReady()
        updateDisplay()
    }

    private func removeWindowObservers() {
        windowObservers.forEach(NotificationCenter.default.removeObserver)
        windowObservers = []
    }

    override func layout() {
        super.layout()
        startIfReady()
        updateSize()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        guard let window, let surface, bounds.width > 0, bounds.height > 0 else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer?.contentsScale = window.backingScaleFactor
        CATransaction.commit()
        let backing = convertToBacking(bounds)
        ghostty_surface_set_content_scale(
            surface, backing.width / bounds.width, backing.height / bounds.height)
        updateSize()
    }

    /// Takes the frame it was just given, at once: what `grid` says next is
    /// of this size.
    func fitNow() {
        startIfReady()
        updateSize()
    }

    private func updateSize() {
        guard let surface, bounds.width > 0, bounds.height > 0 else { return }
        let backing = convertToBacking(bounds)
        ghostty_surface_set_size(surface, UInt32(backing.width), UInt32(backing.height))
        gridChanged()
    }

    /// How the characters lie in the view, in points.
    struct Grid: Equatable {
        var columns = 0
        var rows = 0
        var cell = CGSize.zero
    }

    private(set) var grid = Grid()

    private func gridChanged() {
        guard let surface, let window, bounds.width > 0 else { return }
        let size = ghostty_surface_size(surface)
        guard size.cell_width_px > 0, size.cell_height_px > 0 else { return }
        let scale = window.backingScaleFactor
        let cell = CGSize(
            width: CGFloat(size.cell_width_px) / scale, height: CGFloat(size.cell_height_px) / scale
        )
        let next = Grid(columns: Int(size.columns), rows: Int(size.rows), cell: cell)
        guard next != grid else { return }
        grid = next
        onGrid?()
    }

    /// The terminal's font as it draws it.
    var font: CTFont? {
        guard let surface, grid.cell.width > 0,
            let raw = ghostty_surface_quicklook_font(surface)
        else { return nil }
        let font = Unmanaged<CTFont>.fromOpaque(raw).takeRetainedValue()
        // Its size may count device pixels; the cell says how large it is.
        var glyph = CTFontGetGlyphWithName(font, "zero" as CFString)
        let advance = CTFontGetAdvancesForGlyphs(font, .horizontal, &glyph, nil, 1)
        let scale = window?.backingScaleFactor ?? 1
        let inPixels = abs(advance / scale - grid.cell.width) < abs(advance - grid.cell.width)
        return CTFontCreateCopyWithAttributes(
            font, CTFontGetSize(font) / (inPixels ? scale : 1), nil, nil)
    }

    private func updateDisplay() {
        guard let surface,
            let number = window?.screen?.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")]
                as? NSNumber
        else { return }
        ghostty_surface_set_display_id(surface, number.uint32Value)
    }

    /// Whether any of it is on show where it stands.
    var onShow = true { didSet { if oldValue != onShow { updateOcclusion() } } }

    /// A surface nobody sees, in another tab or a covered window, does not
    /// render; what its program prints is still taken in.
    private func updateOcclusion() {
        guard let surface else { return }
        ghostty_surface_set_occlusion(
            surface, onShow && window?.occlusionState.contains(.visible) == true)
    }

    /// Lets a `light:…,dark:…` theme follow the app's appearance.
    private func updateColorScheme() {
        if let surface, let runtime {
            ghostty_surface_set_color_scheme(surface, runtime.colorScheme)
        }
    }

    // MARK: - Focus

    override var acceptsFirstResponder: Bool { true }

    override func becomeFirstResponder() -> Bool {
        let accepted = super.becomeFirstResponder()
        if accepted { updateFocus(firstResponder: true) }
        return accepted
    }

    override func resignFirstResponder() -> Bool {
        let accepted = super.resignFirstResponder()
        if accepted { updateFocus(firstResponder: false) }
        return accepted
    }

    private func updateFocus(firstResponder: Bool? = nil) {
        let isFirstResponder = firstResponder ?? (window?.firstResponder === self)
        focused = isFirstResponder && window?.isKeyWindow == true
        if let surface { ghostty_surface_set_focus(surface, focused) }
    }

    // MARK: - Keyboard

    /// Sends a key as it is on a Latin layout, without asking the input
    /// method: an agent in Normal mode takes commands, not text.
    func press(latin event: NSEvent) {
        let flags = event.modifierFlags
        let text = LatinKeys.shared.text(
            event.keyCode, shift: flags.contains(.shift), caps: flags.contains(.capsLock))
        sendKey(
            event.isARepeat ? GHOSTTY_ACTION_REPEAT : GHOSTTY_ACTION_PRESS, event: event,
            translationFlags: flags.subtracting(.option), text: text)
    }

    override func keyDown(with event: NSEvent) {
        guard let surface else {
            interpretKeyEvents([event])
            return
        }

        // Settings such as macos-option-as-alt change which modifiers take
        // part in producing text. Only the four main flags are replaced:
        // hidden bits in the event matter for dead keys.
        let translated = Self.flags(
            ghostty_surface_key_translation_mods(surface, Self.mods(event.modifierFlags)))
        var translationFlags = event.modifierFlags
        for flag in [NSEvent.ModifierFlags.shift, .control, .option, .command] {
            if translated.contains(flag) {
                translationFlags.insert(flag)
            } else {
                translationFlags.remove(flag)
            }
        }
        // The original event must be reused when nothing changed, or input
        // methods that track event identity (Korean) break.
        let translationEvent: NSEvent
        if translationFlags == event.modifierFlags {
            translationEvent = event
        } else {
            translationEvent =
                NSEvent.keyEvent(
                    with: event.type,
                    location: event.locationInWindow,
                    modifierFlags: translationFlags,
                    timestamp: event.timestamp,
                    windowNumber: event.windowNumber,
                    context: nil,
                    characters: event.characters(byApplyingModifiers: translationFlags) ?? "",
                    charactersIgnoringModifiers: event.charactersIgnoringModifiers ?? "",
                    isARepeat: event.isARepeat,
                    keyCode: event.keyCode
                ) ?? event
        }

        let action = event.isARepeat ? GHOSTTY_ACTION_REPEAT : GHOSTTY_ACTION_PRESS
        keyTextAccumulator = []
        defer { keyTextAccumulator = nil }
        let hadMarkedText = markedText.length > 0
        // A key that switches the input source must not reach the terminal.
        let inputSourceBefore = hadMarkedText ? nil : Self.inputSourceID()
        lastPerformKeyEvent = nil

        interpretKeyEvents([translationEvent])

        if !hadMarkedText, inputSourceBefore != Self.inputSourceID() { return }
        syncPreedit(clearIfNeeded: hadMarkedText)

        if let committed = keyTextAccumulator, !committed.isEmpty {
            for text in committed {
                sendKey(
                    action, event: event, translationFlags: translationEvent.modifierFlags,
                    text: text)
            }
        } else {
            // A key that only changed or cancelled the composition (backspace
            // in the middle of kana input) must not be encoded as a key press.
            sendKey(
                action, event: event, translationFlags: translationEvent.modifierFlags,
                text: Self.text(of: translationEvent),
                composing: markedText.length > 0 || hadMarkedText)
        }
    }

    override func keyUp(with event: NSEvent) {
        sendKey(GHOSTTY_ACTION_RELEASE, event: event)
    }

    override func flagsChanged(with event: NSEvent) {
        let modifier: UInt32
        switch Int(event.keyCode) {
        case kVK_CapsLock: modifier = GHOSTTY_MODS_CAPS.rawValue
        case kVK_Shift, kVK_RightShift: modifier = GHOSTTY_MODS_SHIFT.rawValue
        case kVK_Control, kVK_RightControl: modifier = GHOSTTY_MODS_CTRL.rawValue
        case kVK_Option, kVK_RightOption: modifier = GHOSTTY_MODS_ALT.rawValue
        case kVK_Command, kVK_RightCommand: modifier = GHOSTTY_MODS_SUPER.rawValue
        default: return
        }
        // Input methods use bare modifiers to drive a composition.
        if hasMarkedText() { return }

        var action = GHOSTTY_ACTION_RELEASE
        if Self.mods(event.modifierFlags).rawValue & modifier != 0 {
            // The flag stays set while the other side's key is still down, so
            // a press is only a press if this side's device bit is set.
            let raw = event.modifierFlags.rawValue
            let sidePressed: Bool
            switch Int(event.keyCode) {
            case kVK_RightShift: sidePressed = raw & UInt(NX_DEVICERSHIFTKEYMASK) != 0
            case kVK_RightControl: sidePressed = raw & UInt(NX_DEVICERCTLKEYMASK) != 0
            case kVK_RightOption: sidePressed = raw & UInt(NX_DEVICERALTKEYMASK) != 0
            case kVK_RightCommand: sidePressed = raw & UInt(NX_DEVICERCMDKEYMASK) != 0
            default: sidePressed = true
            }
            if sidePressed { action = GHOSTTY_ACTION_PRESS }
        }
        sendKey(action, event: event)
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard event.type == .keyDown, focused, let surface else { return false }

        // The app's menu shortcuts win over Ghostty keybinds, which would
        // otherwise swallow them while the terminal has focus.
        if NSApp.mainMenu?.performKeyEquivalent(with: event) == true { return true }

        var key = Self.keyEvent(event, action: GHOSTTY_ACTION_PRESS)
        let isBinding = (event.characters ?? "").withCString { text in
            key.text = text
            return ghostty_surface_key_is_binding(surface, key, nil)
        }
        if isBinding {
            keyDown(with: event)
            return true
        }

        let equivalent: String
        switch event.charactersIgnoringModifiers {
        case "\r":
            // Control-Return would otherwise open the context menu.
            guard event.modifierFlags.contains(.control) else { return false }
            equivalent = "\r"
        case "/":
            // Control-/ makes AppKit beep; terminals expect it as Control-_.
            guard event.modifierFlags.contains(.control),
                event.modifierFlags.isDisjoint(with: [.shift, .command, .option])
            else { return false }
            equivalent = "_"
        default:
            // AppKit sometimes synthesizes events with a zero timestamp.
            if event.timestamp == 0 { return false }
            guard event.modifierFlags.contains(.command) || event.modifierFlags.contains(.control)
            else {
                lastPerformKeyEvent = nil
                return false
            }
            // Some command and control chords never arrive in keyDown. AppKit
            // offers them here twice; the second time nothing else wanted
            // the event, so it is sent to the terminal.
            if let pending = lastPerformKeyEvent {
                lastPerformKeyEvent = nil
                if pending == event.timestamp {
                    equivalent = event.characters ?? ""
                    break
                }
            }
            lastPerformKeyEvent = event.timestamp
            return false
        }

        guard
            let rewritten = NSEvent.keyEvent(
                with: .keyDown,
                location: event.locationInWindow,
                modifierFlags: event.modifierFlags,
                timestamp: event.timestamp,
                windowNumber: event.windowNumber,
                context: nil,
                characters: equivalent,
                charactersIgnoringModifiers: equivalent,
                isARepeat: event.isARepeat,
                keyCode: event.keyCode)
        else { return false }
        keyDown(with: rewritten)
        return true
    }

    override func doCommand(by selector: Selector) {
        // interpretKeyEvents reports unhandled command chords here. If the
        // event is one performKeyEquivalent is tracking, route it again so
        // the second pass encodes it; everything else is already encoded
        // by libghostty from the key event itself.
        if let pending = lastPerformKeyEvent, let current = NSApp.currentEvent,
            pending == current.timestamp
        {
            NSApp.sendEvent(current)
        }
    }

    @discardableResult
    private func sendKey(
        _ action: ghostty_input_action_e,
        event: NSEvent,
        translationFlags: NSEvent.ModifierFlags? = nil,
        text: String? = nil,
        composing: Bool = false
    ) -> Bool {
        guard let surface else { return false }
        var key = Self.keyEvent(
            event, action: action, translationFlags: translationFlags)
        key.composing = composing
        // libghostty encodes control characters itself from the key code.
        if let text, let first = text.utf8.first, first >= 0x20 {
            return text.withCString { text in
                key.text = text
                return ghostty_surface_key(surface, key)
            }
        }
        return ghostty_surface_key(surface, key)
    }

    private static func keyEvent(
        _ event: NSEvent,
        action: ghostty_input_action_e,
        translationFlags: NSEvent.ModifierFlags? = nil
    ) -> ghostty_input_key_s {
        var key = ghostty_input_key_s()
        key.action = action
        key.keycode = UInt32(event.keyCode)
        key.mods = mods(event.modifierFlags)
        // Control and command never contribute to the produced text.
        key.consumed_mods = mods(
            (translationFlags ?? event.modifierFlags).subtracting([.control, .command]))
        if event.type == .keyDown || event.type == .keyUp,
            let scalar =
                (LatinKeys.shared.unshifted(event)
                ?? event.characters(byApplyingModifiers: []))?.unicodeScalars.first
        {
            key.unshifted_codepoint = scalar.value
        }
        return key
    }

    /// The text a key event produces, leaving control characters and
    /// function-key code points for libghostty to encode.
    private static func text(of event: NSEvent) -> String? {
        guard let characters = event.characters else { return nil }
        if characters.count == 1, let scalar = characters.unicodeScalars.first {
            if scalar.value < 0x20 {
                return event.characters(
                    byApplyingModifiers: event.modifierFlags.subtracting(.control))
            }
            if (0xF700...0xF8FF).contains(scalar.value) { return nil }
        }
        return characters
    }

    private static func mods(_ flags: NSEvent.ModifierFlags) -> ghostty_input_mods_e {
        var mods = GHOSTTY_MODS_NONE.rawValue
        if flags.contains(.shift) { mods |= GHOSTTY_MODS_SHIFT.rawValue }
        if flags.contains(.control) { mods |= GHOSTTY_MODS_CTRL.rawValue }
        if flags.contains(.option) { mods |= GHOSTTY_MODS_ALT.rawValue }
        if flags.contains(.command) { mods |= GHOSTTY_MODS_SUPER.rawValue }
        if flags.contains(.capsLock) { mods |= GHOSTTY_MODS_CAPS.rawValue }
        let raw = flags.rawValue
        if raw & UInt(NX_DEVICERSHIFTKEYMASK) != 0 { mods |= GHOSTTY_MODS_SHIFT_RIGHT.rawValue }
        if raw & UInt(NX_DEVICERCTLKEYMASK) != 0 { mods |= GHOSTTY_MODS_CTRL_RIGHT.rawValue }
        if raw & UInt(NX_DEVICERALTKEYMASK) != 0 { mods |= GHOSTTY_MODS_ALT_RIGHT.rawValue }
        if raw & UInt(NX_DEVICERCMDKEYMASK) != 0 { mods |= GHOSTTY_MODS_SUPER_RIGHT.rawValue }
        return ghostty_input_mods_e(mods)
    }

    private static func flags(_ mods: ghostty_input_mods_e) -> NSEvent.ModifierFlags {
        var flags: NSEvent.ModifierFlags = []
        if mods.rawValue & GHOSTTY_MODS_SHIFT.rawValue != 0 { flags.insert(.shift) }
        if mods.rawValue & GHOSTTY_MODS_CTRL.rawValue != 0 { flags.insert(.control) }
        if mods.rawValue & GHOSTTY_MODS_ALT.rawValue != 0 { flags.insert(.option) }
        if mods.rawValue & GHOSTTY_MODS_SUPER.rawValue != 0 { flags.insert(.command) }
        return flags
    }

    private static func inputSourceID() -> String? {
        guard let source = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue(),
            let property = TISGetInputSourceProperty(source, kTISPropertyInputSourceID)
        else { return nil }
        return Unmanaged<CFString>.fromOpaque(property).takeUnretainedValue() as String
    }

    // MARK: - Mouse

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(
            NSTrackingArea(
                rect: bounds,
                options: [.mouseEnteredAndExited, .mouseMoved, .inVisibleRect, .activeAlways],
                owner: self))
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: pointer)
    }

    override func mouseDown(with event: NSEvent) {
        onMouseDown?()
        window?.makeFirstResponder(self)
        mouseButton(GHOSTTY_MOUSE_PRESS, GHOSTTY_MOUSE_LEFT, event)
    }

    override func mouseUp(with event: NSEvent) {
        mouseButton(GHOSTTY_MOUSE_RELEASE, GHOSTTY_MOUSE_LEFT, event)
        if let surface { ghostty_surface_mouse_pressure(surface, 0, 0) }
    }

    override func rightMouseDown(with event: NSEvent) {
        if !mouseButton(GHOSTTY_MOUSE_PRESS, GHOSTTY_MOUSE_RIGHT, event) {
            super.rightMouseDown(with: event)
        }
    }

    override func rightMouseUp(with event: NSEvent) {
        if !mouseButton(GHOSTTY_MOUSE_RELEASE, GHOSTTY_MOUSE_RIGHT, event) {
            super.rightMouseUp(with: event)
        }
    }

    override func otherMouseDown(with event: NSEvent) {
        guard event.buttonNumber == 2 else { return }
        mouseButton(GHOSTTY_MOUSE_PRESS, GHOSTTY_MOUSE_MIDDLE, event)
    }

    override func otherMouseUp(with event: NSEvent) {
        guard event.buttonNumber == 2 else { return }
        mouseButton(GHOSTTY_MOUSE_RELEASE, GHOSTTY_MOUSE_MIDDLE, event)
    }

    override func mouseMoved(with event: NSEvent) { mousePosition(event) }
    override func mouseDragged(with event: NSEvent) { mousePosition(event) }
    override func rightMouseDragged(with event: NSEvent) { mousePosition(event) }
    override func otherMouseDragged(with event: NSEvent) { mousePosition(event) }
    override func mouseEntered(with event: NSEvent) { mousePosition(event) }

    override func mouseExited(with event: NSEvent) {
        // A drag that leaves the view keeps reporting positions; only a plain
        // exit tells libghostty the pointer is gone.
        guard let surface, NSEvent.pressedMouseButtons == 0 else { return }
        ghostty_surface_mouse_pos(surface, -1, -1, Self.mods(event.modifierFlags))
    }

    override func pressureChange(with event: NSEvent) {
        guard let surface else { return }
        ghostty_surface_mouse_pressure(surface, UInt32(event.stage), Double(event.pressure))
    }

    override func scrollWheel(with event: NSEvent) {
        guard let surface else { return }
        var x = event.scrollingDeltaX
        var y = event.scrollingDeltaY
        let precise = event.hasPreciseScrollingDeltas
        if precise {
            // Trackpad deltas feel slow at face value; Ghostty doubles them too.
            x *= 2
            y *= 2
        }
        // Packed as libghostty's ScrollMods: bit 0 precision, bits 1-3 momentum.
        var mods: Int32 = precise ? 1 : 0
        mods |= Int32(Self.momentum(event.momentumPhase).rawValue) << 1
        ghostty_surface_mouse_scroll(surface, x, y, mods)
    }

    @discardableResult
    private func mouseButton(
        _ state: ghostty_input_mouse_state_e,
        _ button: ghostty_input_mouse_button_e,
        _ event: NSEvent
    ) -> Bool {
        guard let surface else { return false }
        return ghostty_surface_mouse_button(surface, state, button, Self.mods(event.modifierFlags))
    }

    private func mousePosition(_ event: NSEvent) {
        guard let surface else { return }
        let point = convert(event.locationInWindow, from: nil)
        // libghostty's origin is the top-left corner.
        ghostty_surface_mouse_pos(
            surface, point.x, bounds.height - point.y, Self.mods(event.modifierFlags))
    }

    private static func momentum(_ phase: NSEvent.Phase) -> ghostty_input_mouse_momentum_e {
        switch phase {
        case .began: GHOSTTY_MOUSE_MOMENTUM_BEGAN
        case .stationary: GHOSTTY_MOUSE_MOMENTUM_STATIONARY
        case .changed: GHOSTTY_MOUSE_MOMENTUM_CHANGED
        case .ended: GHOSTTY_MOUSE_MOMENTUM_ENDED
        case .cancelled: GHOSTTY_MOUSE_MOMENTUM_CANCELLED
        case .mayBegin: GHOSTTY_MOUSE_MOMENTUM_MAY_BEGIN
        default: GHOSTTY_MOUSE_MOMENTUM_NONE
        }
    }

    private static func cursor(for shape: ghostty_action_mouse_shape_e) -> NSCursor {
        switch shape {
        case GHOSTTY_MOUSE_SHAPE_TEXT, GHOSTTY_MOUSE_SHAPE_CELL: .iBeam
        case GHOSTTY_MOUSE_SHAPE_VERTICAL_TEXT: .iBeamCursorForVerticalLayout
        case GHOSTTY_MOUSE_SHAPE_POINTER: .pointingHand
        case GHOSTTY_MOUSE_SHAPE_CROSSHAIR: .crosshair
        case GHOSTTY_MOUSE_SHAPE_GRAB: .openHand
        case GHOSTTY_MOUSE_SHAPE_GRABBING: .closedHand
        case GHOSTTY_MOUSE_SHAPE_NOT_ALLOWED, GHOSTTY_MOUSE_SHAPE_NO_DROP: .operationNotAllowed
        case GHOSTTY_MOUSE_SHAPE_CONTEXT_MENU: .contextualMenu
        case GHOSTTY_MOUSE_SHAPE_COPY: .dragCopy
        case GHOSTTY_MOUSE_SHAPE_ALIAS: .dragLink
        case GHOSTTY_MOUSE_SHAPE_COL_RESIZE, GHOSTTY_MOUSE_SHAPE_EW_RESIZE,
            GHOSTTY_MOUSE_SHAPE_E_RESIZE, GHOSTTY_MOUSE_SHAPE_W_RESIZE:
            .resizeLeftRight
        case GHOSTTY_MOUSE_SHAPE_ROW_RESIZE, GHOSTTY_MOUSE_SHAPE_NS_RESIZE,
            GHOSTTY_MOUSE_SHAPE_N_RESIZE, GHOSTTY_MOUSE_SHAPE_S_RESIZE:
            .resizeUpDown
        default: .arrow
        }
    }

    // MARK: - Clipboard

    @IBAction func copy(_ sender: Any?) { bindingAction("copy_to_clipboard") }
    @IBAction func paste(_ sender: Any?) { bindingAction("paste_from_clipboard") }
    @IBAction override func selectAll(_ sender: Any?) { bindingAction("select_all") }

    /// Performs one of libghostty's keybind actions, by its name there.
    func bindingAction(_ name: String) {
        guard let surface else { return }
        _ = name.withCString { ghostty_surface_binding_action(surface, $0, UInt(name.utf8.count)) }
    }

    func readClipboard(
        requested: [String], list: Bool, state: UnsafeMutableRawPointer?
    ) -> ghostty_clipboard_read_result_e {
        guard let surface else { return GHOSTTY_CLIPBOARD_READ_UNSUPPORTED }
        let text = NSPasteboard.general.string(forType: .string)
        let contents =
            requested.contains(ClipboardContent.plainText)
            ? text.map { [ClipboardContent(mime: ClipboardContent.plainText, data: Data($0.utf8))] }
                ?? []
            : []
        guard !contents.isEmpty || list else { return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE }
        let available = list && text != nil ? [ClipboardContent.plainText] : []
        Self.complete(
            surface, contents: contents, available: available, confirmed: false, state: state)
        return GHOSTTY_CLIPBOARD_READ_STARTED
    }

    /// libghostty asks before handing clipboard contents to the terminal when
    /// the paste looks unsafe or a program requested the clipboard itself.
    func confirmClipboardRead(
        _ contents: [ClipboardContent],
        request: ghostty_clipboard_request_e,
        state: UnsafeMutableRawPointer?
    ) {
        guard let surface else { return }
        guard let window else {
            // Nobody can be asked, and the program waits for an answer.
            ghostty_surface_deny_clipboard_request(surface, state)
            return
        }
        let alert = NSAlert()
        if request == GHOSTTY_CLIPBOARD_REQUEST_PASTE {
            alert.messageText = L10n.now.t(
                "Paste this text into the terminal?", "このテキストをターミナルに貼り付けますか？")
            alert.addButton(withTitle: L10n.now.t("Paste", "貼り付け"))
        } else {
            alert.messageText = L10n.now.t(
                "Let the program in the terminal read the clipboard?",
                "ターミナルのプログラムにクリップボードの読み取りを許可しますか？")
            alert.addButton(withTitle: L10n.now.t("Allow", "許可"))
        }
        alert.informativeText = Self.preview(contents)
        alert.addButton(withTitle: L10n.now.t("Cancel", "キャンセル"))
        nonisolated(unsafe) let state = state
        alert.beginSheetModal(for: window) { [weak self] response in
            // The request belongs to the surface it came from.
            guard let self, self.surface == surface else { return }
            if response == .alertFirstButtonReturn {
                Self.complete(
                    surface, contents: contents, available: [], confirmed: true, state: state)
            } else {
                ghostty_surface_deny_clipboard_request(surface, state)
            }
        }
    }

    func writeClipboard(_ contents: [ClipboardContent], confirm: Bool) {
        guard let text = contents.lazy.compactMap(\.text).first else { return }
        let write = {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        }
        guard confirm else { return write() }
        // Out of sight, nobody can be asked.
        guard let window else { return }
        let alert = NSAlert()
        alert.messageText = L10n.now.t(
            "Let the program in the terminal write to the clipboard?",
            "ターミナルのプログラムにクリップボードへの書き込みを許可しますか？")
        alert.informativeText = Self.preview(contents)
        alert.addButton(withTitle: L10n.now.t("Allow", "許可"))
        alert.addButton(withTitle: L10n.now.t("Cancel", "キャンセル"))
        alert.beginSheetModal(for: window) { response in
            if response == .alertFirstButtonReturn { write() }
        }
    }

    private static func preview(_ contents: [ClipboardContent]) -> String {
        guard let text = contents.lazy.compactMap(\.text).first else {
            return contents.map { "\($0.mime), \($0.data.count) bytes" }.joined(separator: "\n")
        }
        return text.count > 600 ? text.prefix(600) + "…" : text
    }

    private static func complete(
        _ surface: ghostty_surface_t,
        contents: [ClipboardContent],
        available: [String],
        confirmed: Bool,
        state: UnsafeMutableRawPointer?
    ) {
        // The C payload borrows these buffers for the duration of the call.
        let mimes = contents.map { strdup($0.mime) }
        let payloads = contents.map { content -> UnsafeMutablePointer<CChar> in
            let buffer = UnsafeMutablePointer<CChar>.allocate(capacity: max(content.data.count, 1))
            content.data.withUnsafeBytes { bytes in
                UnsafeMutableRawPointer(buffer).copyMemory(
                    from: bytes.baseAddress ?? UnsafeRawPointer(buffer), byteCount: bytes.count)
            }
            return buffer
        }
        let names: [UnsafePointer<CChar>?] = available.map { UnsafePointer(strdup($0)) }
        defer {
            mimes.forEach { free($0) }
            payloads.forEach { $0.deallocate() }
            names.forEach { free(UnsafeMutablePointer(mutating: $0)) }
        }
        let entries = contents.indices.map { index in
            ghostty_clipboard_content_s(
                mime: mimes[index], data: payloads[index], len: contents[index].data.count)
        }
        entries.withUnsafeBufferPointer { entries in
            names.withUnsafeBufferPointer { names in
                var completion = ghostty_clipboard_complete_s(
                    contents: entries.baseAddress,
                    contents_len: entries.count,
                    available: names.baseAddress,
                    available_len: names.count,
                    confirmed: confirmed,
                    remember: false)
                ghostty_surface_complete_clipboard_request(surface, &completion, state)
            }
        }
    }

    // MARK: - Accessibility

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .textArea }
    override func accessibilityLabel() -> String? { L10n.now.t("Terminal", "ターミナル") }

    /// The visible screen, so assistive technology can read the terminal.
    override func accessibilityValue() -> Any? {
        text(in: GHOSTTY_POINT_VIEWPORT)
    }

    /// The lines above the screen, as the program wrote them.
    var scrolledAway: [String] {
        guard let text = text(in: GHOSTTY_POINT_SURFACE), !text.isEmpty else { return [] }
        return Self.lines(text)
    }

    /// The rows of the screen, wherever the user scrolled to.
    var screenRows: [String] {
        (0..<grid.rows).map { row in
            let end = { (column: Int) in
                ghostty_point_s(
                    tag: GHOSTTY_POINT_ACTIVE, coord: GHOSTTY_POINT_COORD_EXACT,
                    x: UInt32(column), y: UInt32(row))
            }
            return Self.lines(text(from: end(0), to: end(grid.columns - 1)) ?? "")[0]
        }
    }

    /// The row of the screen the cursor is in.
    var cursorRow: Int {
        guard let surface, grid.cell.height > 0 else { return 0 }
        var (x, y, width, height) = (0.0, 0.0, 0.0, 0.0)
        // The foot of the cursor's cell.
        ghostty_surface_ime_point(surface, &x, &y, &width, &height)
        let row = Int((CGFloat(y) / grid.cell.height).rounded()) - 1
        return min(max(0, row), max(0, grid.rows - 1))
    }

    private static func lines(_ text: String) -> [String] {
        var lines = text.split(separator: "\n", omittingEmptySubsequences: false).map {
            String($0.replacing(/\s+$/, with: ""))
        }
        if lines.count > 1, lines.last?.isEmpty == true { lines.removeLast() }
        return lines
    }

    private func text(in area: ghostty_point_tag_e) -> String? {
        text(
            from: ghostty_point_s(tag: area, coord: GHOSTTY_POINT_COORD_TOP_LEFT, x: 0, y: 0),
            to: ghostty_point_s(tag: area, coord: GHOSTTY_POINT_COORD_BOTTOM_RIGHT, x: 0, y: 0))
    }

    private func text(from start: ghostty_point_s, to end: ghostty_point_s) -> String? {
        guard let surface else { return nil }
        let selection = ghostty_selection_s(top_left: start, bottom_right: end, rectangle: false)
        var text = ghostty_text_s()
        guard ghostty_surface_read_text(surface, selection, &text) else { return nil }
        defer { ghostty_surface_free_text(surface, &text) }
        guard let bytes = text.text else { return nil }
        return String(
            decoding: UnsafeRawBufferPointer(start: bytes, count: Int(text.text_len)), as: UTF8.self
        )
    }
}

// MARK: - Input methods

extension GhosttySurfaceView: @preconcurrency NSTextInputClient {
    func hasMarkedText() -> Bool {
        markedText.length > 0
    }

    func markedRange() -> NSRange {
        markedText.length > 0
            ? NSRange(location: 0, length: markedText.length)
            : NSRange(location: NSNotFound, length: 0)
    }

    func selectedRange() -> NSRange {
        NSRange(location: NSNotFound, length: 0)
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        switch string {
        case let string as NSAttributedString:
            markedText = NSMutableAttributedString(attributedString: string)
        case let string as String:
            markedText = NSMutableAttributedString(string: string)
        default:
            return
        }
        // Inside keyDown the preedit is synced once the event is interpreted.
        if keyTextAccumulator == nil { syncPreedit() }
    }

    func unmarkText() {
        guard markedText.length > 0 else { return }
        markedText.mutableString.setString("")
        syncPreedit()
    }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] {
        []
    }

    func attributedSubstring(
        forProposedRange range: NSRange, actualRange: NSRangePointer?
    ) -> NSAttributedString? {
        nil
    }

    func characterIndex(for point: NSPoint) -> Int {
        0
    }

    /// Where the input method's candidate window goes: at the cursor.
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let surface, let window else { return .zero }
        var x = 0.0
        var y = 0.0
        var width = 0.0
        var height = 0.0
        ghostty_surface_ime_point(surface, &x, &y, &width, &height)
        // libghostty's origin is the top-left corner.
        let rect = NSRect(x: x, y: bounds.height - y, width: width, height: height)
        return window.convertToScreen(convert(rect, to: nil))
    }

    func insertText(_ string: Any, replacementRange: NSRange) {
        guard NSApp.currentEvent != nil, let surface else { return }
        let text: String
        switch string {
        case let string as NSAttributedString: text = string.string
        case let string as String: text = string
        default: return
        }
        // Committing text ends the composition.
        unmarkText()
        if keyTextAccumulator != nil {
            keyTextAccumulator?.append(text)
            return
        }
        guard !text.isEmpty else { return }
        text.withCString { ghostty_surface_text(surface, $0, UInt(text.utf8.count)) }
    }

    private func syncPreedit(clearIfNeeded: Bool = true) {
        guard let surface else { return }
        if markedText.length > 0 {
            let text = markedText.string
            text.withCString { ghostty_surface_preedit(surface, $0, UInt(text.utf8.count)) }
        } else if clearIfNeeded {
            ghostty_surface_preedit(surface, nil, 0)
        }
    }
}
