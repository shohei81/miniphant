import AppKit
import HubSession
import MphantFFI
import SwiftUI

/// A page in a window: the web view, or why there is nothing to see.
struct PageWindow: View {
    let model: AppModel
    let window: DeskWindow
    let page: DeskPageShown
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        let web = model.desk.pages[page.number]
        ZStack {
            if let web {
                PageHost(web: web)
                    .frame(maxWidth: page.phone ? PageWeb.phoneWidth * web.zoom : .infinity)
                    .overlay { if page.phone { sides } }
                    .opacity(page.here ? 1 : 0)
                    .accessibilityHidden(!page.here)
            }
            if let trouble = page.trouble {
                EmptyNote(text: trouble.text) {
                    HStack(spacing: Space.x8) {
                        if let start = trouble.start {
                            button(start, key: trouble.startKey, .primary) {
                                model.desk.click(.startPage(window: window.id))
                            }
                        }
                        button(trouble.again, key: trouble.againKey, .normal) {
                            model.desk.run("page.reload")
                        }
                    }
                }
                .background(theme.background)
                .contentShape(Rectangle())
                .simultaneousGesture(TapGesture().onEnded(focus))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .topLeading) { if let web { ProgressLine(web: web) } }
        .overlay(alignment: .top) {
            if let session = window.view.session, let machine = model.machine(id: session.machine) {
                TerminalNote(model.trouble(of: machine, in: lang))
            }
        }
    }

    /// The lines beside a page as wide as a phone.
    private var sides: some View {
        HStack {
            Line(vertical: true)
            Spacer()
            Line(vertical: true)
        }
        .allowsHitTesting(false)
    }

    private func focus() {
        model.desk.click(.window(window: window.id, part: window.part))
    }

    private func button(
        _ text: String, key: String, _ kind: PillButtonStyle.Kind, action: @escaping () -> Void
    ) -> some View {
        Button {
            focus()
            action()
        } label: {
            Text(text)
        }
        .buttonStyle(.pill(kind))
        .help(key.isEmpty ? text : "\(text)  \(key)")
    }
}

/// How far a page has come, along the top of it.
private struct ProgressLine: View {
    let web: PageWeb
    @Environment(\.theme) private var theme

    var body: some View {
        if let progress = web.progress {
            GeometryReader { area in
                theme.accent
                    .frame(width: area.size.width * max(progress, 0.05), height: 2)
                    .animation(.easeOut(duration: 0.2), value: progress)
            }
            .frame(height: 2)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }
}

/// Puts the one view of a page where its window is.
private struct PageHost: NSViewRepresentable {
    let web: PageWeb

    func makeNSView(context: Context) -> PagePlace { PagePlace() }
    func updateNSView(_ place: PagePlace, context: Context) { place.show(web.view) }
}

/// A place a page can be in. The view goes to the one that came on screen last: while
/// one takes the turn of another, both are there for a moment.
private final class PagePlace: NSView {
    private var view: NSView?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { take() }
    }

    override func layout() {
        super.layout()
        if let view, view.superview === self { view.frame = bounds }
    }

    func show(_ view: NSView) {
        guard self.view !== view else { return }
        if let old = self.view, old.superview === self { old.removeFromSuperview() }
        self.view = view
        if window != nil { take() }
    }

    private func take() {
        guard let view else { return }
        view.frame = bounds
        addSubview(view)
    }
}

/// The line over a page: the ways back, what it is and where, and what one does with
/// it.
struct PageHeadView: View {
    let model: AppModel
    let window: DeskWindow
    let head: DeskHead
    let page: DeskPageShown
    /// There are others, and it has the keyboard now.
    let marked: Bool
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: Space.x6) {
            if let back = head.back {
                BackButton(back: back, tells: head.frame.width >= Self.roomy) {
                    model.desk.click(.back(window: window.id))
                }
                theme.line.frame(width: 1, height: Space.x12).padding(.trailing, Space.x2)
            }
            if page.back {
                button(.chevronLeft, lang.t("Back in the page", "ページを戻る"), "page.back")
            }
            Icon(page.file ? .code : .globe, size: Size.smallIcon)
                .foregroundStyle(window.focused ? theme.ink : theme.secondary)
            if let machine = head.machine { MachineName(machine) }
            NameLine(spacing: Space.x6, tells: !head.detail.isEmpty) {
                Text(head.name)
                    .font(TextStyle.detail.font(.medium))
                    .foregroundStyle(window.focused ? theme.ink : theme.secondary)
            } detail: {
                Text(head.detail)
                    .font(TextStyle.detail.font())
                    .foregroundStyle(window.focused ? theme.secondary : theme.tertiary)
                    .truncationMode(.middle)
            }
            HStack(spacing: 0) {
                button(.refresh, lang.t("Reload", "再読み込み"), "page.reload")
                button(
                    .smartphone, lang.t("As on a phone", "スマホの幅で表示"), "page.phone",
                    on: page.phone)
                button(.message, lang.t("Tell the agent", "エージェントに伝える"), "read.quote")
                    .disabled(!page.here)
                more
                Button {
                    model.desk.click(.closeWindow(window: window.id))
                } label: {
                    face(.x)
                }
                .buttonStyle(.plain)
                .help(lang.t("Close the window", "ウィンドウを閉じる"))
                .accessibilityLabel(lang.t("Close the window", "ウィンドウを閉じる"))
            }
            .focusable(false)
        }
        .lineLimit(1)
        .padding(.leading, head.back == nil && !page.back ? Space.x12 : Space.x6)
        .padding(.trailing, Space.x4)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .clipped()
        .overlay(alignment: .bottom) {
            if marked { theme.accent.frame(height: 1) } else { Line() }
        }
        .contentShape(Rectangle())
        .onTapGesture(perform: focus)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isHeader)
    }

    /// Narrower heads leave out the key of the way back.
    private static let roomy: CGFloat = 480

    /// Its commands are about the page with the keyboard.
    private func focus() {
        model.desk.click(.window(window: window.id, part: window.part))
    }

    private func run(_ command: String) {
        focus()
        model.desk.run(command)
    }

    private var more: some View {
        Menu {
            MenuButton(icon: "arrow-right", lang.t("Forward", "進む")) { run("page.forward") }
                .disabled(!page.forward)
            Divider()
            MenuButton(icon: "external-link", lang.t("Open in the browser", "ブラウザで開く")) {
                run("read.link")
            }
            .disabled(!page.here)
            MenuButton(.copy, lang.t("Copy the address", "アドレスをコピー")) { run("read.copy_line") }
            if page.file {
                MenuButton(.code, lang.t("Show the source", "ソースを表示")) { run("read.open") }
            }
            Divider()
            MenuButton(.columns, lang.t("Split to the right", "右に分割")) { run("window.vsplit") }
            MenuButton(.rows, lang.t("Split below", "下に分割")) { run("window.split") }
        } label: {
            face(.ellipsis)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .help(lang.t("More", "その他"))
        .accessibilityLabel(lang.t("More", "その他"))
    }

    private func button(_ icon: Glyph, _ label: String, _ command: String, on: Bool = false)
        -> some View
    {
        Button {
            run(command)
        } label: {
            face(icon, on: on)
        }
        .buttonStyle(.plain)
        .help([label, model.desk.keys(of: command)].compactMap { $0 }.joined(separator: "  "))
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func face(_ icon: Glyph, on: Bool = false) -> some View {
        Icon(icon, size: Size.smallIcon)
            .foregroundStyle(on ? theme.accent : theme.secondary)
            .frame(width: Space.x24, height: Space.x24)
            .contentShape(Rectangle())
    }
}
