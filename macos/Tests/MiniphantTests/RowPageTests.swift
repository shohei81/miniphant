import MphantFFI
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
