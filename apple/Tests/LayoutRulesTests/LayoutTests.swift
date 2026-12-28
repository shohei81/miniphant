import Testing

@testable import LayoutRules

@Test func columnFollowsTheCentreBetweenItsBounds() {
    #expect(Layout.column(centre: 900) == 700)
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
    #expect(Age.text(seconds: 30, now: "今") == "今")
    #expect(Age.text(seconds: 4 * 60 + 59, now: "now") == "4m")
    #expect(Age.text(seconds: 3 * 3600, now: "now") == "3h")
    #expect(Age.text(seconds: 2 * 86400 + 10, now: "now") == "2d")
    #expect(Age.text(seconds: 22 * 86400, now: "now") == "3w")
    #expect(Age.text(seconds: -5, now: "now") == "now")
}
