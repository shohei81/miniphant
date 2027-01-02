import AppKit
import HubSession
import LayoutRules
import MphantFFI
import Observation
import PageRules

/// How the window is worked: hands every key to the desk, keeps what the
/// desk says is on show, and carries out what it asks for, on the hubs, in
/// the terminals and on this Mac.
@MainActor
@Observable
final class DeskModel {
    private(set) var shown: DeskShown
    /// Counts up whenever the lines of a text may read differently.
    private(set) var revision = 0
    /// Counts the steps that were read. One that is open changes by nothing else.
    private var stepsRead = 0
    /// Counts what was heard of the user's devices: what the desk offers for
    /// them changes by it.
    private var circleHeard = 0
    private(set) var commands: [DeskCommand]
    private(set) var options: DeskOptions
    /// The settings the configuration file has, as the desk tells them.
    private(set) var settings: DeskSettings
    /// What another terminal has, to choose from.
    private(set) var importSheet: DeskImportSheet?
    /// The row of the first start that leads to an import.
    private(set) var importOffer: DeskImportOffer?
    /// Where the last import came from that can be taken back.
    private(set) var importToUndo: String?
    /// The latest place each conversation was asked to go to.
    private(set) var moves: [UInt32: ConversationMove] = [:]

    /// The message or step a window was sent to, until its conversation is there.
    @ObservationIgnored private var arrivals: [UInt32: UInt64] = [:]

    /// Where the card that asks was asked to scroll last: that of a window, or
    /// the one in the middle.
    private(set) var cardMove: CardMove?

    struct CardMove: Equatable {
        let window: UInt32?
        let by: DeskScroll
        let count: Int
    }

    struct ConversationMove: Equatable {
        enum Goal: Equatable {
            case by(DeskScroll)
            case reveal(UInt64)
        }
        var goal: Goal
        var count: Int
    }

    let config = ConfigFile()
    /// The user's own themes, as the desk has them.
    @ObservationIgnored private var themes: [DeskThemeFile] = []

    @ObservationIgnored private let desk: Desk
    @ObservationIgnored private unowned let app: AppModel
    /// The live terminals, by the window that shows them. Observed, as a
    /// window draws the one it finds here.
    private var terminals: [TerminalKey: SessionTerminal] = [:]
    /// The web views of the pages, by the numbers the desk gives them.
    private(set) var pages: [UInt64: PageWeb] = [:]
    /// Sessions started here that their machine has not listed yet.
    private var arriving: Set<SessionRef> = []
    /// The windows that sessions are on their way to, and from which machine.
    @ObservationIgnored private var starts: [UInt32: HubSession] = [:]
    @ObservationIgnored private var followed: Set<SessionRef> = []
    @ObservationIgnored private var machines: [DeskMachine] = []
    @ObservationIgnored private var connected: Set<UUID> = []
    /// The conversations on show, as the desk has them.
    @ObservationIgnored private var handed: [SessionRef: [DeskBlock]] = [:]
    @ObservationIgnored private var saved = ""
    @ObservationIgnored private var saving: Task<Void, Never>?
    @ObservationIgnored private var tabsRoom = 0
    @ObservationIgnored private var area = CGSize.zero
    /// Where the windows' area begins in the app's window.
    @ObservationIgnored var corner = CGPoint.zero
    /// How large a character of the terminals is, as they last drew it.
    @ObservationIgnored private var cell: CGSize?

    // The keyboard.
    @ObservationIgnored private var monitor: Any?
    @ObservationIgnored private var events: [(number: UInt64, event: NSEvent)] = []
    @ObservationIgnored private var lastEvent: UInt64 = 0
    /// Key presses to be taken as if they came now.
    @ObservationIgnored private var retyped: [NSEvent] = []
    /// `<C-w>` was typed in the terminal that sets an agent up.
    @ObservationIgnored private var leaving = false
    /// Keys whose press stayed here, so their release does too.
    @ObservationIgnored private var keptDown: Set<UInt16> = []
    @ObservationIgnored private var wait: Task<Void, Never>?
    /// Holds the keyboard while neither a terminal nor a field does.
    @ObservationIgnored let keyboard = KeyboardHolder()
    /// What the pointer selected last.
    @ObservationIgnored private var pointed = ""

    private struct TerminalKey: Hashable {
        let window: UInt32
        let session: SessionRef
    }

    private static let layoutKey = "desk"
    /// What the app wore of Ghostty's configuration before it had a look of its
    /// own is written down.
    private static let ownLookKey = "ownLook"
    private static let cellKey = "terminalCell"

    init(app: AppModel) {
        self.app = app
        saved = UserDefaults.standard.string(forKey: Self.layoutKey) ?? ""
        if let size = UserDefaults.standard.array(forKey: Self.cellKey) as? [Double],
            size.count == 2, size.allSatisfy({ $0 > 0 })
        {
            cell = CGSize(width: size[0], height: size[1])
        }
        desk = Desk(saved: saved.isEmpty ? nil : saved)
        desk.setSymbols(mac: true)
        shown = desk.shown()
        commands = desk.commands()
        options = desk.options()
        settings = desk.settings()
        // Before anything is drawn, so that it is in the user's colours at once.
        desk.setJapanese(japanese: app.language.resolved == .ja)
        configure(config.read())
        for case .writeConfig(let text) in desk.firstStart().effects {
            try? config.write(text)
        }
        useConfig()
        adopt()
        app.agents.onOptions = { [weak self] id, options in
            self?.desk.setStartOptions(machine: id.uuidString, options: options)
            self?.refresh()
        }
        app.agents.cell = { [weak self] in self?.cell }
    }

    @ObservationIgnored private lazy var connector = Connector(app: app, desk: desk) {
        [weak self] response in
        if let response { self?.carryOut(response) } else { self?.refresh() }
    }

    /// Once the window is up: the configuration, and from here on every key.
    func start() {
        guard monitor == nil else { return }
        keyboard.desk = self
        setLanguage()
        NotificationCenter.default.addObserver(
            forName: GhosttyRuntime.appearanceDidChange, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.dress()
                self?.terminals.values.forEach { $0.setDark(Self.dark) }
            }
        }
        config.onChange = { [weak self] text in
            self?.configure(text)
            self?.refresh()
        }
        config.watch()
        monitor = NSEvent.addLocalMonitorForEvents(
            matching: [.keyDown, .keyUp, .otherMouseDown, .otherMouseUp, .swipe]
        ) { [weak self] event in
            nonisolated(unsafe) let event = event
            let kept = MainActor.assumeIsolated {
                guard let self else { return false }
                return [.keyDown, .keyUp].contains(event.type)
                    ? self.keeps(event) : self.jumps(event)
            }
            return kept ? nil : event
        }
        machinesChanged()
        app.tellCircle()
        refresh()
    }

    func setLanguage() {
        desk.setJapanese(japanese: app.language.resolved == .ja)
        commands = desk.commands()
        settings = desk.settings()
        refresh()
    }

    // MARK: - Settings and look

    private func configure(_ text: String) {
        desk.setConfigFile(path: config.url.path)
        if config.themes != themes {
            themes = config.themes
            _ = desk.setThemes(files: themes)
        }
        _ = desk.configure(toml: text)
        useConfig()
    }

    /// Puts on what the desk says of the configuration now.
    private func useConfig() {
        optionsChanged()
        commands = desk.commands()
        settings = desk.settings()
        importsChanged()
    }

    private func optionsChanged() {
        options = desk.options()
        let theme: ThemeChoice =
            switch options.theme {
            case .system: .system
            case .light: .light
            case .dark: .dark
            }
        theme.apply()
        dress()
    }

    /// Gives the window and its terminals the look the settings make.
    private func dress() {
        desk.setUsualFont(family: Look.shared.terminalFont, size: 13)
        let look = desk.look(dark: Self.dark)
        Look.shared.show(look)
        GhosttyRuntime.shared?.put(
            on: .init(
                colors: look.colors, font: options.font, fontSize: options.fontSize,
                blur: look.blur, cursor: options.cursor, blink: options.cursorBlink,
                optionAsAlt: options.optionAsAlt, lineHeight: options.lineHeight,
                features: options.fontFeatures, scrollback: options.scrollback))
    }

    /// Writes one setting into the configuration file.
    func set(_ key: String, _ value: DeskSettingValue) {
        change { $0.setSetting(key: key, value: value) }
    }

    func resetSetting(_ key: String) { change { $0.resetSetting(key: key) } }

    private func change(_ change: (Desk) -> DeskResponse) {
        // It may have been changed since the last look at it.
        configure(config.read())
        let response = change(desk)
        useConfig()
        carryOut(response)
    }

    // MARK: - Another terminal's look

    /// Once, where the app was used before it had a look of its own: writes down
    /// what it wore of Ghostty's configuration until then.
    private func adopt() {
        let defaults = UserDefaults.standard
        guard !defaults.bool(forKey: Self.ownLookKey) else { return }
        if !saved.isEmpty {
            guard let response = desk.adopt(ghostty: OtherTerminals.ghostty()) else { return }
            for effect in response.effects {
                switch effect {
                case .writeTheme(let theme): try? config.write(theme)
                case .writeConfig(let text):
                    // What cannot be written counts for now, and is tried again.
                    guard (try? config.write(text)) != nil else { return useConfig() }
                    useConfig()
                default: break
                }
            }
            shown = desk.shown()
        }
        defaults.set(true, forKey: Self.ownLookKey)
    }

    private func importsChanged() {
        importSheet = desk.importSheet()
        importOffer = desk.importOffer()
        importToUndo = desk.importToUndo()
    }

    /// Looks for what other terminals are set to.
    func findImports() {
        Task {
            carryOut(desk.setImports(imports: await OtherTerminals.find()))
            importsChanged()
        }
    }

    private func readImport(_ file: String) {
        Task {
            carryOut(desk.offerImport(file: file, import: await OtherTerminals.open(file)))
            importsChanged()
        }
    }

    private func chooseImport() {
        guard let window = MiniphantApp.window else { return }
        let lang = app.language.resolved
        let panel = NSOpenPanel()
        panel.message = lang.t(
            "Choose a theme, or the configuration of a terminal", "テーマか、ターミナルの設定ファイルを選択")
        panel.prompt = lang.t("Choose", "選択")
        panel.showsHiddenFiles = true
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let url = panel.url else { return }
            self?.readImport((url.path as NSString).abbreviatingWithTildeInPath)
        }
    }

    func turnImport(_ part: String, _ on: Bool) {
        desk.turnImport(id: part, on: on)
        importsChanged()
    }

    func takeImport() {
        change { $0.takeImport() }
        app.settings = nil
    }

    func leaveImport() {
        guard importSheet != nil else { return }
        desk.leaveImport()
        importsChanged()
    }

    func takeImportBack() { change { $0.takeImportBack() } }

    func takeImportOffer() { carryOut(desk.takeImportOffer()) }

    /// Shows how a setting would be, until it is set or, with `nil`, is as it
    /// was again.
    func preview(_ key: String, _ value: DeskSettingValue?) {
        if let value { desk.previewSetting(key: key, value: value) } else { desk.endPreview() }
        optionsChanged()
        refresh()
    }

    static var dark: Bool {
        // Asked for before `NSApp` is set, too.
        NSApplication.shared.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    }

    // MARK: - What the app knows

    /// The machines, their sessions or how they are reached changed.
    func machinesChanged() {
        let asked = connector.machinesChanged()
        let now = app.machines.map(machine)
        if now != machines {
            machines = now
            carryOut(desk.setMachines(machines: now))
        } else if asked {
            refresh()
        }
        if !arriving.isEmpty {
            arriving = arriving.filter {
                app.machine(id: $0.machine).map { $0.state == .connected } == true
                    && app.machine(id: $0.machine)?.session(id: $0.session) == nil
            }
        }
        // The desk forgets a session with its end, so its conversation goes
        // in anew when it is there again.
        handed = handed.filter {
            app.machine(id: $0.key.machine)?.session(id: $0.key.main) != nil
        }
        let reached = Set(app.machines.filter { $0.state == .connected }.map(\.id))
        for id in reached.subtracting(connected) {
            app.machine(id: id).map(app.agents.load)
        }
        connected = reached
    }

    /// What was attached over a machine's connection is gone with it.
    func machineReset(_ id: UUID) {
        for key in terminals.keys where key.session.machine == id {
            terminals.removeValue(forKey: key)?.close()
        }
        followed = followed.filter { $0.machine != id }
        connected.remove(id)
        refresh()
    }

    private func machine(_ machine: HubSession) -> DeskMachine {
        DeskMachine(
            id: machine.id.uuidString, name: machine.name,
            // Its sessions come a moment after the connection; before that
            // it would look as if all of them had ended.
            connected: machine.state == .connected && machine.knowsSessions,
            protocol: machine.hubProtocol,
            control: machine.control, here: app.isThisMac(machine),
            hasPhone: machine.devices.map { $0.contains { $0.kind != .computer } },
            sessions: machine.sessions.map { session in
                DeskSession(
                    id: session.id, agent: session.agent, name: session.name,
                    title: session.title, cwd: session.cwd, branch: session.branch,
                    status: session.status, chat: session.chat, changes: session.changes,
                    activeAt: session.activeAt, subagents: session.subagents,
                    conversation: session.conversation, model: session.model,
                    effort: session.effort, pinned: session.pinned,
                    worktree: session.worktree, program: session.program,
                    context: session.context)
            }, machineId: machine.machineId,
            needs: app.needs(of: machine, in: app.language.resolved))
    }

    /// The conversation of a session as its window shows it. Of a long one only
    /// what changed goes to the desk.
    func setBlocks(_ blocks: [DeskBlock], of ref: SessionRef) {
        let before = handed[ref]
        let same = zip(before ?? [], blocks).prefix { $0 == $1 }.count
        // The first time also that there are none: the desk may have some from
        // when it was on show before.
        guard same < max(before?.count ?? 1, blocks.count) else { return }
        handed[ref] = blocks
        carryOut(
            desk.setBlocks(
                session: ref.desk, same: UInt32(clamping: same), blocks: Array(blocks[same...])))
    }

    /// How many tabs the bar has room for.
    func setTabsRoom(_ count: Int) {
        guard count != tabsRoom else { return }
        tabsRoom = count
        desk.setTabsRoom(count: UInt32(clamping: count))
        refresh()
    }

    /// The harnesses Miniphant knows, as a machine has them.
    func harnesses(on machine: UUID) -> [DeskHarnessRow] {
        desk.harnesses(machine: machine.uuidString)
    }

    /// What went into a step and what came out, once it was read.
    func detail(of step: UInt64, in ref: SessionRef) -> StepDetail? {
        _ = stepsRead
        return desk.stepDetail(session: ref.desk, seq: step)
    }

    func scrolled(_ window: UInt32, to seq: UInt64) {
        desk.scrolled(window: window, seq: seq)
        refresh()
    }

    func setArea(_ size: CGSize) {
        guard size != area, size.width > 0, size.height > 0 else { return }
        area = size
        layOut()
    }

    private func setCell(_ size: CGSize) {
        guard size != cell, size.width > 0, size.height > 0 else { return }
        cell = size
        UserDefaults.standard.set([size.width, size.height], forKey: Self.cellKey)
        layOut()
    }

    /// A guess, before the first terminal of all was drawn.
    private var character: CGSize { cell ?? CGSize(width: 8, height: 17) }

    private func layOut() {
        guard area.width > 0 else { return }
        let cell = character
        desk.setArea(
            width: area.width, height: area.height, cellWidth: cell.width, cellHeight: cell.height)
        refresh()
    }

    /// How many lines of a text its window has room for, and its first one.
    func setView(_ window: UInt32, top: Int, rows: Int) {
        desk.setView(window: window, top: UInt32(clamping: top), rows: UInt32(clamping: rows))
        refresh()
    }

    /// Whether the end of what a window asks about is on show: only then does
    /// Return answer.
    func cardShown(_ window: UInt32, _ ask: String, ends: Bool) {
        if desk.setCardView(window: window, ask: ask, ends: ends) { refresh() }
    }

    /// The first keys of a command, in symbols.
    func keys(of command: String) -> String? {
        commands.first { $0.name == command }?.shown.first
    }

    func lines(_ window: UInt32, _ range: Range<Int>) -> [DeskLine] {
        desk.lines(
            window: window, first: UInt32(clamping: range.lowerBound),
            count: UInt32(clamping: range.count))
    }

    func say(_ text: String, error: Bool = false) {
        desk.say(text: text, error: error)
        refresh()
    }

    /// The space a window gives the characters of its terminal: all of it
    /// or, of a conversation, what the agent's popup has room for, a whole
    /// number of rows.
    func room(in frame: CGSize, chat: Bool) -> CGSize {
        guard chat else {
            return CGSize(
                width: max(0, frame.width - 2 * SessionTerminal.margin),
                height: max(0, frame.height - 2 * SessionTerminal.margin))
        }
        let column = CGFloat(Layout.column(centre: Double(frame.width)))
        let height = character.height
        let rows = max(1, (frame.height * 0.75 / height).rounded(.down))
        return CGSize(width: max(0, column - 2 * Space.x12), height: rows * height)
    }

    // MARK: - What the user does

    /// The text or the cursor of a composer changed in its native field.
    func written(_ window: UInt32, _ text: String, cursor: Int) {
        carryOut(desk.written(window: window, text: text, cursor: UInt32(clamping: cursor)))
    }

    func run(_ command: String) { carryOut(desk.run(command: command)) }
    /// Lets a phone in; the sheet leads back to the guide.
    func addPhoneForGuide() { carryOut(desk.addPhoneForGuide()) }
    func click(_ click: DeskClick) {
        if case .session = click { app.welcoming = false }
        carryOut(desk.click(click: click))
    }
    /// The pointer selected this in a window's conversation.
    func select(_ text: String, to seq: UInt64, in window: UInt32) {
        pointed = text
        click(.select(window: window, seq: seq, text: text))
    }

    /// Whether that is still selected where the keyboard is.
    fileprivate var selects: Bool { focusedWindow?.selects == true }

    /// What ⌘C and the menu do with it: it stays selected, whatever the keyboard.
    fileprivate func copySelected() {
        guard selects else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(pointed, forType: .string)
    }

    func typed(_ text: String) { carryOut(desk.typed(text: text)) }
    func open(_ ref: SessionRef) {
        app.welcoming = false
        carryOut(desk.open(session: ref.desk))
    }

    /// Shows what may be wrong with a machine, in place of the settings.
    func diagnose(_ machine: HubSession) {
        app.settings = nil
        app.welcoming = false
        carryOut(desk.diagnose(machine: machine.id.uuidString))
    }

    /// Opens the picker with a link to a machine in it; the user takes it.
    func addMachine(link: String) {
        carryOut(desk.offerLink(link: link))
    }

    func deviceAdded(_ device: DeviceAdded, to machine: HubSession) {
        connector.added(device, to: machine)
    }

    // MARK: - The user's devices

    func setCircle(_ circle: Circle, having machineIds: [String]) {
        circleHeard += 1
        carryOut(desk.setCircle(circle: circle, machineIds: machineIds))
    }

    func came(_ machine: String, by device: String?) {
        desk.came(name: machine, by: device)
        announce()
    }

    func gone(_ machines: [String]) {
        desk.gone(names: machines)
        announce()
    }

    /// Shows the message, which came by itself, and has VoiceOver say it.
    private func announce() {
        refresh()
        if let text = shown.status.message?.text {
            AccessibilityNotification.Announcement(text).post()
        }
    }

    func removed(by device: String?) { carryOut(desk.removed(by: device)) }
    func shutOut(_ machineId: String, by device: String?) {
        carryOut(desk.shutOut(machineId: machineId, by: device))
    }
    func asksToJoin(_ join: Joining) { carryOut(desk.asksToJoin(join: join)) }

    /// What the settings offer for a machine and one of the user's devices, or
    /// with neither for this Mac.
    func circleRows(machine: String? = nil, device: String? = nil) -> [DeskCircleRow] {
        _ = circleHeard
        return desk.circleRows(machineId: machine, device: device)
    }

    func confirm(_ act: DeskCircleAct, in circle: Circle) -> DeskCircleConfirm? {
        desk.circleConfirm(act: act, circle: circle)
    }

    /// Has a machine reached over `ssh` start its hub.
    func start(_ machine: HubSession) { connector.start(machine) }

    /// Asks in a terminal for what `ssh` wants to know about a machine.
    func signIn(to machine: HubSession, with command: [String]) {
        connector.signIn(to: machine, with: command)
    }

    /// Takes a key press before anything else sees it. True when it goes no
    /// further.
    private func keeps(_ event: NSEvent) -> Bool {
        guard let window = MiniphantApp.window, event.window === window,
            window.attachedSheet == nil
        else { return false }
        if event.type == .keyUp { return keptDown.remove(event.keyCode) != nil }
        // The keys of a word that is being composed are the input method's.
        if DeskField.isComposing(in: window) { return false }
        guard var key = LatinKeys.shared.key(event) else { return false }
        // Where ⌥ types signs, a text field has them, unless somebody gave the
        // chord a meaning.
        if writing, key.alt, let sign = LatinKeys.shared.typedWithOption(event),
            case let chord = writtenKey(key: key),
            !commands.contains(where: { $0.keys.contains { $0.hasPrefix(chord) } })
        {
            key = DeskKey(code: .char(sign), ctrl: false, alt: false, shift: false, cmd: false)
        }
        // What came up by itself stands over everything else, and has the keys
        // once the user has paused.
        if shown.request != nil || shown.asks != nil, let answered = desk.cardKey(key: key) {
            carryOut(answered)
            keptDown.insert(event.keyCode)
            return true
        }
        if let kept = keptOver(key, in: window) {
            if kept { keptDown.insert(event.keyCode) }
            return kept
        }

        lastEvent += 1
        events.append((lastEvent, event))
        if events.count > 64 { events.removeFirst(events.count - 64) }
        let response = desk.key(key: key, event: lastEvent)
        carryOut(response)
        focusedWindowsTerminal?.takeBack()
        if response.consumed {
            keptDown.insert(event.keyCode)
            return true
        }
        events.removeAll { $0.number == lastEvent }
        keptDown.remove(event.keyCode)
        // Menus and the terminal's own shortcuts.
        if key.cmd { return false }
        switch shown.mode {
        case .prompt, .pick:
            if (window.firstResponder as? NSTextView)?.isFieldEditor != true {
                // What is typed right after `:` or `/` comes before the field is drawn.
                window.layoutIfNeeded()
                window.contentView?.field?.takeKeyboard()
            }
            // A command's name is letters as in Normal mode, whatever is typed.
            if shown.picker?.prefix == ":", LatinKeys.shared.typesOtherLetters,
                !key.ctrl, !key.alt, case .char(let letter) = key.code,
                window.contentView?.field?.typeName(letter) == true
            {
                keptDown.insert(event.keyCode)
                return true
            }
            return false
        case .normal, .insert, .program, .visual, .visualLine:
            if let page = focusedPage, focusedWindow?.part == .terminal {
                hold(page, in: window)
                return false
            }
            guard let terminal = focusedTerminal else {
                // Where nothing takes text the key would only beep.
                return !writing
            }
            terminal.focus()
            if terminal.state?.typing == .normal {
                terminal.press(event)
                return true
            }
            return false
        }
    }

    /// A mouse's back and forward buttons, and a swipe with three fingers, lead
    /// back and forward in the window they were used over. Whether that was one.
    private func jumps(_ event: NSEvent) -> Bool {
        let back: Bool
        switch event.type {
        case .swipe where event.deltaX != 0: back = event.deltaX > 0
        case .otherMouseDown where [3, 4].contains(event.buttonNumber):
            back = event.buttonNumber == 3
        case .otherMouseUp: return [3, 4].contains(event.buttonNumber)
        default: return false
        }
        guard let window = MiniphantApp.window, event.window === window,
            window.attachedSheet == nil, let content = window.contentView
        else { return false }
        guard app.settings == nil, app.agents.setUp == nil, !app.welcoming, shown.picker == nil,
            shown.sheet == nil, shown.request == nil, shown.asks == nil
        else { return true }
        let point = CGPoint(
            x: event.locationInWindow.x - corner.x,
            y: content.bounds.height - event.locationInWindow.y - corner.y)
        jump(back: back, at: point)
        return true
    }

    /// `point` counts from the corner of the windows' area.
    func jump(back: Bool, at point: CGPoint) {
        let under = shown.windows.first { $0.place.contains(point) }
        if let under, !under.focused || shown.sidebar.focused {
            click(.window(window: under.id, part: under.part))
        }
        run(back ? "jump.back" : "jump.forward")
    }

    /// What stands over the windows, or in their place, has the key first.
    /// Whether that kept it; `nil` when the desk is to have it.
    private func keptOver(_ key: DeskKey, in window: NSWindow) -> Bool? {
        if app.agents.setUp != nil {
            // As in a window: `<C-w>c` closes it, `<C-w><C-w>` types one.
            if leaving {
                leaving = false
                if key.code == .char("w"), key.ctrl { return false }
                if key.code == .char("c") || key.code == .char("q") { app.closeSetUp() }
                return true
            }
            leaving = key.code == .char("w") && key.ctrl
            // Without a program there is only why it did not start.
            if app.agents.setUp?.problem != nil, key.code == .esc { app.closeSetUp() }
            return leaving || app.agents.setUp?.terminal == nil
        }
        if app.settings != nil {
            // A field of the page takes its keys itself.
            if window.firstResponder is NSTextView {
                guard key.code == .esc else { return false }
                window.makeFirstResponder(keyboard)
                return true
            }
            if key.cmd { return false }
            if !isText(key) || app.settingsRows.awaiting != nil { app.settingsKey(key) }
            return true
        }
        if app.welcoming, shown.picker == nil, shown.sheet == nil, shown.prompt == nil,
            !shown.sidebar.focused, shown.status.pending.isEmpty
        {
            if !isText(key) || app.welcomeRows.awaiting != nil, app.welcomeRows.press(key) {
                return true
            }
            if key.code == .esc, !app.machines.isEmpty {
                app.welcoming = false
                return true
            }
            // The windows behind it are not worked meanwhile, the app is.
            return key.ctrl || key.cmd || key.alt || key.code == .char(":")
                || FileRows(model: app).setting("leader")?.value == .text(writtenKey(key: key))
                ? nil : true
        }
        return nil
    }

    /// A letter is no key of the app's own pages with the standard keyboard.
    private func isText(_ key: DeskKey) -> Bool {
        guard case .char(let letter) = key.code, letter != " " else { return false }
        return options.keyboard == .standard && !key.ctrl && !key.cmd && !key.alt
    }

    /// The focused window, while it has the keyboard.
    private var focusedWindow: DeskWindow? {
        guard !shown.sidebar.focused, !app.welcoming, shown.mode != .prompt, shown.mode != .pick
        else {
            return nil
        }
        return shown.windows.first(where: \.focused)
    }

    /// The focused window's composer has the keyboard; its native field
    /// takes what is typed in Insert mode.
    private var composing: Bool { focusedWindow?.part == .composer }
    private var writing: Bool { composing && focusedWindow?.composer?.insert == true }

    /// The terminal with the keyboard, if one has it.
    private var focusedTerminal: SessionTerminal? {
        guard let window = focusedWindow, window.part == .terminal, !window.frozen else {
            return nil
        }
        return focusedWindowsTerminal
    }

    /// The page in the window with the keyboard, while there is something of it to see.
    private var focusedPage: PageWeb? {
        guard let page = focusedWindow?.page, page.here else { return nil }
        return pages[page.number]
    }

    private var focusedWindowsTerminal: SessionTerminal? {
        guard let window = focusedWindow, case .session(let session, _) = window.view,
            let ref = SessionRef(session)
        else { return nil }
        return terminals[TerminalKey(window: window.id, session: ref)]
    }

    private func take(_ numbers: [UInt64]) -> [NSEvent] {
        let taken = numbers.compactMap { number in
            events.first { $0.number == number }?.event
        }
        events.removeAll { numbers.contains($0.number) }
        return taken
    }

    // MARK: - What the desk asks for

    private func carryOut(_ response: DeskResponse) {
        wait?.cancel()
        wait = nil
        for effect in response.effects { carryOut(effect) }
        if let ms = response.waitMs {
            wait = Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(ms))
                guard !Task.isCancelled, let self else { return }
                self.wait = nil
                self.carryOut(self.desk.timeout())
            }
        }
        refresh()
        retype()
    }

    /// Presses again what was held while it was open who reads it: at the
    /// front of the queue, so that nothing typed since gets ahead, and once
    /// the field that has the keyboard now is there to take it.
    private func retype() {
        guard !retyped.isEmpty else { return }
        if composing, let window = MiniphantApp.window {
            window.layoutIfNeeded()
            if let field = window.contentView?.composer { window.makeFirstResponder(field) }
        }
        for event in retyped.reversed() { NSApp.postEvent(event, atStart: true) }
        retyped = []
    }

    private func carryOut(_ effect: DeskEffect) {
        switch effect {
        case .pass(let window, let numbers):
            let events = take(numbers)
            if let page = shown.windows.first(where: { $0.id == window })?.page {
                return events.forEach { pages[page.number]?.press($0) }
            }
            guard let terminal = terminals.first(where: { $0.key.window == window })?.value
            else { return }
            for event in events {
                terminal.press(event)
                if keptDown.remove(event.keyCode) == nil { terminal.release(event) }
            }
        case .retype(let numbers):
            retyped += take(numbers)
        case .drop(let numbers):
            _ = take(numbers)
        case .start(
            let window, let machine, let cwd, let harness, let vim, let model, let effort,
            let resume, let worktree, let was):
            start(
                window: window, machine: machine, cwd: cwd, harness: harness, model: model,
                effort: effort, vim: vim, resume: resume, worktree: worktree, was: was)
        case .setModel(let session, let model, let effort):
            tell(session) {
                try await $0.setModel(session: session.session, model: model, effort: effort)
            }
        case .takeAlong(let draft, let session):
            command(on: session) { [weak self] machine in
                let path = try await machine.writeConversation(session: session.session)
                self?.desk.tookAlong(draft: draft, path: path)
                self?.refresh()
            }
        case .listConversations(let machine):
            listConversations(of: machine)
        case .findConversations(let ask, let machine, let query):
            findConversations(query, on: machine, ask: ask)
        case .setUpAgent(let window, let machine, let harness, let step):
            setUp(harness, step, window: window, on: machine)
        case .close(let session):
            end(session, removingWorktree: false)
        case .closeAndRemove(let session):
            end(session, removingWorktree: true)
        case .rename(let session, let name):
            command(on: session) { try await $0.rename(session: session.session, to: name) }
        case .pin(let session, let on):
            command(on: session) { try await $0.pin(session: session.session, on) }
        case .load(let window, let view):
            load(view, into: window)
        case .save(let session, let path):
            save(path, of: session)
        case .reconnect(let machine):
            app.machine(id: machine)?.reconnect()
        case .freeze(let window):
            freeze(window)
        case .scroll(let window, let by):
            move(window, .by(by))
        case .scrollCard(let window, let by):
            cardMove = CardMove(window: window, by: by, count: (cardMove?.count ?? 0) + 1)
        case .reveal(let window, let seq):
            arrivals[window] = seq
            move(window, .reveal(seq))
        case .listFolders(let machine, let path):
            listFolders(of: machine, in: path)
        case .findFolders(let ask, let machine, let query):
            findFolders(query, on: machine, ask: ask)
        case .find(let ask, let session, let text, let query):
            find(query, text: text, in: session, ask: ask)
        case .send(let session, let text):
            send(text, to: session)
        case .takeBack(let session, let key):
            guard let machine = app.machine(id: session.machine) else { return }
            Task { _ = await machine.takeBack(prompt: key) }
        case .stop(let session):
            command(on: session) { try await $0.stop(session: session.session) }
        case .press(let session, let keys):
            tell(session) { try await $0.press(keys, session: session.session) }
        case .answer(let session, let seen, let keys, let text):
            tell(session) { [weak self] machine in
                let answered = try await machine.answer(
                    session: session.session, seen: seen, keys: keys, text: text)
                // It asks something else by now.
                if case .changed(let question) = answered { self?.asks(question, in: session) }
            }
        case .loadStep(let session, let seq):
            loadStep(seq, of: session)
        case .askSubagents(let session):
            askSubagents(of: session)
        case .askCommands(let session):
            askCommands(of: session)
        case .askQuestion(let session):
            askQuestion(of: session)
        case .attach(let window):
            chooseFiles(for: window)
        case .copy(let text):
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        case .openLink(let link):
            WebLink.open(link)
        case .page(let page, let act):
            work(page, act)
        case .askPages(let machine, let session):
            askPages(of: machine, session: session)
        case .openConfig:
            openConfig()
        case .writeConfig(let text):
            do {
                try config.write(text)
            } catch {
                say(error.told, error: true)
                configure(config.read())
            }
            useConfig()
        case .dress:
            optionsChanged()
        case .writeTheme(let theme):
            do { try config.write(theme) } catch { say(error.told, error: true) }
        case .removeTheme(let name):
            config.remove(theme: name)
        case .findImports:
            findImports()
        case .chooseImport:
            chooseImport()
        case .readImport(let file):
            readImport(file)
        case .showImport:
            importsChanged()
            app.showSettings(.appearance, detail: .importing)
        case .settings:
            if case .invite = shown.sheet {
                app.showSettings(detail: .reach)
            } else {
                app.settings = app.lastSettingsPage
            }
        case .welcome:
            app.settings = nil
            app.welcoming = true
        case .invite(let ask, let machine, let control):
            connector.invite(ask, to: machine, control: control)
        case .closeInvite(let machine, let ticket):
            connector.closeInvite(ticket, of: machine)
        case .introduce(let machine, let ticket, let control, let machines):
            connector.introduce(ticket, of: machine, control: control, to: machines)
        case .findMachines:
            connector.findMachines()
        case .ask(let ask, let peer):
            connector.ask(ask, peer: peer)
        case .sshAdd(let ask, let host):
            connector.addHost(ask, host)
        case .paste(let ask, let link):
            connector.paste(ask, link: link)
        case .letJoin(let machine, let ticket):
            connector.letJoin(ticket, of: machine)
        case .join(let number):
            app.circle?.join(number: number)
        case .declineJoin(let number):
            app.circle?.decline(number: number)
        case .share(let machineId):
            app.share(machineId)
        case .keepHere(let machineId):
            app.circle?.keepHere(machineId: machineId)
        case .startOver:
            app.startOver()
        case .acceptAsk(let ask, let how):
            connector.accept(ask, how)
        case .cancelAdd(let ask):
            connector.cancel(ask)
        case .networkSettings:
            LocalNetwork.openSettings()
        case .runInTerminal(let ask, let window, let machine, let host, _):
            connector.addInTerminal(ask, window: window, machine: machine, host: host)
        case .answerAsk(let machine, let id, let answer):
            connector.answer(id, on: machine, answer)
        case .quit:
            // After the key that asked for it is done with.
            DispatchQueue.main.async { NSApp.terminate(nil) }
        }
    }

    func openConfig() {
        do {
            try config.open()
        } catch {
            say(error.told, error: true)
        }
    }

    private func move(_ window: UInt32, _ goal: ConversationMove.Goal) {
        moves[window] = ConversationMove(goal: goal, count: (moves[window]?.count ?? 0) + 1)
    }

    /// Where a conversation that has just come into a window is to begin; once.
    func arrival(in window: UInt32) -> UInt64? { arrivals.removeValue(forKey: window) }

    private func start(
        window: UInt32, machine id: String, cwd: String, harness: String?, model: String?,
        effort: String?, vim: Bool, resume: String?, worktree: NewWorktree?,
        was: String?
    ) {
        open(window, on: id) { [self] machine in
            let opened = try await machine.newSession(
                in: cwd, harness: harness, model: model, effort: effort, text: nil,
                viewport: viewport(of: window, chat: harness != nil && options.chat), vim: vim,
                resume: resume, worktree: worktree, was: was)
            // Folders and choices are proposed as they were last.
            app.agents.load(of: machine)
            return opened
        }
    }

    private func setUp(
        _ harness: String, _ step: DeskSetUpStep, window: UInt32, on machine: String
    ) {
        open(window, on: machine) { [self] machine in
            let opened = try await machine.setUpAgent(
                harness, step: step == .install ? .install : .signIn,
                viewport: viewport(of: window, chat: false))
            app.agents.watch(SessionRef(machine: machine.id, session: opened.session))
            return opened
        }
    }

    /// Opens a session in a window.
    private func open(
        _ window: UInt32, on id: String,
        _ start: @escaping (HubSession) async throws -> OpenedSession
    ) {
        app.welcoming = false
        guard let machine = app.machine(id: id) else {
            carryOut(desk.failed(window: window, problem: notReached))
            return
        }
        starts[window] = machine
        Task {
            defer { starts[window] = nil }
            do {
                let ref = SessionRef(
                    machine: machine.id, session: try await start(machine).session)
                if machine.session(id: ref.session) == nil { arriving.insert(ref) }
                desk.opened(window: window, session: ref.desk)
                machinesChanged()
            } catch {
                carryOut(desk.failed(window: window, problem: error.told))
            }
            refresh()
        }
    }

    private func end(_ session: DeskSessionRef, removingWorktree: Bool) {
        guard let machine = app.machine(id: session.machine) else { return }
        Task {
            do {
                try await machine.close(
                    session: session.session, removingWorktree: removingWorktree)
            } catch {
                desk.notEnded(session: session, problem: error.told)
                refresh()
            }
        }
    }

    /// The size a new terminal will have in its window, or behind the
    /// conversation there.
    private func viewport(of window: UInt32, chat: Bool) -> Viewport? {
        if chat {
            let size = unseenSize(has: nil)
            return Viewport(cols: size.cols, rows: size.rows, dark: Self.dark)
        }
        guard let frame = shown.windows.first(where: { $0.id == window })?.frame else { return nil }
        let room = room(in: CGSize(width: frame.width, height: frame.height), chat: false)
        let cell = character
        return Viewport(
            cols: UInt16(clamping: max(2, Int(room.width / cell.width))),
            rows: UInt16(clamping: max(2, Int(room.height / cell.height))), dark: Self.dark)
    }

    private var notReached: String {
        L10n.now.t(
            "Connect to the machine again: Settings › Devices",
            "マシンにもう一度接続してください: 設定 › デバイス")
    }

    /// Has the session's hub do something; a refusal goes to the status line.
    private func command(
        on session: DeskSessionRef, _ run: @escaping (HubSession) async throws -> Void
    ) {
        guard let machine = app.machine(id: session.machine) else { return }
        Task {
            do {
                try await run(machine)
            } catch {
                say(error.told, error: true)
            }
        }
    }

    /// The same for what the agent of the session has to take.
    private func tell(
        _ session: DeskSessionRef, _ run: @escaping (HubSession) async throws -> Void
    ) {
        command(on: session) { [weak self] machine in
            do {
                try await run(machine)
            } catch {
                self?.desk.agentRefused(session: session, problem: error.told)
                self?.refresh()
            }
        }
    }

    // MARK: - Messages to agents

    /// Hands a message to the machine's connection, which sends it now or once
    /// the machine is there again.
    private func send(_ text: String, to session: DeskSessionRef) {
        do {
            guard let machine = app.machine(id: session.machine) else { throw NotReached() }
            desk.sent(
                session: session, key: try machine.sendPrompt(text, session: session.session))
        } catch {
            _ = desk.returned(session: session, keys: [], why: .refused(reason: notReached))
        }
    }

    private struct NotReached: Error {}

    /// The prompts to a session its hub has not answered yet.
    func prompts(_ prompts: [WaitingPrompt], to session: SessionRef) {
        carryOut(desk.setPrompts(session: session.desk, prompts: prompts))
    }

    /// What the user said, with the numbers sessions have here.
    func numbered(_ text: String, in session: SessionRef) -> String {
        desk.numbered(session: session.desk, text: text)
    }

    /// Prompts that are not sent any more, and why.
    func returned(_ prompts: [WaitingPrompt], to session: SessionRef, why: Unsent?) {
        carryOut(desk.returned(session: session.desk, keys: prompts.map(\.key), why: why))
    }

    private func askSubagents(of session: DeskSessionRef) {
        guard let machine = app.machine(id: session.machine) else { return }
        Task {
            let subagents = try? await machine.subagents(of: session.session)
            carryOut(desk.setSubagents(session: session, subagents: subagents))
        }
    }

    private func askCommands(of session: DeskSessionRef) {
        guard let machine = app.machine(id: session.machine) else { return }
        Task {
            let commands = try? await machine.agentCommands(session: session.session)
            desk.setAgentCommands(session: session, commands: commands ?? [])
            refresh()
        }
    }

    private func askQuestion(of session: DeskSessionRef) {
        guard let machine = app.machine(id: session.machine) else {
            return asks(nil, in: session)
        }
        Task { asks(try? await machine.question(session: session.session), in: session) }
    }

    private func asks(_ question: DeskQuestion?, in session: DeskSessionRef) {
        desk.setQuestion(session: session, question: question)
        refresh()
    }

    private func chooseFiles(for window: UInt32) {
        // The window may show another message by the time they are chosen.
        guard let main = MiniphantApp.window, let message = message(in: window) else { return }
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.prompt = L10n.now.t("Attach", "添付")
        panel.beginSheetModal(for: main) { [weak self] response in
            guard response == .OK else { return }
            self?.attach(panel.urls.map(ComposerDrop.file), to: message)
        }
    }

    /// Files that were dropped on a window's composer.
    func attach(_ files: [ComposerDrop], to window: UInt32) {
        if let message = message(in: window) { attach(files, to: message) }
    }

    /// The message that is being written in a window, and where it goes.
    private func message(in window: UInt32) -> (draft: UInt64, machine: HubSession)? {
        guard let window = shown.windows.first(where: { $0.id == window }),
            let composer = window.composer,
            let machine = window.view.session.flatMap({ app.machine(id: $0.machine) })
                ?? starts[window.id]
        else { return nil }
        return (composer.draft, machine)
    }

    /// Brings files to the machine a message goes to, and attaches them to it.
    private func attach(_ files: [ComposerDrop], to message: (draft: UInt64, machine: HubSession)) {
        let (draft, machine) = message
        Task {
            for file in files {
                let name = file.name
                // Only one that takes a while is worth a word.
                let slow = Task {
                    try await Task.sleep(for: .seconds(1))
                    say(L10n.now.t("Uploading “\(name)”…", "「\(name)」をアップロード中…"))
                }
                do {
                    let data = try await file.data()
                    let path = try await machine.upload(name: name, data: data)
                    await Pictures.keep(data, machine: machine.id.uuidString, path: path)
                    desk.attached(
                        draft: draft, name: name, path: path, size: UInt64(data.count))
                } catch {
                    desk.say(text: "\(name): \(error.told)", error: true)
                }
                slow.cancel()
                refresh()
            }
        }
    }

    // MARK: - Texts

    private func load(_ view: DeskView, into window: UInt32) {
        let lang = app.language.resolved
        Task {
            let text: DeskText
            do {
                switch view {
                case .files(let session, let path):
                    guard let machine = app.machine(id: session.machine) else { return }
                    text = DeskTexts.folder(
                        try await machine.folder(path, session: session.session), in: lang)
                case .file(let session, let path):
                    guard let machine = app.machine(id: session.machine) else { return }
                    if PictureWindow.shows(path) {
                        // The window reads it itself; the desk moves in no text.
                        let text = DeskTexts.plain([""], line: 0)
                        carryOut(desk.setText(window: window, text: text))
                        return refresh()
                    }
                    var file = try await machine.file(path, session: session.session)
                    if case .tooLarge = file.body, file.size <= DeskTexts.mostBytes {
                        let data = try await machine.download(
                            session: session.session, path: path)
                        file.body = await Task.detached { DeskTexts.body(of: data) }.value
                    }
                    text = await Task.detached { [file] in DeskTexts.file(file, in: lang) }.value
                case .diff(let session, let turn):
                    guard let machine = app.machine(id: session.machine) else { return }
                    text = DeskTexts.changes(
                        try await machine.changes(session: session.session, turn: turn),
                        turn: turn, in: lang)
                case .diagnosis(let id):
                    guard let machine = app.machine(id: id) else { return }
                    if let diagnosis = await machine.diagnose() {
                        let all = diagnosisText(diagnosis: diagnosis, japanese: lang == .ja)
                        let lines = all.split(separator: "\n", omittingEmptySubsequences: false)
                        text = DeskTexts.plain(lines.dropLast().map(String.init), line: 0)
                    } else {
                        let problem = app.trouble(of: machine, in: lang) ?? notReached
                        carryOut(desk.failed(window: window, problem: problem))
                        return refresh()
                    }
                case .empty, .session, .execution, .help, .overview, .subagents, .subagent,
                    .page:
                    return
                }
            } catch {
                carryOut(desk.failed(window: window, problem: error.told))
                refresh()
                return
            }
            carryOut(desk.setText(window: window, text: text))
            refresh()
        }
    }

    /// Puts a copy of a session's file into the user's downloads and shows it in
    /// the Finder. It is marked as come from elsewhere: an agent may have
    /// written it.
    func save(_ path: String, of session: DeskSessionRef) {
        guard let machine = app.machine(id: session.machine) else { return }
        let name = (path as NSString).lastPathComponent
        Task {
            do {
                let data = try await machine.download(session: session.session, path: path)
                let file = try await Task.detached { try Downloads.keep(data, as: name) }.value
                say(
                    L10n.now.t(
                        "“\(name)” is in your downloads", "「\(name)」をダウンロードに保存しました"))
                NSWorkspace.shared.activateFileViewerSelecting([file])
            } catch {
                say("\(name): \(error.told)", error: true)
            }
        }
    }

    private func loadStep(_ seq: UInt64, of session: DeskSessionRef) {
        guard let machine = app.machine(id: session.machine) else {
            desk.setStepDetail(session: session, seq: seq, detail: nil)
            return
        }
        Task {
            var detail: StepDetail?
            do {
                detail = try await machine.stepDetail(session: session.session, seq: seq)
            } catch {
                desk.say(text: error.told, error: true)
            }
            desk.setStepDetail(session: session, seq: seq, detail: detail)
            stepsRead += 1
            refresh()
        }
    }

    private func freeze(_ window: UInt32) {
        guard let terminal = terminals.first(where: { $0.key.window == window })?.value else {
            return
        }
        let (rows, cursor) = terminal.lines
        carryOut(desk.setText(window: window, text: DeskTexts.plain(rows, line: cursor)))
    }

    private func listFolders(of machine: String, in path: String) {
        guard let hub = app.machine(id: machine) else { return }
        Task {
            // One that cannot be read has none to offer.
            let folders = (try? await hub.folders(in: path))?.folders ?? []
            desk.setFolders(machine: machine, path: path, folders: folders)
            refresh()
        }
    }

    private func findFolders(_ query: String, on machine: String, ask: UInt32) {
        guard let hub = app.machine(id: machine) else { return }
        Task {
            let found = try? await hub.findFolders(query)
            carryOut(desk.setFoundFolders(ask: ask, found: found))
            refresh()
        }
    }

    private func listConversations(of machine: String) {
        guard let hub = app.machine(id: machine) else { return }
        Task {
            // A hub from before there was such a list has none to offer.
            let kept = (try? await hub.conversations()) ?? []
            desk.setConversations(machine: machine, conversations: kept)
            refresh()
        }
    }

    private func findConversations(_ query: String, on machine: String, ask: UInt32) {
        guard let hub = app.machine(id: machine) else { return }
        Task {
            let found = try? await hub.findConversations(query)
            desk.setFoundConversations(ask: ask, machine: machine, found: found)
            refresh()
        }
    }

    private func find(_ query: String, text: Bool, in session: DeskSessionRef, ask: UInt32) {
        guard let machine = app.machine(id: session.machine) else { return }
        Task {
            do {
                let found: [DeskFound] =
                    text
                    ? try await machine.findText(query, session: session.session).matches.map {
                        DeskFound(path: $0.path, line: $0.line, text: $0.text)
                    }
                    : try await machine.findFiles(query, session: session.session).files.map {
                        DeskFound(path: $0, line: nil, text: "")
                    }
                desk.setFound(ask: ask, found: found)
            } catch {
                desk.setFound(ask: ask, found: [])
                desk.say(text: error.told, error: true)
            }
            refresh()
        }
    }

    // MARK: - What is on show

    private func refresh() {
        let before = shown
        let now = desk.shown()
        if now != before { shown = now }
        revision += 1
        if before.picker == nil, now.picker != nil {
            // Folders are proposed as the hub knows them now.
            app.machines.forEach(app.agents.load)
        } else if before.picker != nil, now.picker == nil {
            connector.stopLooking()
        }
        keepTerminals()
        keepPages()
        followConversations()
        let held = Set(now.tabs.flatMap(\.held).map(\.window))
        for window in moves.keys where !held.contains(window) {
            moves[window] = nil
            arrivals[window] = nil
        }
        app.frontChanged()
        placeKeyboard()
        save()
    }

    /// A terminal for each window on show with a session; those of windows
    /// in other tabs go on, all others end.
    private func keepTerminals() {
        let held = Set(
            shown.tabs.flatMap(\.held).compactMap { held in
                SessionRef(held.session).map { TerminalKey(window: held.window, session: $0) }
            })
        for key in terminals.keys where !held.contains(key) {
            terminals.removeValue(forKey: key)?.close()
        }
        for window in shown.windows {
            guard case .session(let session, _) = window.view, let ref = SessionRef(session),
                let machine = app.machine(id: ref.machine), machine.state == .connected,
                machine.session(id: ref.session) != nil
            else { continue }
            let key = TerminalKey(window: window.id, session: ref)
            if let terminal = terminals[key] {
                terminal.setFollows(window.follows)
            } else {
                terminals[key] = attach(key, on: machine, follows: window.follows)
            }
        }
    }

    private func attach(
        _ key: TerminalKey, on machine: HubSession, follows: Bool
    ) -> SessionTerminal {
        let terminal = SessionTerminal(control: machine.control, cell: cell, follows: follows) {
            try machine.terminalPipe(
                session: key.session.session, dark: Self.dark, follows: follows, listener: $0)
        }
        terminal.onState = { [weak self] state in
            guard let self else { return }
            self.carryOut(self.desk.setTerminal(session: key.session.desk, info: state))
        }
        terminal.onCell = { [weak self] cell, font in
            // Out of the layout it is found in, which it changes.
            DispatchQueue.main.async {
                guard let self else { return }
                self.setCell(cell)
                // One chosen in the settings is not the terminal's own.
                if self.options.font == nil, let font, Look.shared.learn(font: font) {
                    self.dress()
                    self.settings = self.desk.settings()
                }
            }
        }
        terminal.onClick = { [weak self] in
            self?.click(.window(window: key.window, part: .terminal))
        }
        terminal.onLink = { [weak self] in self?.click(.link(window: key.window, link: $0)) }
        terminal.stage.onWindow = { [weak self] in self?.placeKeyboard() }
        return terminal
    }

    // MARK: - Pages

    /// The web views of the pages there are, as the settings and the desk have them. All
    /// others go.
    private func keepPages() {
        for number in pages.keys where !shown.pages.contains(number) {
            pages.removeValue(forKey: number)?.close()
        }
        let zoom = CGFloat(options.fontSize ?? Self.usualFont) / CGFloat(Self.usualFont)
        for window in shown.windows {
            guard let page = window.page, let web = pages[page.number] else { continue }
            web.zoom = zoom
            web.phone = page.phone
        }
    }

    private static let usualFont = 13.0

    private func work(_ page: UInt64, _ act: DeskPageAct) {
        if case .load(let session, let at, let again) = act {
            guard let machine = app.machine(id: session.machine) else { return }
            let web =
                pages[page]
                ?? PageWeb(machine: machine.id) { [weak self] event in
                    self?.hears(event, of: page)
                }
            pages[page] = web
            return web.load(at, of: session.session, on: machine, again: again)
        }
        guard let web = pages[page] else { return }
        switch act {
        case .load: break
        case .back: web.back()
        case .forward: web.forward()
        case .scroll(let by): web.scroll(by)
        case .find(let text, let back, let ahead): web.find(text, back: back, ahead: ahead)
        case .browse: web.browse()
        case .tell(let draft, let session):
            guard let machine = app.machine(id: session.machine) else { return }
            web.capture { [weak self] image, selected in
                self?.desk.pageQuoted(draft: draft, quote: selected)
                self?.refresh()
                guard let image else { return }
                Task {
                    let file = await Task.detached { PagePicture.file(of: image) }.value
                    if let file {
                        self?.attach([.data(file.data, name: file.name)], to: (draft, machine))
                    }
                }
            }
        }
    }

    private func hears(_ event: PageWeb.Event, of page: UInt64) {
        switch event {
        case .leads(let address): desk.pageLeads(page: page, address: address)
        case .said(let said): carryOut(desk.pageSaid(page: page, said: said))
        case .failed(let why): carryOut(desk.pageFailed(page: page, why: why))
        case .goes(let link, let byUser):
            carryOut(desk.pageGoes(page: page, link: link, byUser: byUser))
        case .found(let found):
            desk.pageFound(page: page, found: found)
            refresh()
        case .pressed:
            guard let window = shown.windows.first(where: { $0.page?.number == page }) else {
                return
            }
            click(.window(window: window.id, part: window.part))
        case .writes:
            guard let window = focusedWindow, window.page?.number == page else { return }
            click(.window(window: window.id, part: .terminal))
        case .placed: placeKeyboard()
        }
    }

    private func askPages(of id: String, session: String?) {
        guard let machine = app.machine(id: id) else { return }
        Task {
            let pages = (try? await machine.pages(session: session)) ?? []
            desk.setPages(machine: id, session: session, pages: pages)
            refresh()
        }
    }

    func arrives(_ session: DeskSessionRef?) -> Bool {
        session.flatMap(SessionRef.init).map(arriving.contains) ?? false
    }

    func terminal(of window: UInt32, session: SessionRef) -> SessionTerminal? {
        terminals[TerminalKey(window: window, session: session)]
    }

    private func followConversations() {
        let wanted = Set(
            shown.windows.compactMap { window -> SessionRef? in
                guard let session = window.view.conversation, let ref = SessionRef(session),
                    app.machine(id: ref.machine)?.session(id: ref.main)?.chat == true
                else { return nil }
                return ref
            })
        guard wanted != followed else { return }
        for ref in followed.subtracting(wanted) {
            handed[ref] = nil
            app.machine(id: ref.machine)?.leave(session: ref.session)
        }
        for ref in wanted.subtracting(followed) {
            app.machine(id: ref.machine)?.follow(session: ref.session)
        }
        followed = wanted
    }

    /// The machine of the focused window's session.
    var focusedMachine: HubSession? {
        shown.windows.first(where: \.focused)?.view.session.flatMap { app.machine(id: $0.machine) }
    }

    /// The sessions the user has in front of them while the app is.
    var sessionsOnShow: Set<SessionRef> {
        Set(
            shown.windows.compactMap { window in
                if case .session(let session, _) = window.view { SessionRef(session) } else { nil }
            })
    }

    /// Gives the keyboard to what the desk says has it. The picker, the
    /// prompt and the composer take it themselves, but the composer has it back
    /// from here when what had it meanwhile is gone.
    func placeKeyboard() {
        guard let window = MiniphantApp.window, app.settings == nil, app.agents.setUp == nil,
            window.attachedSheet == nil, shown.mode != .prompt, shown.mode != .pick
        else { return }
        if composing {
            if window.firstResponder === keyboard || window.firstResponder is NSWindow
                || window.firstResponder is PageWebView,
                let field = window.contentView?.composer
            {
                window.makeFirstResponder(field)
            }
        } else if let terminal = focusedTerminal {
            terminal.focus()
        } else if let page = focusedPage {
            // Also while the desk has the keys: what is selected can be copied.
            hold(page, in: window)
        } else if keyboard.window === window,
            window.firstResponder is GhosttySurfaceView || window.firstResponder is PageWebView
                || window.firstResponder is NSWindow
                // What is selected in a conversation is copied by the menu, too.
                || selects && window.firstResponder is ComposerText
        {
            window.makeFirstResponder(keyboard)
        }
    }

    /// The page's own view has the keyboard.
    private func hold(_ page: PageWeb, in window: NSWindow) {
        guard page.view.window === window, window.firstResponder !== page.view else { return }
        window.makeFirstResponder(page.view)
    }

    /// Writes down soon how things are. Not at every key: with what is written
    /// to all agents and was sent to them, that can be much.
    private func save() {
        guard saving == nil else { return }
        saving = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            if !Task.isCancelled { self?.saveNow() }
        }
    }

    func saveNow() {
        saving?.cancel()
        saving = nil
        let now = desk.save()
        guard now != saved else { return }
        saved = now
        UserDefaults.standard.set(now, forKey: Self.layoutKey)
    }
}

extension NSView {
    /// The composer in this view that has the keyboard, or is to have it.
    fileprivate var composer: ComposerText? {
        if let field = self as? ComposerText, field.focused { return field }
        return subviews.lazy.compactMap(\.composer).first
    }

    /// The field of the picker or the prompt in this view.
    fileprivate var field: DeskFieldView? {
        self as? DeskFieldView ?? subviews.lazy.compactMap(\.field).first
    }
}

/// Has the keyboard while no terminal and no field does. The keys go to the
/// desk before they get here, so what arrives is dropped without a beep.
final class KeyboardHolder: NSView, NSUserInterfaceValidations {
    weak var desk: DeskModel?

    @objc func copy(_ sender: Any?) { desk?.copySelected() }

    func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
        item.action != #selector(copy(_:)) || desk?.selects == true
    }

    override var acceptsFirstResponder: Bool { true }
    override func keyDown(with event: NSEvent) {}
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

extension DeskShown {
    /// Whether a window has the keyboard, and no list, prompt or sidebar beside it.
    func hasKeyboard(_ window: DeskWindow) -> Bool {
        window.focused && !sidebar.focused && picker == nil && prompt == nil
    }
}

extension DeskView {
    /// The session it is of.
    var session: DeskSessionRef? {
        switch self {
        case .session(let session, _), .files(let session, _), .file(let session, _),
            .diff(let session, _), .execution(let session), .subagents(let session),
            .subagent(let session, _), .page(let session, _):
            session
        case .empty, .help, .overview, .diagnosis: nil
        }
    }

    /// Of what it shows beside the session's own screen.
    var icon: String? {
        switch self {
        case .files: "folder"
        case .file(_, let path): fileIcon(path: path)
        case .diff: Glyph.fileDiff.rawValue
        case .execution: Glyph.activity.rawValue
        case .help: Glyph.keyboard.rawValue
        case .overview: "list-tree"
        case .diagnosis: Glyph.info.rawValue
        case .subagents, .subagent: Glyph.bot.rawValue
        case .page: Glyph.globe.rawValue
        case .session, .empty: nil
        }
    }

    /// The session whose messages, or steps, it shows.
    var conversation: DeskSessionRef? {
        switch self {
        case .diagnosis: nil
        case .session(let session, true), .execution(let session): session
        case .subagent(let session, let id):
            DeskSessionRef(machine: session.machine, session: "\(session.session)/\(id)")
        case .session, .files, .file, .diff, .empty, .help, .overview, .subagents, .page: nil
        }
    }
}

/// A session on one of the machines.
struct SessionRef: Hashable, Codable {
    let machine: UUID
    let session: String

    init(machine: UUID, session: String) {
        self.machine = machine
        self.session = session
    }

    init?(_ ref: DeskSessionRef) {
        guard let machine = UUID(uuidString: ref.machine) else { return nil }
        self.init(machine: machine, session: ref.session)
    }

    var desk: DeskSessionRef { DeskSessionRef(machine: machine.uuidString, session: session) }

    /// The number of its session, where this is the conversation of one of its
    /// subagents, `<session>/<id>`.
    var main: String { String(session.prefix { $0 != "/" }) }
}
