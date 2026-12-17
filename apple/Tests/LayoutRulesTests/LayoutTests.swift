import Testing

@testable import LayoutRules

@Test func columnFollowsTheCentreBetweenItsBounds() {
    #expect(Layout.column(centre: 900) == 680)
    #expect(Layout.column(centre: 1200) == 768)
    #expect(Layout.column(centre: 2000) == 880)
}

@Test func columnLeavesMarginsInANarrowCentre() {
    #expect(Layout.column(centre: 600) == 552)
    #expect(Layout.column(centre: 20) == 0)
}

@Test func sidebarStaysWithinItsBounds() {
    #expect(Layout.sidebar(100) == 264)
    #expect(Layout.sidebar(300) == 300)
    #expect(Layout.sidebar(900) == 420)
}

@Test func ageCountsInTheLargestWholeUnit() {
    #expect(Age.text(seconds: 30) == "now")
    #expect(Age.text(seconds: 4 * 60 + 59) == "4m")
    #expect(Age.text(seconds: 3 * 3600) == "3h")
    #expect(Age.text(seconds: 2 * 86400 + 10) == "2d")
    #expect(Age.text(seconds: 22 * 86400) == "3w")
    #expect(Age.text(seconds: -5) == "now")
}

@Test func theRightPaneKeepsWithinItsBoundsAndLeavesTheCentre() {
    #expect(Layout.pane(share: 0.45, width: 1200) == 540)
    #expect(Layout.pane(share: 0.1, width: 1200) == 300)
    // At most 70 %, and the centre keeps 400.
    #expect(Layout.pane(share: 0.9, width: 2000) == 1400)
    #expect(Layout.pane(share: 0.9, width: 1000) == 600)
    // A narrow session still gets the least pane.
    #expect(Layout.pane(share: 0.45, width: 600) == 300)
}
