import AppKit
import HubSession
import MphantFFI
import Observation
import WebKit

/// A page's web view. It does what the desk asks of it and tells what becomes of it.
/// It lives as long as the desk names its page, and keeps the way to the machine open
/// as long.
///
/// What a page is made of is not trusted: it gets no permission, no way into the app,
/// and no window but this one. What it keeps is its machine's alone, apart from the
/// browser's.
@MainActor
@Observable
final class PageWeb: NSObject {
    /// What the desk hears of it.
    enum Event {
        /// It is led there next.
        case leads(String)
        case said(DeskPageSaid)
        /// Nothing answers, or it is refused for this reason.
        case failed(String?)
        /// It is not to go to this itself.
        case goes(String, byUser: Bool)
        case found(Bool)
        /// The mouse went down in it.
        case pressed
        /// The mouse left a caret in one of its fields.
        case writes
        /// It has come into the app's window.
        case placed
    }

    @ObservationIgnored let view: PageWebView
    /// How much of a page is there, while it loads.
    private(set) var progress: Double?

    @ObservationIgnored private let tell: (Event) -> Void
    @ObservationIgnored private var door: PageDoor?
    @ObservationIgnored private var loading: Task<Void, Never>?
    @ObservationIgnored private var watched: [NSKeyValueObservation] = []
    /// Where the desk's page is on this device, up to the port, and where those before
    /// it were, which it can go back to.
    @ObservationIgnored private var led: String?
    @ObservationIgnored private var known: Set<String> = []
    /// A page has begun to come, and nothing of it is there.
    @ObservationIgnored private var pending = false
    @ObservationIgnored private var said: DeskPageSaid?
    /// When its process ended last.
    @ObservationIgnored private var ended: Date?
    /// How many sentences it has had the user answer, and that he wants no more.
    @ObservationIgnored private var asked = 0
    @ObservationIgnored private var silenced = false

    /// `machine`: whose pages share what they keep.
    init(machine: UUID, tell: @escaping (Event) -> Void) {
        self.tell = tell
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = WKWebsiteDataStore(forIdentifier: machine)
        // As Safari says of itself: some pages go by that.
        configuration.applicationNameForUserAgent = "Version/26.0 Safari/605.1.15"
        view = PageWebView(frame: .zero, configuration: configuration)
        super.init()
        view.navigationDelegate = self
        view.uiDelegate = self
        view.allowsBackForwardNavigationGestures = true
        view.allowsMagnification = true
        view.allowsLinkPreview = false
        // For who makes the page.
        view.isInspectable = true
        view.onPress = { tell(.pressed) }
        view.onRelease = { [weak self] in self?.lookForField() }
        view.onWindow = { tell(.placed) }
        watch()
    }

    /// Lets go of all of it: its process, its connections and the way to the machine.
    func close() {
        loading?.cancel()
        watched = []
        view.navigationDelegate = nil
        view.uiDelegate = nil
        view.stopLoading()
        view.removeFromSuperview()
        door = nil
    }

    /// What the pages of a machine kept here goes with the machine.
    static func forget(machine: UUID) {
        // Where no page was opened yet WebKit has not begun, and breaks off at `remove`.
        _ = WKWebViewConfiguration()
        Task { try? await WKWebsiteDataStore.remove(forIdentifier: machine) }
    }

    // MARK: - What the desk asks for

    func load(_ at: DeskPageAt, of session: String, on machine: HubSession, again: Bool) {
        loading?.cancel()
        loading = Task {
            do {
                let door = try machine.pageDoor()
                self.door = door
                let address =
                    switch at {
                    case .address(let link): try await door.address(link: link)
                    case .file(let path, let place):
                        try await door.file(session: session, path: path) + place
                    }
                guard !Task.isCancelled, let url = URL(string: address) else { return }
                go(to: url, again: again)
            } catch {
                guard !Task.isCancelled else { return }
                // The desk knows that this device may have pages: what a machine
                // refuses then is a port where nobody answers.
                if case .address = at, case HubError.Refused = error {
                    tell(.failed(nil))
                } else {
                    tell(.failed(error.told))
                }
            }
        }
    }

    private func go(to url: URL, again: Bool) {
        tell(.leads(url.absoluteString))
        led = Self.origin(of: url)
        if let led { known.insert(led) }
        silenced = false
        asked = 0
        if again, said != nil, let now = view.url, Self.origin(of: now) == led {
            view.reload()
        } else {
            view.load(URLRequest(url: url))
        }
    }

    func back() { view.goBack() }
    func forward() { view.goForward() }

    /// As wide as a phone, which it is told to be. Only a page that loads anew believes
    /// it.
    var phone = false {
        didSet {
            guard phone != oldValue else { return }
            view.customUserAgent = phone ? Self.phoneAgent : nil
            if said != nil { view.reload() }
        }
    }

    static let phoneWidth: CGFloat = 390
    private static let phoneAgent =
        "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 "
        + "(KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1"

    /// By how much its text is larger, as the app's is.
    var zoom: CGFloat = 1 {
        didSet { if zoom != oldValue { view.pageZoom = zoom } }
    }

    func scroll(_ by: DeskScroll) {
        let (amount, whole): (Double, Bool) =
            switch by {
            case .lines(let lines): (Double(lines) * 40, false)
            case .halfPages(let halves): (Double(halves) / 2, true)
            case .top: (-1e7, false)
            case .bottom: (1e7, false)
            }
        // What scrolls is the page or, in many, the part of it in the middle.
        run(
            """
            let one = document.elementFromPoint(innerWidth / 2, innerHeight / 2);
            const scrolls = (one) => one.scrollHeight > one.clientHeight
                && /auto|scroll/.test(getComputedStyle(one).overflowY);
            while (one && !scrolls(one)) one = one.parentElement;
            one ??= document.scrollingElement;
            one?.scrollBy({ top: whole ? amount * one.clientHeight : amount, behavior: "instant" });
            """, ["amount": amount, "whole": whole])
    }

    /// Goes to the next place with `text`; `ahead` from where one is, while it is
    /// typed.
    func find(_ text: String, back: Bool, ahead: Bool) {
        guard !text.isEmpty else { return run("getSelection().removeAllRanges()") }
        if ahead {
            run("const at = getSelection(); if (at.rangeCount) at.collapseToStart();")
        }
        let configuration = WKFindConfiguration()
        configuration.backwards = back
        configuration.caseSensitive = text.contains(where: \.isUppercase)
        view.find(text, configuration: configuration) { [weak self] result in
            self?.tell(.found(result.matchFound))
        }
    }

    /// What is on show, and what is selected in it. Asked for at once: the view may be
    /// off show a moment later.
    func capture(_ done: @escaping @MainActor (CGImage?, String) -> Void) {
        var (selected, picture): (String?, CGImage??)
        func came() {
            if let selected, let picture { done(picture, selected) }
        }
        view.callAsyncJavaScript(
            "return String(getSelection())", in: nil, in: .defaultClient
        ) { result in
            selected = (try? result.get()) as? String ?? ""
            came()
        }
        let configuration = WKSnapshotConfiguration()
        configuration.afterScreenUpdates = false
        view.takeSnapshot(with: configuration) { image, _ in
            picture = .some(image?.cgImage(forProposedRect: nil, context: nil, hints: nil))
            came()
        }
    }

    /// Opens what it shows in the browser, which has the same way to the machine as
    /// long as the page is here.
    func browse() {
        if let url = view.url { NSWorkspace.shared.open(url) }
    }

    /// Takes a key the desk has held back.
    func press(_ event: NSEvent) { view.keyDown(with: event) }

    /// The page cannot see what this does, nor change it.
    private func run(_ script: String, _ arguments: [String: Any] = [:]) {
        view.callAsyncJavaScript(script, arguments: arguments, in: nil, in: .defaultClient)
    }

    private func lookForField() {
        view.callAsyncJavaScript(
            """
            let one = document.activeElement;
            while (one?.shadowRoot?.activeElement) one = one.shadowRoot.activeElement;
            const plain = ["button", "checkbox", "radio", "submit", "reset", "file", "range"];
            return !!one && (one.isContentEditable || /^(TEXTAREA|SELECT|IFRAME)$/.test(one.tagName)
                || one.tagName === "INPUT" && !plain.includes(one.type));
            """, in: nil, in: .defaultClient
        ) { [weak self] result in
            if case .success(let writes) = result, writes as? Bool == true { self?.tell(.writes) }
        }
    }

    // MARK: - What becomes of it

    private func watch() {
        func on<Value>(_ path: KeyPath<PageWebView, Value>, _ change: @escaping @MainActor () -> Void)
            -> NSKeyValueObservation
        {
            view.observe(path) { _, _ in MainActor.assumeIsolated(change) }
        }
        let tells: @MainActor () -> Void = { [weak self] in self?.say() }
        let loads: @MainActor () -> Void = { [weak self] in
            guard let self else { return }
            let progress = view.isLoading ? view.estimatedProgress : nil
            if progress != self.progress { self.progress = progress }
        }
        watched = [
            on(\.url, tells), on(\.title, tells), on(\.canGoBack, tells), on(\.canGoForward, tells),
            on(\.isLoading, loads), on(\.estimatedProgress, loads),
        ]
    }

    /// Tells what it has, once something of a page is there.
    private func say(came: Bool = false) {
        guard !pending, came || said != nil, let url = view.url else { return }
        let now = DeskPageSaid(
            address: url.absoluteString, title: view.title ?? "", back: view.canGoBack,
            forward: view.canGoForward)
        guard came || now != said else { return }
        said = now
        tell(.said(now))
    }

    /// `http://localhost:5173` of an address there.
    static func origin(of url: URL) -> String? {
        guard let scheme = url.scheme, let host = url.host(percentEncoded: false) else {
            return nil
        }
        let port = url.port ?? (scheme == "https" ? 443 : 80)
        return "\(scheme)://\(host):\(port)"
    }

    static func isLoopback(_ host: String) -> Bool {
        ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host.lowercased())
    }
}

// MARK: - Where it may go

extension PageWeb: WKNavigationDelegate {
    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction
    ) async -> WKNavigationActionPolicy {
        guard let url = action.request.url, let scheme = url.scheme?.lowercased() else {
            return .cancel
        }
        // Files are not brought here by a page.
        if action.shouldPerformDownload { return .cancel }
        // A new window: `createWebViewWith` has it.
        guard let frame = action.targetFrame else { return .allow }
        guard frame.isMainFrame else {
            return ["http", "https", "about", "blob", "data"].contains(scheme) ? .allow : .cancel
        }
        let origin = Self.origin(of: url)
        if ["about", "blob"].contains(scheme) || origin == led { return .allow }
        if action.navigationType == .backForward, let origin, known.contains(origin) {
            led = origin
            return .allow
        }
        let method = action.request.httpMethod ?? "GET"
        // A form for another port goes there as it is: it could not be sent again.
        if method != "GET", let host = url.host(), Self.isLoopback(host) { return .allow }
        goes(to: url, by: action)
        return .cancel
    }

    private func goes(to url: URL, by action: WKNavigationAction) {
        let meant = [.linkActivated, .formSubmitted].contains(action.navigationType)
        tell(.goes(url.absoluteString, byUser: meant || view.isInUse))
    }

    func webView(
        _ webView: WKWebView, decidePolicyFor response: WKNavigationResponse
    ) async -> WKNavigationResponsePolicy {
        if response.canShowMIMEType || !response.isForMainFrame { return .allow }
        // What it cannot show the browser can.
        if view.isInUse, let url = response.response.url { NSWorkspace.shared.open(url) }
        return .cancel
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation _: WKNavigation!) {
        pending = true
    }

    func webView(_ webView: WKWebView, didCommit _: WKNavigation!) {
        pending = false
        say(came: true)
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
        said = nil
        tell(.failed(nil))
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        let again = ended.map { $0.timeIntervalSinceNow > -10 } ?? false
        ended = Date()
        guard again else {
            view.reload()
            return
        }
        said = nil
        tell(
            .failed(
                L10n.now.t("This page broke off twice in a row.", "このページは続けて2回中断しました。")))
    }

    func webView(
        _ webView: WKWebView, respondTo challenge: URLAuthenticationChallenge
    ) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        let space = challenge.protectionSpace
        // A program on one's own machine signs its certificate itself.
        guard space.authenticationMethod == NSURLAuthenticationMethodServerTrust,
            Self.isLoopback(space.host), let trust = space.serverTrust
        else { return (.performDefaultHandling, nil) }
        return (.useCredential, URLCredential(trust: trust))
    }
}

// MARK: - What it asks of the user

extension PageWeb: WKUIDelegate {
    func webView(
        _ webView: WKWebView, createWebViewWith _: WKWebViewConfiguration,
        for action: WKNavigationAction, windowFeatures _: WKWindowFeatures
    ) -> WKWebView? {
        guard let url = action.request.url else { return nil }
        if Self.origin(of: url) == led { view.load(action.request) } else { goes(to: url, by: action) }
        return nil
    }

    func webView(
        _ webView: WKWebView, decideMediaCapturePermissionsFor _: WKSecurityOrigin,
        initiatedBy _: WKFrameInfo, type _: WKMediaCaptureType
    ) async -> WKPermissionDecision {
        .deny
    }

    func webView(
        _ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
        initiatedByFrame _: WKFrameInfo
    ) async {
        _ = await ask(message, alone: true)
    }

    func webView(
        _ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
        initiatedByFrame _: WKFrameInfo
    ) async -> Bool {
        await ask(message)
    }

    func webView(
        _ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String,
        defaultText: String?, initiatedByFrame _: WKFrameInfo
    ) async -> String? {
        let field = NSTextField(string: defaultText ?? "")
        field.frame.size = CGSize(width: 260, height: 24)
        return await ask(prompt, field: field) ? field.stringValue : nil
    }

    func webView(
        _ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
        initiatedByFrame _: WKFrameInfo
    ) async -> [URL]? {
        guard let window = view.window else { return nil }
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = parameters.allowsMultipleSelection
        panel.canChooseDirectories = parameters.allowsDirectories
        return await panel.beginSheetModal(for: window) == .OK ? panel.urls : nil
    }

    /// Says what a script says, with the page's name over it. One that is not on show
    /// is not to interrupt, and one that goes on and on can be told to stop.
    private func ask(_ message: String, alone: Bool = false, field: NSTextField? = nil) async
        -> Bool
    {
        guard let window = view.window, !silenced else { return false }
        let lang = L10n.now
        let alert = NSAlert()
        let name = view.title.flatMap { $0.isEmpty ? nil : $0 } ?? view.url?.host() ?? ""
        alert.messageText = lang.t("“\(name)” says", "「\(name)」からのメッセージ")
        // A long one would push the buttons off the screen.
        alert.informativeText = String(message.prefix(2000))
        alert.accessoryView = field
        alert.addButton(withTitle: "OK")
        if !alone { alert.addButton(withTitle: lang.t("Cancel", "キャンセル")) }
        asked += 1
        alert.showsSuppressionButton = asked > 1
        alert.suppressionButton?.title = lang.t("Quiet until it loads again", "次に読み込むまで表示しない")
        alert.window.initialFirstResponder = field
        let answer = await alert.beginSheetModal(for: window)
        silenced = alert.suppressionButton?.state == .on
        return answer == .alertFirstButtonReturn
    }
}

/// The web view itself, which tells of the mouse.
final class PageWebView: WKWebView {
    var onPress: () -> Void = {}
    var onRelease: () -> Void = {}
    var onWindow: () -> Void = {}
    /// When the user last clicked or typed in it.
    private var used = -TimeInterval.infinity

    /// What it does now the user may have meant.
    var isInUse: Bool { ProcessInfo.processInfo.systemUptime - used < 2 }

    private func isUsed() { used = ProcessInfo.processInfo.systemUptime }

    override func mouseDown(with event: NSEvent) {
        isUsed()
        onPress()
        super.mouseDown(with: event)
    }

    override func mouseUp(with event: NSEvent) {
        isUsed()
        super.mouseUp(with: event)
        onRelease()
    }

    override func rightMouseDown(with event: NSEvent) {
        onPress()
        super.rightMouseDown(with: event)
    }

    override func keyDown(with event: NSEvent) {
        isUsed()
        super.keyDown(with: event)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { onWindow() }
    }
}
