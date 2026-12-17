import SwiftUI
import UIKit

/// The tokens of docs/visual-design.md, per theme. No colour literal exists
/// outside this file. The phone takes Android's sizes where the desktop's
/// differ: 16 content, 14 controls, 13 captions, 44 buttons, 52 rows.
enum Theme {
    private static func pair(_ light: UIColor, _ dark: UIColor) -> Color {
        Color(UIColor { $0.userInterfaceStyle == .dark ? dark : light })
    }

    private static func rgb(_ hex: UInt32, _ alpha: CGFloat = 1) -> UIColor {
        UIColor(
            red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255, alpha: alpha)
    }

    private static let inkLight: UInt32 = 0x0D0D0D
    private static let inkDark: UInt32 = 0xF5F5F5

    /// The ink at an opacity per theme.
    private static func ink(_ light: CGFloat, _ dark: CGFloat) -> Color {
        pair(rgb(inkLight, light), rgb(inkDark, dark))
    }

    static let background = pair(rgb(0xFFFFFF), rgb(0x151517))
    static let ink = pair(rgb(inkLight), rgb(inkDark))
    static let secondary = ink(0.56, 0.60)
    static let tertiary = ink(0.36, 0.40)
    static let fill = ink(0.05, 0.09)
    static let fillPressed = ink(0.09, 0.15)
    static let line = ink(0.10, 0.15)
    static let raised = pair(rgb(0xFFFFFF), rgb(0x222224))
    static let attention = pair(rgb(0xFF9500), rgb(0xFF9F0A))
    static let danger = pair(rgb(0xFF3B30), rgb(0xFF453A))
    static let addedText = pair(rgb(0x1A7F37), rgb(0x3FB950))
    static let addedLine = pair(rgb(0xE6F4E7), rgb(0x1F3124))
    static let removedText = pair(rgb(0xCF222E), rgb(0xF85149))
    static let removedLine = pair(rgb(0xFCE6E2), rgb(0x3C1F1B))
    /// The label on an ink button.
    static let onInk = background
    /// The composer's lift.
    static let shadow = pair(UIColor(white: 0, alpha: 0.06), UIColor(white: 0, alpha: 0.30))
}

enum Space {
    static let x2: CGFloat = 2
    static let x4: CGFloat = 4
    static let x6: CGFloat = 6
    static let x8: CGFloat = 8
    static let x10: CGFloat = 10
    static let x12: CGFloat = 12
    static let x14: CGFloat = 14
    static let x16: CGFloat = 16
    static let x20: CGFloat = 20
    static let x24: CGFloat = 24
    static let x28: CGFloat = 28
    static let x32: CGFloat = 32
    static let x48: CGFloat = 48
}

enum Radius {
    static let small: CGFloat = 4
    static let tab: CGFloat = 8
    static let control: CGFloat = 12
    static let group: CGFloat = 16
    static let card: CGFloat = 20
    static let composer: CGFloat = 24
}

enum Size {
    static let row: CGFloat = 52
    static let button: CGFloat = 44
    static let iconButton: CGFloat = 44
    static let tab: CGFloat = 36
    static let send: CGFloat = 36
    static let control: CGFloat = 32
    static let dot: CGFloat = 8
    static let slot: CGFloat = 28
    static var hairline: CGFloat { 1 / max(UITraitCollection.current.displayScale, 1) }
    /// Your message's widest share of the column.
    static let bubbleShare: CGFloat = 0.84
}

extension Font {
    /// Messages, row names, settings rows.
    static let content = Font.system(size: 16)
    /// Controls, buttons, steps, header details.
    static let control = Font.system(size: 14)
    static let controlMedium = Font.system(size: 14, weight: .medium)
    /// Second lines, captions, ages, section headers.
    static let caption13 = Font.system(size: 13)
    /// Header name, card title, settings section label.
    static let title14 = Font.system(size: 14, weight: .semibold)
    static let pageTitle = Font.system(size: 18, weight: .semibold)
    static let code = Font.system(size: 12, design: .monospaced)
}
