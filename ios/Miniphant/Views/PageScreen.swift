import HubSession
import MphantFFI
import PageRules
import SwiftUI
import UIKit

// MARK: - The words that lead to a page

private struct PageLinksKey: EnvironmentKey {
    static let defaultValue: PageLinks? = nil
}

extension EnvironmentValues {
    /// Where the words on a session's screen lead; `nil` anywhere else.
    var pageLinks: PageLinks? {
        get { self[PageLinksKey.self] }
        set { self[PageLinksKey.self] = newValue }
    }
}

extension View {
    /// Opens the pages that links in here lead to in the app, and all others where they
    /// belong.
    func opensPages(_ links: PageLinks?) -> some View {
        environment(\.pageLinks, links)
            .environment(
                \.openURL,
                OpenURLAction { url in
                    if let links, let place = links.place(of: url.absoluteString) {
                        links.open(place)
                        return .handled
                    }
                    return url.scheme == nil ? .discarded : .systemAction
                })
    }
}

extension AttributedString {
    /// Draws what names a page as a link to it. `code`: all of it is a name or a command,
    /// and no output.
    mutating func name(_ links: PageLinks?, code: Bool = false) {
        guard let links else { return }
        for page in links.named(in: String(characters), code: code) {
            let start = characters.index(startIndex, offsetBy: page.range.lowerBound)
            let end = characters.index(start, offsetBy: page.range.count)
            self[start..<end].link = page.link
            self[start..<end].underlineStyle = .single
        }
    }
}

/// A text as it is, its addresses of the session's machine as links.
struct LinkedText: View {
    private let text: String
    @Environment(\.pageLinks) private var links
    @Environment(\.palette) private var palette

    init(_ text: String) { self.text = text }

    var body: some View {
        var words = AttributedString(text)
        words.name(links)
        return Text(words).tint(Color(hex: palette.accent))
    }
}

// MARK: - The page

/// The page that is open, under a thin head. Its web view lives longer than this, and is
/// only put on show here.
struct PageScreen: View {
    let model: AppModel
    let machine: HubSession
    let session: Session
    /// How often it was told of.
    @ViewState private var takes = 0
    @Environment(\.column) private var column

    private struct Due: Equatable {
        let at: Date?
        let isOn: Bool
    }

    private var ref: SessionRef { SessionRef(machine: machine.id, session: session.id) }
    private var connected: Bool { machine.state == .connected }

    var body: some View {
        if let page = model.openPage, page.session == ref {
            content(page)
        } else {
            Color.clear.page(session.name, back: .x)
        }
    }

    private func content(_ page: OpenPage) -> some View {
        let isHere = page.state == .here
        let name = page.title ?? page.place.short
        let status = connected ? nil : model.stateText(of: machine)
        return ZStack {
            if let web = page.web {
                PageHost(web: web) { model.front = .screen(.page(ref)) }
                    .takesKeys(Keys(model: model, front: .screen(.page(ref))), has: false) {
                        _ = web.becomeFirstResponder()
                    }
                    .frame(maxWidth: page.width == .phone ? OpenPage.phoneWidth : .infinity)
                    .overlay { if page.width == .phone { sides } }
                    .opacity(isHere ? 1 : 0)
                    .accessibilityHidden(!isHere)
                    // The web view minds the keyboard and the edge itself.
                    .ignoresSafeArea(edges: .bottom)
            }
            if !isHere { NoPage(model: model, machine: machine, page: page) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .topLeading) { ProgressLine(page: page) }
        .background {
            GeometryReader { area in
                Color.clear.onChange(of: area.size.width, initial: true) { page.room = $1 }
            }
        }
        .task(id: Due(at: page.due, isOn: model.active && connected && machine.showsPages)) {
            guard model.active, connected, machine.showsPages, let due = page.due else { return }
            try? await Task.sleep(for: .seconds(max(due.timeIntervalSinceNow, 0)))
            if !Task.isCancelled { page.load() }
        }
        .page(back: .x, swipe: page.canGoBack ? { page.goBack() } : nil) {
            PageTitle(
                name: name, detail: status ?? (name == page.place.short ? nil : page.place.short))
        }
        .toolbar {
            HeaderItem(.topBarTrailing) { buttons(page) }
        }
        .asks(page)
        .sensoryFeedback(.success, trigger: takes)
    }

    private func buttons(_ page: OpenPage) -> some View {
        Capsules {
            // Elsewhere there is the swipe, and less room.
            if page.canGoBack, column?.isWide == true {
                IconButton(.arrowLeft, "Back in the page", size: 20) { page.goBack() }
            }
            IconButton(.refresh, "Reload", size: 20) { page.reload() }
            if machine.control, model.agent(for: ref) != nil {
                IconButton(.messageSquare, "Tell the agent", size: 20) {
                    takes += 1
                    Task { await model.tell(of: page) }
                }
                .disabled(page.state != .here)
            }
            PageMenu(model: model, page: page)
        }
    }

    /// The lines beside a page as wide as a phone.
    private var sides: some View {
        HStack {
            Hairline(vertical: true)
            Spacer()
            Hairline(vertical: true)
        }
        .allowsHitTesting(false)
    }
}

/// What is needed less than the buttons beside it.
private struct PageMenu: View {
    let model: AppModel
    let page: OpenPage

    var body: some View {
        Menu {
            Button("Back", symbol: .arrowLeft) { page.goBack() }.disabled(!page.canGoBack)
            Button("Forward", symbol: .arrowRight) { page.goForward() }
                .disabled(!page.canGoForward)
            Section {
                let width = model.width(for: page)
                Toggle(
                    isOn: Binding {
                        page.width == width
                    } set: {
                        page.lay($0 ? width : .own)
                    }
                ) {
                    if width == .phone {
                        Label("As on a phone", symbol: .smartphone)
                    } else {
                        Label("As on a computer", symbol: .monitor)
                    }
                }
                Button("Copy the address", symbol: .copy) {
                    UIPasteboard.general.string = page.place.address
                }
                if case .file(let path, _) = page.place {
                    Button("Source", symbol: .codeXml) { model.showSource(path, of: page.session) }
                }
            }
        } label: {
            IconSpot(symbol: .ellipsis)
        }
        .menuOrder(.fixed)
        .plainMenu()
        .accessibilityLabel("Actions for \(page.title ?? page.place.short)")
    }
}

/// How far a page has come, along the top of it.
private struct ProgressLine: View {
    let page: OpenPage
    /// Before the machine has answered there is nothing to measure.
    private static let begun = 0.05

    var body: some View {
        if let progress = page.progress ?? (page.state == .loading ? 0 : nil) {
            GeometryReader { area in
                Rectangle().fill(Theme.secondary)
                    .frame(width: area.size.width * max(progress, Self.begun), height: 2)
                    .animation(.easeOut(duration: 0.2), value: progress)
            }
            .frame(height: 2)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }
}

/// What stands in the page's place while there is none.
private struct NoPage: View {
    let model: AppModel
    let machine: HubSession
    let page: OpenPage

    var body: some View {
        Group {
            if machine.isTooOldForPages {
                EmptyPage(
                    symbol: .globe,
                    title: "Update Miniphant on \(model.name(of: machine)) to open this page here."
                ) { EmptyView() }
            } else if !machine.control {
                EmptyPage(
                    symbol: .globe,
                    title: "To open pages here, connect again with a code for May type."
                ) { EmptyView() }
            } else if machine.state != .connected {
                ConnectionLine(
                    state: model.stateText(of: machine), connecting: machine.state == .connecting
                )
                .frame(maxHeight: .infinity, alignment: .top)
            } else {
                trouble
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.background)
    }

    @ViewBuilder
    private var trouble: some View {
        switch page.state {
        case .loading, .here: Color.clear
        case .silent:
            EmptyPage(
                symbol: .globe, title: "Nothing answers at \(page.place.shortOrigin)."
            ) {
                VStack(spacing: Space.x8) {
                    if model.agent(for: page.session) != nil {
                        Button("Ask the agent to start it") { model.askToStart(page) }
                            .buttonStyle(.pill(.primary))
                    }
                    again
                }
            }
        case .missing: loadsAgain(String(localized: "The machine did not send it."))
        case .refused(let why): loadsAgain(why)
        case .stopped: loadsAgain(String(localized: "The page stopped."))
        }
    }

    private func loadsAgain(_ why: String) -> some View {
        EmptyPage(symbol: .globe, title: "Load it again?", detail: why) { again }
    }

    private var again: some View {
        Button("Try again") { page.reload() }.buttonStyle(.pill)
    }
}

/// Puts the one web view where the page is on show.
private struct PageHost: UIViewRepresentable {
    let web: PageWebView
    let touched: () -> Void

    func makeUIView(context: Context) -> Place { Place() }

    func updateUIView(_ place: Place, context: Context) {
        web.onTouch = touched
        place.show(web)
    }

    /// The web view goes to the one that came on screen last: while one column takes the
    /// turn of another, both are there for a moment.
    final class Place: UIView {
        private var web: UIView?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil { take() }
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            if let web, web.superview === self { web.frame = bounds }
        }

        func show(_ web: UIView) {
            guard self.web !== web else { return }
            if let old = self.web, old.superview === self { old.removeFromSuperview() }
            self.web = web
            if window != nil { take() }
        }

        private func take() {
            guard let web else { return }
            web.frame = bounds
            addSubview(web)
        }
    }
}

// MARK: - What a script asks

private struct Asks: ViewModifier {
    let page: OpenPage
    @ViewState private var text = ""

    func body(content: Content) -> some View {
        let asks = page.asks
        content
            .alert(
                "\(page.place.shortOrigin) says",
                isPresented: Binding {
                    page.asks != nil
                } set: {
                    if !$0 { page.answer(nil) }
                },
                presenting: asks
            ) { asks in
                if asks.given != nil { TextField("Your answer", text: $text) }
                Button("OK") { page.answer(asks.given == nil ? "" : text) }
                if asks.isChoice { Button("Cancel", role: .cancel) { page.answer(nil) } }
                if asks.isAgain {
                    Button("Quiet until it loads again") { page.answer(nil, quiet: true) }
                }
            } message: {
                Text(verbatim: $0.says)
            }
            .onChange(of: asks?.id) { text = asks?.given ?? "" }
    }
}

extension View {
    /// Says what a script of the page says, with the page's name over it.
    fileprivate func asks(_ page: OpenPage) -> some View { modifier(Asks(page: page)) }
}

// MARK: - The ways to it

/// Keeps what the programs of a session serve up to date, as often as the agent comes to
/// rest while its conversation is on show.
private struct WatchesPages: ViewModifier {
    let model: AppModel
    let open: OpenSession
    let session: Session

    /// How often a program that says nothing yet is asked again, each time later.
    private static let tries = 4

    private struct Asking: Equatable {
        let works: Bool
        let isOn: Bool
    }

    func body(content: Content) -> some View {
        let isOn =
            model.active && open.machine.state == .connected && open.machine.showsPages
        let works = session.status == .working
        content.task(id: Asking(works: works, isOn: isOn)) {
            // A turn that begins has changed nothing yet.
            guard isOn, !works || open.served.isEmpty else { return }
            for tries in 0..<Self.tries {
                try? await Task.sleep(for: .seconds(3 * tries))
                guard !Task.isCancelled,
                    let now = try? await open.machine.pages(session: session.id)
                else { return }
                open.served = now.filter { !$0.silent }
                if !now.contains(where: \.silent) { return }
            }
        }
    }
}

extension View {
    func watchesPages(of session: Session, _ open: OpenSession, _ model: AppModel) -> some View {
        modifier(WatchesPages(model: model, open: open, session: session))
    }
}

/// Quiet marks over the composer: the page that was left to write about it, and what else
/// is served for the session.
struct PageChips: View {
    let model: AppModel
    let open: OpenSession

    private var page: OpenPage? {
        model.openPage.flatMap { $0.session == open.ref ? $0 : nil }
    }

    var body: some View {
        let origin = page?.place.origin
        let isSeen = model.pageInSight != nil
        let others = open.served.filter { $0.place.origin != origin }
        if page != nil && !isSeen || !others.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: Space.x8) {
                    if let page, !isSeen {
                        chip(page.title ?? page.place.short) {
                            model.showPage(of: open.ref, from: .session(open.ref))
                        }
                    }
                    ForEach(others, id: \.port) { one in
                        chip(one.title ?? one.place.short) {
                            model.open(one.place, of: open.ref, from: .session(open.ref))
                        }
                    }
                }
                .padding(.horizontal, Space.x16)
            }
        }
    }

    private func chip(_ name: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: Space.x6) {
                Icon(.globe, size: 14)
                Text(verbatim: name).type(.caption).lineLimit(1).frame(maxWidth: 240)
                    .fixedSize()
            }
            .foregroundStyle(Theme.secondary)
            .padding(.horizontal, Space.x12)
            .frame(minHeight: Size.control)
            .background(Theme.fill, in: Capsule())
            // As tall as a finger needs.
            .padding(.vertical, Space.x8)
            .contentShape(Rectangle())
            .padding(.vertical, -Space.x8)
        }
        .buttonStyle(.plain)
        .answersPointer(Capsule())
        .accessibilityLabel("Open \(name)")
    }
}

/// The pages there are, to choose from or to type one: a port, an address or the path of a
/// file. The session's own come first, and of its files those that are changed.
struct PagesSheet: View {
    let machine: HubSession
    let session: Session
    let takesKeyboard: Bool
    let open: (PagePlace) -> Void
    @Environment(\.dismiss) private var dismiss
    @ViewState private var query = ""
    @ViewState private var here: [Page] = []
    @ViewState private var others: [Page] = []
    @ViewState private var files: [String] = []
    /// All of it was asked for.
    @ViewState private var isWhole = false
    @ViewState private var failure: String?

    private enum Offer: Identifiable {
        case typed(PagePlace)
        case served(Page)
        case file(String)
        case header(String)
        case nothing

        var id: String {
            switch self {
            case .typed: "typed"
            case .served(let page): "port \(page.port)"
            case .file(let path): "file \(path)"
            case .header(let name): "header \(name)"
            case .nothing: "nothing"
            }
        }

        var place: PagePlace? {
            switch self {
            case .typed(let place): place
            case .served(let page): page.place
            case .file(let path): .file(path)
            case .header, .nothing: nil
            }
        }
    }

    private var offers: [Offer] {
        let asked = query.trimmingCharacters(in: .whitespaces)
        func fits(_ words: String?...) -> Bool {
            asked.isEmpty || words.contains { $0?.localizedCaseInsensitiveContains(asked) == true }
        }
        func fits(_ page: Page) -> Bool { fits(page.title, page.program, page.place.address) }
        let typed = PagePlace(link: asked, folder: session.cwd).map(Offer.typed)
        let others = others.filter(fits)
        let files = files.filter { fits($0) }
        let all =
            [typed].compactMap { $0 } + here.filter(fits).map(Offer.served)
            + (others.isEmpty ? [] : [.header(String(localized: "Other pages"))])
            + others.map(Offer.served)
            + (files.isEmpty ? [] : [.header(String(localized: "Files"))])
            + files.map(Offer.file)
        return all.isEmpty ? [.nothing] : all
    }

    var body: some View {
        let offers = offers
        VStack(spacing: Space.x8) {
            SheetHeader(title: String(localized: "Pages"), close: { dismiss() }) {
                Icon(.globe).foregroundStyle(Theme.secondary)
            }
            FieldBox(
                placeholder: "Search, or type a port or an address", text: $query, searches: true,
                takesKeyboard: takesKeyboard,
                submit: { if let first = offers.lazy.compactMap(\.place).first { choose(first) } }
            )
            .padding(.horizontal, Space.x16)
            RowList(rows: offers, margins: UIEdgeInsets(top: 0, left: 0, bottom: 24, right: 0)) {
                row($0)
            }
        }
        .sheetPage(detents: [.medium, .large])
        .task { await ask() }
    }

    @ViewBuilder
    private func row(_ offer: Offer) -> some View {
        switch offer {
        case .typed(let place):
            button(place, .arrowRight, String(localized: "Open \(place.short)"), nil)
        case .served(let page):
            let about =
                here.contains { $0.port == page.port }
                ? nil : page.session.flatMap { machine.session(id: $0)?.name }
            button(
                page.place, .globe, page.title ?? page.place.short,
                [page.title == nil ? nil : page.place.short, about ?? page.program]
                    .compactMap { $0 }.joined(separator: " · "))
        case .file(let path):
            let folder = (path as NSString).deletingLastPathComponent
            button(
                .file(path), .file(path), (path as NSString).lastPathComponent,
                folder.isEmpty ? nil : folder)
        case .header(let name):
            SectionHeader(name).padding(.horizontal, Space.x16).padding(.top, Space.x12)
        case .nothing:
            if let failure {
                ErrorLine(text: failure).padding(Space.x16)
            } else if !isWhole {
                LoadingLine(text: "Asking the machine…").padding(Space.x16)
            } else if query.isEmpty {
                EmptyLine(text: "Ask the agent to show its page: it appears here.")
            } else {
                EmptyLine(text: "No matches")
            }
        }
    }

    private func button(_ place: PagePlace, _ symbol: Symbol, _ name: String, _ detail: String?)
        -> some View
    {
        Button {
            choose(place)
        } label: {
            Row(symbol: symbol, name: name, detail: detail)
        }
        .buttonStyle(.plain)
    }

    private func choose(_ place: PagePlace) {
        dismiss()
        open(place)
    }

    private func ask() async {
        do {
            here = try await machine.pages(session: session.id)
            let own = Set(here.map(\.port))
            others = try await machine.pages(session: nil).filter { !own.contains($0.port) }
            let changed: Set<String> =
                session.repo == nil
                ? []
                : Set(try await machine.changes(session: session.id, turn: nil).files.map(\.path))
            let found = try await machine.findFiles(".htm", session: session.id).files
                .filter { PagePlace(link: $0, folder: nil)?.isFile == true }
            files = found.filter(changed.contains) + found.filter { !changed.contains($0) }
            isWhole = true
        } catch {
            if !Task.isCancelled { failure = error.userMessage }
        }
    }
}
