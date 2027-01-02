import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// The columns an attached keyboard can be in.
enum Front: Equatable {
    case list
    case screen(Screen)
}

/// What the keys of an attached keyboard do, as docs/keys.md has them (*The
/// standard keyboard*).
extension AppModel {
    /// The session that is open, and its machine.
    private var open: (session: Session, machine: HubSession, ref: SessionRef)? {
        guard let ref = current, let machine = machine(id: ref.machine),
            let session = machine.session(id: ref.session)
        else { return nil }
        return (session, machine, ref)
    }

    private var controlled: Bool {
        open.map { $0.machine.control && $0.machine.state == .connected } ?? false
    }

    // MARK: - Opening

    /// Goes to the field of the list of sessions.
    func findSession() {
        page = .sessions
        if columns.isOne {
            path = []
        } else if !columns.showsList, !peeks {
            toggleList()
        }
        call(.list)
    }

    var canOpenTerminal: Bool { controlled }

    /// A shell beside an agent's session, or in the folder of a shell.
    func newTerminal() {
        guard let (session, machine, ref) = open else { return }
        Task {
            do {
                if session.chat {
                    try await openShell(beside: session, on: machine)
                } else {
                    try await openShell(in: session.cwd ?? "~", on: machine)
                }
                if let screen = path.last { call(.screen(screen)) }
            } catch {
                draft(for: ref).problem = error.userMessage
            }
        }
    }

    /// The next one after the session that is open, else the first.
    func nextWaiting() {
        let waiting = waiting
        guard !waiting.isEmpty else { return }
        let at = current.flatMap(waiting.firstIndex).map { ($0 + 1) % waiting.count } ?? 0
        show(waiting[at])
    }

    /// The session above or below the one that is open.
    func neighbour(_ way: Int) {
        let listed = listed
        guard let at = current.flatMap(listed.firstIndex) else {
            if let first = way > 0 ? listed.first : listed.last { show(first) }
            return
        }
        if listed.indices.contains(at + way) { show(listed[at + way]) }
    }

    private func show(_ ref: SessionRef) { show(.session(ref)) }

    /// Opens a page from the list, and has the keys go there.
    func show(_ screen: Screen) {
        open(screen)
        call(.screen(screen))
    }

    var hasSession: Bool { open != nil }
    var hasConversation: Bool { open?.session.chat == true }

    /// The agent's own screen, or away from it again.
    func toggleTerminal() {
        guard let (_, _, ref) = open else { return }
        if path.contains(.terminal(ref)) {
            closeBeside()
            call(.screen(.session(ref)))
        } else {
            open(.terminal(ref), from: .session(ref))
            call(.screen(.terminal(ref)))
        }
    }

    func showChanges() {
        guard let ref = current else { return }
        open(.changes(ref), from: .session(ref))
        call(.screen(.changes(ref)))
    }

    /// The files of the session, where one is looked for.
    func findFile() {
        guard let (_, machine, ref) = open else { return }
        let screen = Screen.files(ref)
        if path.last != screen { open(screen, from: .session(ref)) }
        open(ref, on: machine).state(of: screen) { FilesState() }.searches = true
    }

    // MARK: - Pages

    var canOpenPage: Bool { open?.machine.showsPages == true && controlled }

    /// The list of pages, to choose from or to type one.
    func choosePage() { choosesPage = current.map { ($0, byKey: true) } }

    /// The page in sight, once it is there.
    private var readPage: OpenPage? { pageInSight.flatMap { $0.state == .here ? $0 : nil } }

    var canReadPage: Bool { readPage != nil }

    /// Like one on a phone or on a computer, and back.
    func turnPage() {
        guard let page = readPage else { return }
        page.lay(page.width == .own ? width(for: page) : .own)
    }

    var canTellPage: Bool {
        readPage.flatMap { agent(for: $0.session) }.map { machine(id: $0.machine)?.control == true }
            ?? false
    }

    func tellPage() {
        guard let page = readPage else { return }
        Task { await tell(of: page) }
    }

    /// The keys go to what is on the page: letters, arrows and `Esc` are its own.
    var writesInPage: Bool {
        guard let page = readPage else { return false }
        return front == .screen(.page(page.session))
    }

    var canGoForward: Bool { readPage?.canGoForward == true }

    func goForward() { readPage?.goForward() }

    // MARK: - Searching

    /// Looks for words on the page the keys go to, else in the conversation.
    private var searchable: (@MainActor () -> Void)? {
        guard let (session, machine, ref) = open else { return nil }
        let inSight = columns.inSight
        var pages = inSight
        if case .screen(let front) = front, inSight.contains(front) { pages.append(front) }
        for page in pages.reversed() {
            switch page {
            case .files: return { self.findFile() }
            case .page:
                guard let find = readPage?.web?.findInteraction else { continue }
                return { find.presentFindNavigator(showingReplace: false) }
            case .subagent:
                let state = open(ref, on: machine).state(of: page) { SubagentState() }
                return { state.search.isOpen = true }
            case .session(ref) where session.chat:
                let search = open(ref, on: machine).search
                return { search.isOpen = true }
            default: continue
            }
        }
        return nil
    }

    var canSearch: Bool { searchable != nil }

    func search() { searchable?() }

    // MARK: - Going back

    /// A session alone leads nowhere else while the list stands beside it.
    var canGoBack: Bool {
        columns.isOne ? !path.isEmpty : path.count > 1 || path.first?.isSession == false
    }

    /// In the page first, as long as that leads back.
    func goBack() {
        if let page = readPage, page.canGoBack { return page.goBack() }
        if canGoBack { path.removeLast() }
    }

    var hasBeside: Bool {
        path.firstIndex(where: \.isSession).map { $0 + 1 < path.count } ?? false
    }

    /// Closes what was opened from the session.
    func closeBeside() {
        guard let at = path.firstIndex(where: \.isSession) else { return }
        path = Array(path[...at])
    }

    /// What `Esc` does, where no terminal and no input method has it: one step
    /// back. It never touches what is written.
    func escape() {
        if peeks {
            peeks = false
            return
        }
        guard let (session, machine, ref) = open else { return goBack() }
        let opened = open(ref, on: machine)
        let conversation = Screen.session(ref)
        if columns.inSight.contains(conversation) {
            let written = draft(for: ref).text
            if AgentView.isCommand(written), opened.declined != written {
                opened.declined = written
                return
            }
            if opened.search.isOpen {
                opened.search.isOpen = false
                return call(.screen(conversation))
            }
        }
        if path.last == .files(ref) {
            let files = opened.state(of: .files(ref)) { FilesState() }
            if files.searches {
                files.searches = false
                return
            }
            if files.opened != nil {
                files.opened = nil
                return
            }
        }
        if path.last != conversation {
            goBack()
            return call(.screen(conversation))
        }
        guard session.chat else { return }
        if !(UIResponder.first is MessageField.Field) {
            call(.screen(conversation))
        } else if controlled, session.isInTurn(opened.live.state) {
            Task {
                do { try await machine.stop(session: ref.session) } catch {
                    draft(for: ref).problem = error.userMessage
                }
            }
        }
    }

    // MARK: - From column to column

    private var fronts: [Front] {
        (columns.showsList || peeks ? [.list] : []) + columns.inSight.map(Front.screen)
    }

    func canGo(_ way: Int) -> Bool { beside(way) != nil }

    private func beside(_ way: Int) -> Front? {
        let fronts = fronts
        let at = (fronts.firstIndex(of: front) ?? fronts.count - 1) + way
        return fronts.indices.contains(at) ? fronts[at] : nil
    }

    func go(_ way: Int) {
        guard let front = beside(way) else { return }
        if self.front == .list { peeks = false }
        call(front)
    }

    /// Has the keys go there. What has no text to write in leaves the keyboard
    /// without a place, so that nothing is written into another column.
    func call(_ front: Front) {
        UIResponder.first?.resignFirstResponder()
        self.front = front
        called = front
    }
}

extension UIResponder {
    private static weak var found: UIResponder?

    /// What the keyboard writes into.
    static var first: UIResponder? {
        found = nil
        UIApplication.shared.sendAction(#selector(isFirst), to: nil, from: nil, for: nil)
        return found
    }

    @objc private func isFirst() { UIResponder.found = self }
}

/// The place of something one writes in among the columns.
struct Keys {
    let model: AppModel
    let front: Front
}

extension View {
    /// Takes the keyboard when its keys are to go here, and says when it has it.
    func takesKeys(_ keys: Keys?, has: Bool, take: @escaping () -> Void) -> some View {
        onChange(of: keys?.model.called, initial: true) {
            guard let keys, keys.model.called == keys.front else { return }
            keys.model.called = nil
            take()
        }
        .onChange(of: has) { _, has in
            if has, let keys { keys.model.front = keys.front }
        }
    }
}
