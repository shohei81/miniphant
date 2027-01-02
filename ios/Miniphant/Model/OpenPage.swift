import HubSession
import MphantFFI
import Observation
import PageRules
import UIKit
import WebKit

/// What a script of a page says or asks, until the user answers it.
struct PageAsks: Identifiable {
    let id = UUID()
    let says: String
    /// For a text of the user's: what stands there at first.
    var given: String?
    var isChoice = false
    /// It is not the first: the user can have quiet.
    let isAgain: Bool
}

/// How wide a page is laid out.
enum PageWidth {
    /// As its column is.
    case own
    case phone, computer
}

/// The one page that is open: a web view, and the way from it to the page's machine. It
/// outlives the screen that shows it, so that a page that changes its column, or is left
/// to write about it, is as it was. Out of sight it ends after a while, and comes back at
/// the same place.
///
/// What a page is made of is not trusted: it gets no permission, no way into the app, and
/// no window but this one. What it keeps is its machine's alone, and is gone with the app.
@MainActor
@Observable
final class OpenPage: NSObject {
    enum State: Equatable {
        case loading, here
        /// Nothing answers there; it is tried again.
        case silent
        /// The session has no such file.
        case missing
        case refused(String)
        /// What shows pages ended twice in a row.
        case stopped
    }

    let session: SessionRef
    private(set) var place: PagePlace
    private(set) var title: String?
    private(set) var state = State.loading
    /// When it is to be loaded, for the first time or again.
    private(set) var due: Date? = .now
    /// How much of it is there, while it loads.
    private(set) var progress: Double?
    private(set) var canGoBack = false
    private(set) var canGoForward = false
    private(set) var width = PageWidth.own
    /// How wide the column is that it is in.
    var room: CGFloat = 0
    private(set) var web: PageWebView?
    private(set) var asks: PageAsks?
    /// It was left to write to the agent, and leads on from the conversation.
    var waits = false

    static let phoneWidth: CGFloat = 390
    /// Out of sight it stays as it is for so long: enough to choose a file, to answer a
    /// message, to write to the agent.
    private static let rests: TimeInterval = 10 * 60
    /// How soon a page of files may load again.
    private static let reloads: TimeInterval = 1

    @ObservationIgnored private let machine: HubSession
    @ObservationIgnored private let store: WKWebsiteDataStore
    /// Keeps the ways to the machine open.
    @ObservationIgnored private var door: PageDoor?
    @ObservationIgnored private var loading: Task<Void, Never>?
    @ObservationIgnored private var resting: Task<Void, Never>?
    @ObservationIgnored private var watched: [NSKeyValueObservation] = []
    /// Where the page was led on this device, up to the port.
    @ObservationIgnored private var led: String?
    /// What that and all before it are at the machine: empty for files.
    @ObservationIgnored private var leads: [String: String] = [:]
    /// A page has begun to come, and nothing of it is there.
    @ObservationIgnored private var pending = false
    @ObservationIgnored private var loaded = Date.distantPast
    /// Since when nothing answers.
    @ObservationIgnored private var silent: Date?
    /// Since when nobody sees it.
    @ObservationIgnored private var left: Date? = .now
    @ObservationIgnored private var isConnected = true
    /// When what shows it ended last.
    @ObservationIgnored private var ended = Date.distantPast
    /// How far down the user was, and where to go once the page is there again.
    @ObservationIgnored private var above = CGPoint.zero
    @ObservationIgnored private var returns: CGPoint?
    /// Where the user was before the page went to its top, and when that was.
    @ObservationIgnored private var jumped = (from: CGPoint.zero, at: Date.distantPast)
    /// A file that is not where it was named was looked for.
    @ObservationIgnored private var sought = false
    @ObservationIgnored private var answering: CheckedContinuation<String?, Never>?
    /// How often it has asked, and that the user wants no more of it.
    @ObservationIgnored private var asked = 0
    @ObservationIgnored private var silenced = false
    /// The session as it was heard of last.
    @ObservationIgnored private var known: Session?

    /// `store`: what the pages of this machine share.
    init(
        _ place: PagePlace, of session: SessionRef, on machine: HubSession,
        store: WKWebsiteDataStore
    ) {
        self.place = place
        self.session = session
        self.machine = machine
        self.store = store
        known = machine.session(id: session.session)
        super.init()
    }

    /// Leads it elsewhere. It can go back to what it had.
    func open(_ place: PagePlace) {
        if place == self.place, state == .here { return }
        lead(to: place)
    }

    private func lead(to place: PagePlace) {
        if place != self.place { title = nil }
        self.place = place
        state = .loading
        (silent, returns, sought) = (nil, nil, false)
        (asked, silenced) = (0, false)
        due = .now
    }

    /// Lets go of all of it.
    func close() {
        resting?.cancel()
        rest()
    }

    // MARK: - In sight, and out of it

    /// Somebody sees it, or nobody does any more.
    func seen(_ on: Bool) {
        guard on != (left == nil) else { return }
        resting?.cancel()
        guard on else {
            answer(nil)
            left = .now
            resting = Task { [weak self] in
                try? await Task.sleep(for: .seconds(Self.rests))
                if !Task.isCancelled { self?.rest() }
            }
            return
        }
        // Nothing runs while iOS has the app asleep.
        if let left, left.timeIntervalSinceNow < -Self.rests { rest() }
        left = nil
        waits = false
    }

    /// Its machine is there again, or not any more. While the app was asleep iOS may have
    /// taken its ports away: they are opened again, and the page goes on with what it has.
    func connection(_ on: Bool) {
        defer { isConnected = on }
        guard on, !isConnected, web != nil, state == .here else { return }
        let place = place
        Task { _ = try? await reach(place) }
    }

    /// Ends the web view and the way to the machine. It is loaded again when it is seen.
    private func rest() {
        loading?.cancel()
        if state == .here { returns = above }
        drop()
        door = nil
        (led, leads) = (nil, [:])
        state = .loading
        due = .now
    }

    private func drop() {
        answer(nil)
        watched = []
        web?.navigationDelegate = nil
        web?.uiDelegate = nil
        web?.stopLoading()
        web?.removeFromSuperview()
        web = nil
        (pending, progress) = (false, nil)
        (canGoBack, canGoForward) = (false, false)
    }

    /// A page of files loads again when they changed, and once the agent has ended a turn.
    func hears(_ session: Session) {
        defer { known = session }
        guard place.isFile, let known, state == .here || state == .missing else { return }
        let isThrough = known.status == .working && session.status != .working
        if known.changes != session.changes || isThrough {
            sought = false
            due = max(.now, loaded + Self.reloads)
        }
    }

    // MARK: - Loading

    func reload() {
        silent = nil
        due = .now
    }

    func goBack() { web?.goBack() }
    func goForward() { web?.goForward() }

    func lay(_ width: PageWidth) {
        self.width = width
        if let web { dress(web) }
        // Not as a reload, which would keep how near it was.
        lead(to: place)
    }

    /// Opens the way to a page, and says where it is on this device.
    private func reach(_ place: PagePlace) async throws -> String {
        let door = try machine.pageDoor()
        self.door = door
        switch place {
        case .served(let address): return try await door.address(link: address)
        case .file(let path, let at):
            return try await door.file(session: session.session, path: path) + at
        }
    }

    /// Loads what is `due`. What is there stays until the new one comes.
    func load() {
        due = nil
        loading?.cancel()
        let place = place
        loading = Task {
            do {
                let address = try await reach(place)
                guard !Task.isCancelled, let url = URL(string: address) else { return }
                go(to: url, for: place)
            } catch {
                guard !Task.isCancelled else { return }
                switch error {
                // The app knows that this device may have pages: what a machine refuses
                // then is a port where nobody answers.
                case HubError.Refused(let why): fails(place.isFile ? .refused(why) : .silent)
                // The machine went away meanwhile: it is waited for.
                default: due = .now + 2
                }
            }
        }
    }

    private func go(to url: URL, for place: PagePlace) {
        let web = web ?? make()
        let origin = PageWay.origin(of: url)
        led = origin
        if let origin { leads[origin] = place.isFile ? "" : place.origin }
        (asked, silenced) = (0, false)
        if state == .here, let now = web.url, PageWay.origin(of: now) == origin {
            web.reload()
        } else {
            web.load(URLRequest(url: url))
        }
    }

    private func fails(_ state: State) {
        self.state = state
        loaded = .now
        guard state == .silent else { return }
        let since = silent ?? .now
        silent = since
        // Soon at first, as it may be starting.
        due = .now + (since.timeIntervalSinceNow > -60 ? 2 : 10)
    }

    private func came() {
        pending = false
        state = .here
        loaded = .now
        silent = nil
        say()
    }

    /// Agents name a file without its folder.
    private func seek() {
        guard case .file(let path, let at) = place, !sought else { return fails(.missing) }
        sought = true
        Task {
            let name = "/" + (path.hasPrefix("./") ? String(path.dropFirst(2)) : path)
            let found = try? await machine.findFiles(path, session: session.session)
            let there = found?.files.filter { $0.hasSuffix(name) } ?? []
            guard case .file(path, _) = place else { return }
            guard there.count == 1 else { return fails(.missing) }
            place = .file(there[0], at: at)
            due = .now
        }
    }

    // MARK: - The web view

    private func make() -> PageWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = store
        configuration.allowsInlineMediaPlayback = true
        // As wide as its column, on an iPad as well.
        configuration.defaultWebpagePreferences.preferredContentMode = .mobile
        // As Safari says of itself: some pages go by that.
        configuration.applicationNameForUserAgent = "Version/26.0 Mobile/15E148 Safari/604.1"
        let web = PageWebView(frame: .zero, configuration: configuration)
        web.navigationDelegate = self
        web.uiDelegate = self
        web.allowsLinkPreview = false
        web.isFindInteractionEnabled = true
        // For who makes the page.
        web.isInspectable = true
        dress(web)
        self.web = web
        watch(web)
        return web
    }

    private func dress(_ web: WKWebView) {
        web.customUserAgent =
            switch width {
            case .own: nil
            case .phone:
                "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 "
                    + "(KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1"
            case .computer:
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 "
                    + "(KHTML, like Gecko) Version/26.0 Safari/605.1.15"
            }
        let scripts = web.configuration.userContentController
        scripts.removeAllUserScripts()
        if width == .computer {
            scripts.addUserScript(
                WKUserScript(
                    source: Self.wide, injectionTime: .atDocumentStart, forMainFrameOnly: true,
                    in: .defaultClient))
        }
    }

    /// Has a page laid out for a computer, whatever it says of a phone.
    private static let wide = """
        const says = "width=1280", named = 'meta[name="viewport" i]';
        const say = () => {
            for (const meta of document.querySelectorAll(named))
                if (meta.content !== says) meta.content = says;
        };
        const seen = new MutationObserver(say);
        seen.observe(document, { childList: true, subtree: true });
        document.addEventListener("DOMContentLoaded", () => {
            seen.disconnect();
            if (!document.querySelector(named)) {
                const meta = document.createElement("meta");
                meta.name = "viewport";
                document.head?.append(meta);
            }
            say();
        });
        """

    private func watch(_ web: PageWebView) {
        func on<Root: NSObject, Value>(
            _ root: Root, _ path: KeyPath<Root, Value>, _ change: @escaping @MainActor () -> Void
        ) -> NSKeyValueObservation {
            root.observe(path) { _, _ in MainActor.assumeIsolated(change) }
        }
        let says: @MainActor () -> Void = { [weak self] in self?.say() }
        let loads: @MainActor () -> Void = { [weak self, weak web] in
            guard let self, let web else { return }
            let progress = web.isLoading ? web.estimatedProgress : nil
            if progress != self.progress { self.progress = progress }
        }
        watched = [
            on(web, \.url, says), on(web, \.title, says), on(web, \.canGoBack, says),
            on(web, \.canGoForward, says), on(web, \.isLoading, loads),
            on(web, \.estimatedProgress, loads),
            on(web.scrollView, \.contentOffset) { [weak self] in self?.scrolled() },
            on(web.scrollView, \.contentSize) { [weak self] in self?.goesBack() },
        ]
    }

    /// Notes what the web view has, once something of a page is there.
    private func say() {
        guard !pending, state == .here, let web, let url = web.url else { return }
        if let now = PagePlace(url, leads: leads), now != place { place = now }
        let title = web.title.flatMap { $0.isEmpty ? nil : $0 }
        if title != self.title { self.title = title }
        if web.canGoBack != canGoBack { canGoBack = web.canGoBack }
        if web.canGoForward != canGoForward { canGoForward = web.canGoForward }
    }

    private func scrolled() {
        guard let scroll = web?.scrollView, state == .here, !pending else { return }
        if scroll.isTracking { returns = nil }
        guard returns == nil, left == nil else { return }
        let now = scroll.contentOffset
        if now.y <= -scroll.adjustedContentInset.top, now.y < above.y { jumped = (above, .now) }
        above = now
    }

    /// To where the user was, as soon as the page is that long again.
    private func goesBack() {
        guard let returns, state == .here, let scroll = web?.scrollView else { return }
        let most =
            scroll.contentSize.height + scroll.adjustedContentInset.bottom
            - scroll.bounds.height
        guard scroll.bounds.height > 0, most >= returns.y else { return }
        scroll.contentOffset = returns
        above = returns
        if web?.isLoading == false { self.returns = nil }
    }

    /// What is on show, for an agent, and what is selected in it.
    func capture() async -> (picture: PickedFile?, selected: String) {
        guard let web, state == .here else { return (nil, "") }
        // Of the screen, not of the page, which may hang: then that is what is told.
        let format = UIGraphicsImageRendererFormat()
        format.opaque = true
        // No finer than a normal screen of twice as many pixels as points.
        format.scale = min(2, web.traitCollection.displayScale)
        let screen = UIGraphicsImageRenderer(bounds: web.bounds, format: format).image { _ in
            web.drawHierarchy(in: web.bounds, afterScreenUpdates: false)
        }
        let selected = await web.selected()
        guard let image = screen.cgImage else { return (nil, selected) }
        let picture = await Task.detached { () -> PickedFile? in
            guard let file = PagePicture.file(of: image) else { return nil }
            return PickedFile(
                name: file.name, data: file.data,
                picture: PickedFile.scaled(file.data, to: SentFiles.tileSide).map {
                    UIImage(cgImage: $0)
                })
        }.value
        return (picture, selected)
    }
}

// MARK: - Where it may go

extension OpenPage: WKNavigationDelegate {
    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction
    ) async -> WKNavigationActionPolicy {
        guard let url = action.request.url else { return .cancel }
        // Files are not brought here by a page.
        if action.shouldPerformDownload { return .cancel }
        // A new window: `createWebViewWith` has it.
        guard let frame = action.targetFrame else { return .allow }
        let isBack = action.navigationType == .backForward
        let way = PageWay.to(
            url, isWhole: frame.isMainFrame, method: action.request.httpMethod ?? "GET",
            isBack: isBack, led: led, known: Set(leads.keys))
        switch way {
        case .here:
            if isBack, frame.isMainFrame, let origin = PageWay.origin(of: url),
                leads[origin] != nil
            {
                led = origin
            }
            // What a script puts into the page again comes too late for the web view itself.
            if frame.isMainFrame, action.navigationType == .reload { returns = above }
            return .allow
        case .asked:
            goes(to: url)
            return .cancel
        case .nowhere: return .cancel
        }
    }

    /// To another page of the machine here, to the web in the browser, and only when the
    /// user has touched something: a script can press a link as well.
    private func goes(to url: URL) {
        if let place = PagePlace(url, leads: leads) { return lead(to: place) }
        if PageLinks.isForBrowser(url), web?.isInUse == true { UIApplication.shared.open(url) }
    }

    func webView(
        _ webView: WKWebView, decidePolicyFor response: WKNavigationResponse
    ) async -> WKNavigationResponsePolicy {
        guard response.isForMainFrame else { return .allow }
        // What the client core says itself of a file.
        if let said = response.response as? HTTPURLResponse, let url = said.url,
            PageWay.origin(of: url).flatMap({ leads[$0] }) == "", said.statusCode >= 400
        {
            if said.statusCode == 404 {
                seek()
                return .cancel
            }
            // It could not ask the machine.
            if machine.state != .connected {
                due = .now + 2
                return .cancel
            }
        }
        return response.canShowMIMEType ? .allow : .cancel
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation _: WKNavigation!) {
        pending = true
    }

    func webView(_ webView: WKWebView, didCommit _: WKNavigation!) { came() }

    func webView(_ webView: WKWebView, didFinish _: WKNavigation!) {
        goesBack()
        // It may be shorter now.
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [weak self] in self?.returns = nil }
    }

    func webView(
        _ webView: WKWebView, didFailProvisionalNavigation _: WKNavigation!,
        withError error: any Error
    ) {
        pending = false
        let error = error as NSError
        // Another one took its place, or it was kept from going on.
        if error.domain == NSURLErrorDomain, error.code == NSURLErrorCancelled { return }
        if error.domain == "WebKitErrorDomain", error.code == 102 { return }
        fails(.silent)
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        answer(nil)
        let isAgain = ended.timeIntervalSinceNow > -10
        ended = .now
        // iOS takes the memory of one that nobody sees.
        if left == nil, isAgain { return fails(.stopped) }
        // The web view went to its top just before it said so.
        returns = jumped.at.timeIntervalSinceNow > -1 ? jumped.from : above
        drop()
        state = .loading
        due = .now
    }

    func webView(
        _ webView: WKWebView, respondTo challenge: URLAuthenticationChallenge
    ) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        let space = challenge.protectionSpace
        // A program on one's own machine signs its certificate itself.
        guard space.authenticationMethod == NSURLAuthenticationMethodServerTrust,
            PageWay.isLoopback(space.host), let trust = space.serverTrust
        else { return (.performDefaultHandling, nil) }
        return (.useCredential, URLCredential(trust: trust))
    }
}

extension PageLinks {
    /// Anything else would start an app with what a page wrote, this one among them.
    static func isForBrowser(_ url: URL) -> Bool {
        ["http", "https", "mailto"].contains(url.scheme?.lowercased())
    }
}

// MARK: - What it asks of the user

extension OpenPage: WKUIDelegate {
    func webView(
        _ webView: WKWebView, createWebViewWith _: WKWebViewConfiguration,
        for action: WKNavigationAction, windowFeatures _: WKWindowFeatures
    ) -> WKWebView? {
        guard let url = action.request.url else { return nil }
        if PageWay.origin(of: url) == led { webView.load(action.request) } else { goes(to: url) }
        return nil
    }

    func webView(
        _ webView: WKWebView, decideMediaCapturePermissionsFor _: WKSecurityOrigin,
        initiatedBy _: WKFrameInfo, type _: WKMediaCaptureType
    ) async -> WKPermissionDecision {
        .deny
    }

    func webView(
        _ webView: WKWebView, requestDeviceOrientationAndMotionPermissionFor _: WKSecurityOrigin,
        initiatedByFrame _: WKFrameInfo,
        decisionHandler: @escaping @MainActor (WKPermissionDecision) -> Void
    ) {
        decisionHandler(.deny)
    }

    func webView(
        _ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
        initiatedByFrame _: WKFrameInfo
    ) async {
        _ = await ask(message)
    }

    func webView(
        _ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
        initiatedByFrame _: WKFrameInfo
    ) async -> Bool {
        await ask(message, isChoice: true) != nil
    }

    func webView(
        _ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String,
        defaultText: String?, initiatedByFrame _: WKFrameInfo
    ) async -> String? {
        await ask(prompt, given: defaultText ?? "", isChoice: true)
    }

    /// Asks what a script asks. One that is not on show is not to interrupt, and one that
    /// goes on and on can be told to stop. `nil` for no.
    private func ask(_ message: String, given: String? = nil, isChoice: Bool = false) async
        -> String?
    {
        guard left == nil, !silenced else { return nil }
        answer(nil)
        asked += 1
        return await withCheckedContinuation { continuation in
            answering = continuation
            // A long one would push the buttons off the screen.
            asks = PageAsks(
                says: String(message.prefix(2000)), given: given, isChoice: isChoice,
                isAgain: asked > 1)
        }
    }

    func answer(_ text: String?, quiet: Bool = false) {
        if quiet { silenced = true }
        asks = nil
        answering?.resume(returning: text)
        answering = nil
    }
}

/// The web view itself, which tells when the user last touched it.
final class PageWebView: WKWebView {
    var onTouch: () -> Void = {}
    private var used = -TimeInterval.infinity

    /// What it does now the user may have meant.
    var isInUse: Bool { ProcessInfo.processInfo.systemUptime - used < 2 }

    override init(frame: CGRect, configuration: WKWebViewConfiguration) {
        super.init(frame: frame, configuration: configuration)
        addGestureRecognizer(
            TouchWatch { [weak self] in
                self?.used = ProcessInfo.processInfo.systemUptime
                self?.onTouch()
            })
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// The text that is selected. A page that hangs does not say, and is not waited for.
    func selected() async -> String {
        await withCheckedContinuation { continuation in
            var waiting: CheckedContinuation<String, Never>? = continuation
            func say(_ text: String) {
                waiting?.resume(returning: text)
                waiting = nil
            }
            callAsyncJavaScript(
                "return String(getSelection())", arguments: [:], in: nil, in: .defaultClient
            ) { say((try? $0.get()) as? String ?? "") }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { say("") }
        }
    }
}

/// Sees touches and takes none.
private final class TouchWatch: UIGestureRecognizer, UIGestureRecognizerDelegate {
    private let touched: () -> Void

    init(_ touched: @escaping () -> Void) {
        self.touched = touched
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false
        delaysTouchesEnded = false
        delegate = self
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) { touched() }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        touched()
        state = .failed
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
        state = .failed
    }

    func gestureRecognizer(
        _ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
    ) -> Bool { true }
}
