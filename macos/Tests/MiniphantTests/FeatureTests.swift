import Testing

@testable import Miniphant

@Test func explicitLanguagesResolveAndTranslate() {
    #expect(AppLanguage.english.resolved == .en)
    #expect(AppLanguage.japanese.resolved == .ja)
    #expect(L10n.localized("Sessions", lang: .ja) == "セッション")
    #expect(L10n.localized("Tell me about", lang: .ja) == "通知する項目")
}

@Test func markdownParsesTableAlignment() {
    let source = """
        | Name | Count |
        | :--- | ---: |
        | Bots | 2 |
        """
    #expect(Markdown.blocks(source) == [
        .table(headers: ["Name", "Count"], alignments: [.leading, .trailing], rows: [["Bots", "2"]])
    ])
}

@Test func markdownRecognizesFencedAndRawSVG() {
    let svg = "<svg><circle r=\"3\"/></svg>"
    #expect(Markdown.blocks("```svg\n\(svg)\n```") == [.svg(svg)])
    #expect(Markdown.blocks(svg) == [.svg(svg)])
}

@Test func markdownParsesStandaloneImage() {
    let url = "https://example.com/chart.png"
    #expect(Markdown.blocks("![Chart](\(url))") == [.image(alt: "Chart", source: url)])
}

@Test func markdownParsesTaskStates() {
    #expect(Markdown.blocks("- [ ] Build\n- [x] Test") == [
        .taskItem(checked: false, depth: 0, text: "Build"),
        .taskItem(checked: true, depth: 0, text: "Test"),
    ])
}

@Test func sidebarShowsSessionsAndBots() {
    #expect(SidebarTab.allCases == [.sessions, .bots])
}
