import MphantFFI
import SwiftUI

/// The icons of the app, Lucide's, drawn from `Assets.xcassets/Icons`, which
/// `design/icons/build.py` writes.
enum Symbol: String, CaseIterable, Sendable {
    case aLargeSmall = "a-large-small"
    case activity
    case appWindow = "app-window"
    case archive
    case arrowDown = "arrow-down"
    case arrowLeft = "arrow-left"
    case arrowRight = "arrow-right"
    case arrowUp = "arrow-up"
    case bell
    case bellRing = "bell-ring"
    case bot
    case camera
    case check
    case chevronDown = "chevron-down"
    case chevronLeft = "chevron-left"
    case chevronRight = "chevron-right"
    case chevronUp = "chevron-up"
    case chevronsUpDown = "chevrons-up-down"
    case circle
    case circleAlert = "circle-alert"
    case circleCheck = "circle-check"
    case circleMinus = "circle-minus"
    case circlePlus = "circle-plus"
    case circleStop = "circle-stop"
    case circleX = "circle-x"
    case clipboardPaste = "clipboard-paste"
    case clock
    case codeXml = "code-xml"
    case copy
    case cornerDownLeft = "corner-down-left"
    case ellipsis
    case externalLink = "external-link"
    case eyeOff = "eye-off"
    case file
    case fileArchive = "file-archive"
    case fileCode = "file-code"
    case fileDiff = "file-diff"
    case fileImage = "file-image"
    case fileJson = "file-json"
    case fileLock = "file-lock"
    case filePen = "file-pen"
    case fileText = "file-text"
    case fingerprint
    case gauge
    case folder
    case folderGit = "folder-git-2"
    case folderSearch = "folder-search"
    case gitBranch = "git-branch"
    case globe
    case gripVertical = "grip-vertical"
    case history
    case image
    case info
    case keyRound = "key-round"
    case keyboard
    case languages
    case laptop
    case link
    case listFilter = "list-filter"
    case listTodo = "list-todo"
    case lock
    case logOut = "log-out"
    case logs
    case messageCircleQuestion = "message-circle-question"
    case messageSquare = "message-square"
    case miniphant
    case monitor
    case monitorSmartphone = "monitor-smartphone"
    case palette
    case panelLeft = "panel-left"
    case paperclip
    case pencil
    case pin
    case plug
    case plus
    case qrCode = "qr-code"
    case refresh = "refresh-cw"
    case reset = "rotate-ccw"
    case scale
    case scanFace = "scan-face"
    case search
    case send
    case server
    case settings
    case share
    case shield
    case shieldAlert = "shield-alert"
    case slidersHorizontal = "sliders-horizontal"
    case smartphone
    case squareSlash = "square-slash"
    case squareTerminal = "square-terminal"
    case sun
    case tablet
    case terminal
    case textCursorInput = "text-cursor-input"
    case trash = "trash-2"
    case undo = "undo-2"
    case unplug
    case waypoints
    case wifiOff = "wifi-off"
    case x
    case zap

    /// The icon of a file by its name.
    static func file(_ path: String) -> Symbol { Symbol(rawValue: fileIcon(path: path)) ?? .file }
}

extension Image {
    init(symbol: Symbol) {
        self = Image(symbol.rawValue).renderingMode(.template)
    }
}

extension Image {
    /// For a menu's row: the system draws an icon there as large as it is,
    /// and the drawings are 24. In the colour of the row's words without one.
    @MainActor
    init(menu name: String, color: UInt32? = nil) {
        let side: CGFloat = 20
        let image = UIGraphicsImageRenderer(size: CGSize(width: side, height: side)).image { _ in
            let drawing = UIImage(named: name)
            (color.map { drawing?.withTintColor(uiColor($0)) } ?? drawing)?
                .draw(in: CGRect(x: 0, y: 0, width: side, height: side))
        }
        self.init(
            uiImage: image.withRenderingMode(color == nil ? .alwaysTemplate : .alwaysOriginal))
    }

    @MainActor
    init(menu symbol: Symbol) { self.init(menu: symbol.rawValue) }
}

@MainActor
extension Label where Title == Text, Icon == Image {
    /// A menu's row.
    init(_ title: LocalizedStringKey, symbol: Symbol) {
        self.init {
            Text(title)
        } icon: {
            Image(menu: symbol)
        }
    }
}

@MainActor
extension Button where Label == SwiftUI.Label<Text, Image> {
    /// A menu's row that does something.
    init(
        _ title: LocalizedStringKey, symbol: Symbol, role: ButtonRole? = nil,
        action: @escaping @MainActor () -> Void
    ) {
        self.init(role: role, action: action) { SwiftUI.Label(title, symbol: symbol) }
    }
}

/// An icon at `size` points, larger with larger text. VoiceOver passes over
/// it: what it stands for is said by the row or the button it is in.
struct Icon: View {
    let symbol: Symbol
    var size: CGFloat = 20
    @Environment(\.self) private var environment

    init(_ symbol: Symbol, size: CGFloat = 20) {
        self.symbol = symbol
        self.size = size
    }

    var body: some View {
        let side = min(max(environment.scaled(size), size), size * 1.5)
        Image(symbol: symbol).resizable().scaledToFit()
            .frame(width: side, height: side)
            .accessibilityHidden(true)
    }
}

/// An agent's mark, a prompt sign for a shell, two letters for an agent the
/// app does not know.
struct AgentMark: View {
    /// What the hub calls it; `nil` for a shell.
    let agent: String?
    var size: CGFloat = 20
    @Environment(\.self) private var environment

    var body: some View {
        let side = min(max(environment.scaled(size), size), size * 1.5)
        Group {
            if let agent, !knownAgents.contains(agent) {
                Text(verbatim: agent.prefix(2).capitalized)
                    .font(.system(size: side * 0.62, weight: .semibold))
                    .minimumScaleFactor(0.5)
            } else {
                Image(agentIcon(harness: agent)).renderingMode(.template)
                    .resizable().scaledToFit()
            }
        }
        .frame(width: side, height: side)
        .accessibilityHidden(true)
    }
}
