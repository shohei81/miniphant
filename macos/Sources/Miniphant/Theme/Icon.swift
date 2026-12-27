import AppKit
import SwiftUI

/// The icons the app itself names. The desk names more, those of agents, files
/// and steps, by the same files: `Resources/icons`, which
/// `design/icons/build.py` writes.
enum Glyph: String, CaseIterable {
    case activity
    case appWindow = "app-window"
    case arrowUp = "arrow-up"
    case bell
    case bellOff = "bell-off"
    case bellRing = "bell-ring"
    case bot
    case check
    case chevronLeft = "chevron-left"
    case chevronDown = "chevron-down"
    case chevronRight = "chevron-right"
    case chevronsUpDown = "chevrons-up-down"
    case circle
    case circleAlert = "circle-alert"
    case circleCheck = "circle-check"
    case code = "code-xml"
    case clock
    case columns = "columns-2"
    case copy
    case download
    case ellipsis
    case fileDiff = "file-diff"
    case fileText = "file-text"
    case folder
    case gauge
    case gitBranch = "git-branch"
    case history
    case info
    case keyboard
    case keySpace = "key-space"
    case languages
    case laptop
    case link
    case listFilter = "list-filter"
    case lock
    case message = "message-square"
    case miniphant
    case minus
    case palette
    case paperclip
    case pencil
    case pin
    case play
    case plus
    case power
    case question = "message-circle-question"
    case refresh = "refresh-cw"
    case reset = "rotate-ccw"
    case rows = "rows-2"
    case scale
    case search
    case radio
    case server
    case settings
    case smartphone
    case squareTerminal = "square-terminal"
    case sidebar = "panel-left"
    case sidebarRight = "panel-right"
    case stop = "circle-stop"
    case tablet
    case terminal
    case trash = "trash-2"
    case triangleAlert = "triangle-alert"
    case undo = "undo-2"
    case waypoints
    case x
    case wifiOff = "wifi-off"
}

/// An icon in the colour of the text around it. It is decoration unless it has
/// a `label`: then it says something no word beside it does, and VoiceOver
/// says that.
struct Icon: View {
    let name: String
    let size: CGFloat
    let label: String?

    init(_ name: String, size: CGFloat = Size.icon, label: String? = nil) {
        self.name = name
        self.size = size
        self.label = label
    }

    init(_ glyph: Glyph, size: CGFloat = Size.icon, label: String? = nil) {
        self.init(glyph.rawValue, size: size, label: label)
    }

    var body: some View {
        Group {
            if let image = Icons.image(name, size: size) {
                Image(nsImage: image).renderingMode(.template)
            } else {
                Color.clear
            }
        }
        .frame(width: size, height: size)
        .accessibilityElement()
        .accessibilityAddTraits(.isImage)
        .accessibilityLabel(label ?? "")
        .accessibilityHidden(label == nil)
    }
}

/// The mark of an agent or a shell; for an agent without one, the first two
/// letters of its name.
struct AgentMark: View {
    /// As the desk names it, e.g. `agent-claude`.
    let icon: String
    var size = Size.icon

    var body: some View {
        if Icons.has(icon) {
            Icon(icon, size: size, label: Self.name(icon))
        } else {
            Text(Self.name(icon).prefix(2).uppercased())
                .font(.system(size: size * 0.625, weight: .semibold))
                .fixedSize()
                .frame(width: size, height: size)
                .accessibilityLabel(Self.name(icon))
        }
    }

    private static func name(_ icon: String) -> String {
        icon.hasPrefix("agent-") ? String(icon.dropFirst(6)) : icon
    }
}

/// The files of the icons, each read once for every size it is drawn at.
@MainActor
enum Icons {
    private struct Key: Hashable {
        let name: String
        let size: CGFloat
    }

    private static var drawn: [Key: NSImage?] = [:]

    /// Tests, which run without the app's bundle, say where it is.
    static var folder = Bundle.main.bundleURL.appending(path: "Contents/Resources/icons") {
        didSet { drawn = [:] }
    }

    static func has(_ name: String) -> Bool { image(name, size: Size.icon) != nil }

    /// A template: whoever draws it gives it its colour.
    static func image(_ name: String, size: CGFloat) -> NSImage? {
        let key = Key(name: name, size: size)
        if let known = drawn[key] { return known }
        let image = NSImage(contentsOf: folder.appending(path: "\(name).svg"))
        image?.size = NSSize(width: size, height: size)
        image?.isTemplate = true
        drawn[key] = image
        return image
    }
}
