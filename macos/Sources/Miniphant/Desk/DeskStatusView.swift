import MphantFFI
import SwiftUI

/// The one line under the windows, in segments: the mode on a ground of its
/// own colour, the session of the focused window with its branch and what
/// changed there, or the last message; at the right the keys typed so far, how
/// many sessions wait, and the place in the text. A prompt is typed in it.
struct DeskStatusView: View {
    let status: DeskStatusLine
    let mode: DeskMode
    /// The name of the mode.
    let words: String
    let prompt: DeskPrompt?
    /// Of what the focused window shows beside a session's own screen.
    let detailIcon: String?
    let onType: (String) -> Void
    /// A click on the sessions that wait.
    let onWaiting: () -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    static let height: CGFloat = 26

    var body: some View {
        VStack(spacing: 0) {
            Line()
            HStack(spacing: Space.x14) {
                modeSegment
                middle
                    .frame(maxWidth: .infinity, alignment: .leading)
                if !status.pending.isEmpty {
                    KeyText(keys: status.pending)
                        .foregroundStyle(theme.ink)
                }
                if status.waiting > 0 { waiting }
                if !status.ruler.isEmpty {
                    Text(status.ruler)
                        .font(TextStyle.detail.font())
                        .monospacedDigit()
                        .foregroundStyle(theme.secondary)
                        .fixedSize()
                }
            }
            .padding(.trailing, Space.x12)
            .frame(maxHeight: .infinity)
        }
        .frame(height: Self.height)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(lang.t("Status line", "ステータス行"))
    }

    private var modeSegment: some View {
        let look =
            switch mode {
            case .normal, .prompt, .pick: theme.modeNormal
            case .insert: theme.modeInsert
            case .visual, .visualLine: theme.modeVisual
            case .program: theme.modeProgram
            }
        return Text(words)
            .font(TextStyle.label.font(.semibold))
            .tracking(0.24)
            .foregroundStyle(look.ink)
            .fixedSize()
            .padding(.horizontal, Space.x12)
            // The longest of them, so that a change moves nothing.
            .frame(minWidth: 92)
            .frame(maxHeight: .infinity)
            .background(look.ground)
            .accessibilityLabel(lang.t("Mode", "モード") + ", " + words)
    }

    @ViewBuilder private var middle: some View {
        if let prompt {
            HStack(spacing: Space.x6) {
                Text(prompt.label)
                    .font(TextStyle.body.font())
                    .foregroundStyle(theme.secondary)
                    .fixedSize()
                DeskField(
                    text: prompt.text, startsOnly: true, style: .body, label: prompt.label,
                    onType: onType
                )
                .id(prompt.label)
            }
        } else if let message = status.message {
            HStack(spacing: Space.x6) {
                if message.error { Icon(.circleAlert, size: Size.smallIcon) }
                Text(message.text)
                    .font(TextStyle.detail.font())
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            .foregroundStyle(message.error ? theme.danger : theme.ink)
            .help(message.text)
        } else {
            HStack(spacing: Space.x14) {
                HStack(spacing: Space.x6) {
                    if let icon = status.icon {
                        AgentMark(icon: icon, size: Size.smallIcon)
                    }
                    Text(status.name)
                        .foregroundStyle(theme.ink)
                }
                .layoutPriority(1)
                if !status.detail.isEmpty {
                    HStack(spacing: Space.x6) {
                        if let detailIcon { Icon(detailIcon, size: Size.smallIcon) }
                        Text(status.detail).truncationMode(.middle)
                    }
                }
                if let branch = status.branch {
                    HStack(spacing: Space.x6) {
                        Icon(.gitBranch, size: Size.smallIcon, label: lang.t("Branch", "ブランチ"))
                        Text(branch).truncationMode(.middle)
                    }
                    .accessibilityElement(children: .combine)
                }
                LineCounts(added: status.added, removed: status.removed)
                    .fixedSize()
            }
            .font(TextStyle.detail.font())
            .foregroundStyle(theme.secondary)
            .lineLimit(1)
        }
    }

    private var waiting: some View {
        let words =
            status.waiting == 1
            ? lang.t("1 session waits for you", "1個のセッションが待っています")
            : lang.t(
                "\(status.waiting) sessions wait for you",
                "\(status.waiting)個のセッションが待っています")
        return Button(action: onWaiting) {
            HStack(spacing: Space.x6) {
                AttentionDot()
                Text("\(status.waiting)")
                    .font(TextStyle.detail.font())
                    .monospacedDigit()
                    .foregroundStyle(theme.ink)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(words)
        .accessibilityLabel(words)
    }
}
