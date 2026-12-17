import CoreGraphics
import Foundation
import ImageIO
import Testing
import UniformTypeIdentifiers

@testable import BotRules

struct SkillChoiceTests {
    let skills = ["inbox", "notes", "travel"]

    @Test func allSkillsOnMeansEveryOneNowAndLater() {
        #expect(SkillChoice.all(true, skills: skills) == nil)
        #expect(SkillChoice.isOn("anything", in: nil))
    }

    @Test func switchingAllOffKeepsWhatTheBotMayFollow() {
        let allowed = SkillChoice.all(false, skills: skills)
        #expect(allowed == skills)
        #expect(skills.allSatisfy { SkillChoice.isOn($0, in: allowed) })
        // A hub without skills leaves none chosen, not every one.
        #expect(SkillChoice.all(false, skills: []) == [])
    }

    @Test func oneSwitchChangesOnlyItsSkill() {
        let off = SkillChoice.setting("notes", on: false, in: skills)
        #expect(off == ["inbox", "travel"])
        #expect(!SkillChoice.isOn("notes", in: off))
        #expect(SkillChoice.setting("notes", on: true, in: off) == ["inbox", "travel", "notes"])
        // Switching on twice does not list it twice; the last one off is none.
        #expect(SkillChoice.setting("inbox", on: true, in: ["inbox"]) == ["inbox"])
        #expect(SkillChoice.setting("inbox", on: false, in: ["inbox"]) == [])
    }

    @Test func rowsFollowTheHubsOrderAndKeepMissingNames() {
        let rows = SkillChoice.rows(allowed: ["travel", "gone", "inbox"], skills: skills)
        #expect(rows.chosen == ["inbox", "travel"])
        #expect(rows.missing == ["gone"])
        #expect(rows.others == ["notes"])
    }
}

struct ApprovalImageTests {
    @Test func aJPEGIsDrawnAtItsSize() throws {
        let image = try #require(approvalImage(jpeg: try jpeg(width: 8, height: 4)))
        #expect(image.width == 8)
        #expect(image.height == 4)
    }

    @Test func whatIsNotAnImageIsNoPicture() {
        #expect(approvalImage(jpeg: Data()) == nil)
        #expect(approvalImage(jpeg: Data("not a jpeg".utf8)) == nil)
        #expect(approvalImage(jpeg: Data([0xff, 0xd8, 0xff, 0xd9])) == nil)
    }

    private func jpeg(width: Int, height: Int) throws -> Data {
        let context = try #require(
            CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(red: 1, green: 0, blue: 0, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let image = try #require(context.makeImage())
        let data = NSMutableData()
        let destination = try #require(
            CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(destination, image, nil)
        #expect(CGImageDestinationFinalize(destination))
        return data as Data
    }
}
