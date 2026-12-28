import AppKit
import MphantFFI
import SwiftUI
import Testing

@testable import Miniphant

@MainActor
private final class Settings {
    var on = false
    var side = "left"
    var size = 13.0
    var colours = "terminal"
    var tried: [String?] = []
    var opened = 0
    var leader = "Space"

    var sections: [RowSection] {
        [
            RowSection(
                id: "one",
                rows: [
                    PageRow(id: "off", icon: "", title: "", off: true),
                    PageRow(id: "on", icon: "", title: "", control: .toggle(on) { self.on = $0 }),
                    PageRow(
                        id: "side", icon: "", title: "",
                        control: .choice(
                            side,
                            among: ["left", "right"].map { RowChoice(value: $0, title: $0) }
                        ) { self.side = $0 }),
                ]),
            RowSection(
                id: "two",
                rows: [
                    PageRow(
                        id: "size", icon: "", title: "",
                        control: .stepper(
                            RowNumber(value: size, least: 6, most: 14, step: 0.5, shown: "")
                        ) { self.size = $0 }, reset: { self.size = 12 }),
                    PageRow(
                        id: "colours", icon: "", title: "",
                        control: .list(
                            shown: "",
                            RowList(
                                items: ["terminal", "nord", "one"].map {
                                    .init(value: $0, title: $0)
                                }, chosen: colours, preview: { self.tried.append($0) }
                            ) { self.colours = $0 })),
                    PageRow(
                        id: "leader", icon: "", title: "",
                        control: .key(leader) { self.leader = writtenKey(key: $0) }),
                    PageRow(
                        id: "open", icon: "", title: "", control: .button("") { self.opened += 1 }),
                ]),
        ]
    }
}

private func key(_ code: DeskCode, ctrl: Bool = false) -> DeskKey {
    DeskKey(code: code, ctrl: ctrl, alt: false, shift: false, cmd: false)
}

@MainActor
@Test func aPageIsWorkedByKeysAlone() {
    let settings = Settings()
    let page = RowPage { settings.sections }
    func press(_ keys: String) { keys.forEach { _ = page.press(key(.char(String($0)))) } }
    // What cannot be used is passed over.
    #expect(page.here == "on")
    press("l")
    #expect(settings.on)
    press("ljl")
    #expect(settings.on && settings.side == "right" && page.here == "side")
    press("jlll")
    // Up to the most, and back.
    #expect(settings.size == 14)
    press("hx")
    #expect(settings.size == 12)
    press("G")
    _ = page.press(key(.enter))
    #expect(page.here == "open" && settings.opened == 1)

    // A key is taken as it is, one that means something here too.
    press("k")
    _ = page.press(key(.enter))
    #expect(page.awaiting == "leader")
    press("j")
    #expect(settings.leader == "j" && page.here == "leader" && page.awaiting == nil)
    _ = page.press(key(.enter))
    _ = page.press(key(.esc))
    #expect(settings.leader == "j" && page.awaiting == nil)
}

@MainActor
@Test func coloursAreTriedBeforeTheyAreKept() {
    let settings = Settings()
    let page = RowPage { settings.sections }
    func press(_ codes: DeskCode...) { codes.forEach { _ = page.press(key($0)) } }
    press(.char("G"), .char("k"), .char("k"), .enter, .char("j"), .char("j"), .char("j"))
    #expect(page.previews && settings.tried == ["nord", "one"])
    press(.esc)
    #expect(settings.tried == ["nord", "one", nil] && settings.colours == "terminal")
    #expect(page.open == nil && page.here == "colours")
    press(.enter, .char("j"), .enter)
    #expect(settings.colours == "nord" && page.open == nil)
}

@MainActor
@Test func aPageIsReadNoMoreOftenForManyRowsThanForFew() {
    func reads(rows: Int) -> Int {
        var reads = 0
        let page = RowPage {
            reads += 1
            return [
                RowSection(
                    id: "one",
                    rows: (0..<rows).map {
                        PageRow(id: "\($0)", icon: "", title: "", control: .toggle(false) { _ in })
                    })
            ]
        }
        let host = NSHostingView(rootView: RowPageView(page: page, active: true))
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: .borderless,
            backing: .buffered, defer: true)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        return reads
    }
    let few = reads(rows: 2)
    #expect(few > 0)
    #expect(reads(rows: 40) == few)
}

/// After the first Return on the first start a second one stops nothing. The agents
/// below are not known yet then.
@MainActor
@Test func theCursorGoesOnOnceARowIsDone() {
    var (known, ran) = (false, [String]())
    let page = RowPage {
        [
            RowSection(
                id: "one",
                rows: ["hub", "agent", "colours"].map { id in
                    PageRow(
                        id: id, icon: "", title: "", off: id == "agent" && !known,
                        control: .button("") { ran.append(id) })
                })
        ]
    }
    page.pass("hub")
    _ = page.press(key(.enter))
    #expect(page.here == "agent" && ran.isEmpty)
    known = true
    page.pass("hub")
    _ = page.press(key(.enter))
    #expect(ran == ["agent"])
    known = false
    _ = page.press(key(.char("j")))
    #expect(page.here == "colours")
}

@MainActor
@Test func aRowWithoutAKeyLeadsSomewhereInsteadOfShowingAnEmptyCap() {
    for keys in [nil, ""] as [String?] {
        guard case .leads(nil, _) = RowControl.runs(keys, action: {}) else {
            Issue.record("it has a cap for \(keys ?? "nil")")
            continue
        }
        #expect(NSHostingView(rootView: KeyLabel(keys: keys ?? "")).fittingSize.width == 0)
    }
    guard case .keys("⇧⌘N", _) = RowControl.runs("⇧⌘N", action: {}) else {
        Issue.record("a key is shown")
        return
    }
}
