import Foundation
import HubSession
import MphantFFI
import PageRules
import SwiftUI

// Pages: what programs of a session's machine serve there on its loopback, and the
// HTML files in the session's folder. `OpenPage` has the web view.

/// What a page shows, by the name it has at its machine.
enum PagePlace: Hashable {
    /// Served by a program at this address.
    case served(String)
    /// An HTML file of the session's folder, and what follows it in the address: `#3`.
    case file(String, at: String = "")

    /// Where a link leads, or what the user typed; `nil` when that is no page.
    init?(link: String, folder: String?) {
        switch pageLink(link: link, folder: folder) {
        case .page(let address): self = .served(address)
        case .file(let path):
            let mark = link.lastIndex(of: "#")
            // A name may have such a sign in it itself.
            let isPlace = mark.map { pageLink(link: String(link[..<$0]), folder: folder) != nil }
            self = .file(path, at: isPlace == true ? String(link[mark!...]) : "")
        case nil: return nil
        }
    }

    /// Where a web view is that has `url`. `leads` has what each address of this device
    /// is at the machine, up to the port (`PageWay.origin`): empty for files.
    init?(_ url: URL, leads: [String: String]) {
        guard let origin = PageWay.origin(of: url), let host = url.host() else { return nil }
        let (here, rest) = Self.split(url.absoluteString)
        guard let there = leads[origin] else {
            guard PageWay.isLoopback(host), ["http", "https"].contains(url.scheme) else {
                return nil
            }
            self = .served(here + rest)
            return
        }
        guard there.isEmpty else {
            self = .served(there + rest)
            return
        }
        let end = rest.firstIndex(of: "#") ?? rest.endIndex
        // What the first address asks with is the key to the files, and no part of it.
        let path = rest[..<end].prefix { $0 != "?" }.drop { $0 == "/" }
        let named = path.isEmpty || path.hasSuffix("/") ? path + "index.html" : path
        self = .file(
            String(named).removingPercentEncoding ?? String(named), at: String(rest[end...]))
    }

    /// As the agent is told.
    var address: String {
        switch self {
        case .served(let address):
            let (origin, rest) = Self.split(address)
            return rest == "/" ? origin : address
        case .file(let path, let at): return path + at
        }
    }

    /// As one reads it: `http://` says nothing.
    var short: String {
        address.hasPrefix("http://") ? String(address.dropFirst(7)) : address
    }

    /// The program that serves it: `http://localhost:5173`.
    var origin: String {
        switch self {
        case .served(let address): Self.split(address).origin
        case .file: address
        }
    }

    /// The same as one reads it.
    var shortOrigin: String {
        origin.hasPrefix("http://") ? String(origin.dropFirst(7)) : origin
    }

    var isFile: Bool { if case .file = self { true } else { false } }

    private static func split(_ address: String) -> (origin: String, rest: String) {
        let host = address.range(of: "://")?.upperBound ?? address.startIndex
        let end = address[host...].firstIndex { "/?#".contains($0) } ?? address.endIndex
        return (String(address[..<end]), String(address[end...]))
    }
}

extension Page {
    var place: PagePlace { .served(pageAddress(page: self)) }
}

/// What the user has written, and behind it a page.
enum PageWords {
    /// The most of a page's text that is quoted.
    private static let most = 2000

    /// `draft` with what was `selected` in a page and its `address`, to write on.
    static func telling(_ draft: String, of address: String, selected: String) -> String {
        let quote = selected.trimmingCharacters(in: .whitespacesAndNewlines).prefix(most)
        let lines = quote.split(separator: "\n", omittingEmptySubsequences: false)
            .map { "> \($0)" }.joined(separator: "\n")
        // A second picture of the same page.
        let isSaid = draft.split(whereSeparator: \.isWhitespace).contains { $0 == address }
        return joined([draft, quote.isEmpty ? "" : lines, isSaid ? "" : address]) + " "
    }

    /// The same with a sentence of its own.
    static func adding(_ words: String, to draft: String) -> String { joined([draft, words]) }

    private static func joined(_ parts: [String]) -> String {
        parts.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
            .joined(separator: "\n\n")
    }
}

/// Where what is written on a screen leads to pages of the session it belongs to, whose
/// files are in `folder`. With `names` what only names one leads there, too, and not just
/// a link to the machine itself, which leads nowhere else.
struct PageLinks {
    let folder: String?
    let names: Bool
    let open: @MainActor (PagePlace) -> Void

    func place(of link: String) -> PagePlace? {
        let place = PagePlace(link: link, folder: folder)
        return names || place?.isFile == false ? place : nil
    }

    /// The pages `text` names, each by its characters.
    func named(in text: String, code: Bool) -> [(range: Range<Int>, link: URL)] {
        names ? pagesNamed(in: text, code: code) : []
    }

    /// The same, but whatever is over the screen goes away first.
    func leaving(_ leave: @escaping @MainActor () -> Void) -> PageLinks {
        PageLinks(folder: folder, names: names) {
            leave()
            open($0)
        }
    }
}

extension HubSession {
    /// The first hubs that lead to pages.
    private static let leads: UInt32 = 24

    /// This device may see its pages, now or once it is there again.
    var showsPages: Bool { control && hubProtocol >= Self.leads }

    /// It has pages for this device as soon as it is updated.
    var isTooOldForPages: Bool { hubProtocol > 0 && hubProtocol < Self.leads }
}

extension AppModel {
    /// Where the texts on a screen of a session lead.
    func links(on screen: Screen, of session: Session, on machine: HubSession) -> PageLinks {
        PageLinks(folder: session.cwd, names: machine.showsPages) { [weak self] place in
            self?.open(
                place, of: SessionRef(machine: machine.id, session: session.id), from: screen)
        }
    }

    /// Opens a page of a session. There is one at a time, with one web view, which goes on
    /// when it is led elsewhere.
    func open(_ place: PagePlace, of ref: SessionRef, from screen: Screen) {
        guard let machine = machine(id: ref.machine) else { return }
        if openPage?.session != ref {
            openPage?.close()
            openPage = OpenPage(place, of: ref, on: machine, store: pageStore(of: ref.machine))
        } else {
            openPage?.open(place)
        }
        showPage(of: ref, from: screen)
    }

    /// Shows the page that was left, as it was.
    func showPage(of ref: SessionRef, from screen: Screen) {
        open(.page(ref), from: screen)
        call(.screen(.page(ref)))
    }

    /// The page that is in sight.
    var pageInSight: OpenPage? {
        openPage.flatMap { columns.inSight.contains(.page($0.session)) ? $0 : nil }
    }

    /// What a page can be laid out like instead: where there is little room like one on a
    /// computer, else like one on a phone.
    func width(for page: OpenPage) -> PageWidth {
        if page.width != .own { return page.width }
        return Columns.hasRoom(window) && page.room >= Self.roomy ? .phone : .computer
    }

    private static let roomy: CGFloat = 600

    /// Shows what a page is written as.
    func showSource(_ path: String, of ref: SessionRef) {
        guard let machine = machine(id: ref.machine) else { return }
        let screen = Screen.files(ref)
        open(screen, from: .session(ref))
        let files = open(ref, on: machine).state(of: screen) { FilesState() }
        files.searches = false
        files.path = (path as NSString).deletingLastPathComponent
        files.opened = FilesState.Opened(path: path)
    }

    /// The agent that is told of a page: its session's, or for a shell the one it stands
    /// beside.
    func agent(for ref: SessionRef) -> SessionRef? {
        let sessions = path.compactMap { if case .session(let one) = $0 { one } else { nil } }
        return ([ref] + sessions.reversed()).first {
            $0.machine == ref.machine && session($0)?.chat == true
        }
    }

    /// Puts what is seen of the page into the message to its agent, with its address and
    /// what is selected in it. The user goes on in the field.
    func tell(of page: OpenPage) async {
        guard let ref = agent(for: page.session), let machine = machine(id: ref.machine),
            machine.control
        else { return }
        let (picture, selected) = await page.capture()
        let draft = draft(for: ref)
        draft.text = PageWords.telling(draft.text, of: page.place.address, selected: selected)
        if let picture { draft.attach(picture, to: machine.id, upload: machine.upload) }
        write(to: ref)
    }

    /// Writes to the agent that its program is to be started; the user sends it.
    func askToStart(_ page: OpenPage) {
        guard let ref = agent(for: page.session) else { return }
        let words = String(localized: "Start the server for \(page.place.origin) again.")
        let draft = draft(for: ref)
        draft.text = PageWords.adding(words, to: draft.text)
        write(to: ref)
    }

    /// Goes to the field of a conversation. The page that covers it waits there.
    private func write(to ref: SessionRef) {
        let conversation = Screen.session(ref)
        if !columns.inSight.contains(conversation), let at = path.lastIndex(of: conversation) {
            openPage?.waits = true
            // At once: a keyboard that comes while the page slides away covers the field.
            var change = Transaction()
            change.disablesAnimations = true
            withTransaction(change) { path = Array(path[...at]) }
        }
        call(.screen(conversation))
    }
}
