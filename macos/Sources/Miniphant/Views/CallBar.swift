import AppKit
import MphantFFI
import SwiftUI

/// A voice call, where the composer is and in its shape: how loud the call
/// is right now, what it is doing, how long it has lasted, and the two
/// things to do about it. The conversation stays readable above.
struct CallBar: View {
    let model: AppModel
    let call: Call
    /// The bot's title, for VoiceOver.
    let title: String
    @Environment(\.theme) private var theme

    var body: some View {
        ComposerShell {
            HStack(spacing: Space.x8) {
                LevelBars(levels: call.levels)
                // The widest word of a call under way keeps the place, so
                // the time beside it stays where it is as the call changes.
                Text("Listening")
                    .hidden()
                    .overlay(alignment: .leading) { Text(word).fixedSize() }
                    .font(TextStyle.chat.font())
                    .accessibilityElement()
                    .accessibilityLabel(word)
                elapsed
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button {
                    call.toggleMute()
                } label: {
                    Text("Unmute")
                        .hidden()
                        .overlay { Text(call.muted ? "Unmute" : "Mute") }
                }
                .buttonStyle(.pill(height: Size.send))
                .help(call.muted ? "Let the bot hear you again" : "Stop the bot from hearing you")
                .accessibilityLabel(call.muted ? "Unmute" : "Mute")
                Button("End") { model.endCall() }
                    .buttonStyle(.pill(.danger, height: Size.send))
                    .help("End the call")
            }
            .frame(height: Size.send)
            .padding(.leading, Space.x16)
            .padding(.trailing, Space.x6)
            .padding(.vertical, Space.x6)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Call with \(title)")
    }

    private var word: String {
        switch call.activity {
        case .connecting: "Connecting"
        case .listening: "Listening"
        case .speaking: "Speaking"
        case .working: "Working"
        case .muted: "Muted"
        case .ended: "Ended"
        }
    }

    /// How long sound has been flowing, once it does.
    @ViewBuilder
    private var elapsed: some View {
        if let start = call.startedAt {
            TimelineView(.periodic(from: start, by: 1)) { moment in
                Text(Self.clock(moment.date.timeIntervalSince(start)))
                    .font(TextStyle.chat.font())
                    .monospacedDigit()
                    .foregroundStyle(theme.secondary)
            }
        } else {
            Color.clear.frame(height: 0)
        }
    }

    private static func clock(_ interval: TimeInterval) -> String {
        let seconds = max(0, Int(interval))
        let minutes = seconds / 60
        return minutes >= 60
            ? String(format: "%d:%02d:%02d", minutes / 60, minutes % 60, seconds % 60)
            : String(format: "%d:%02d", minutes, seconds % 60)
    }
}

/// Why a call is over without the user having ended it, until it is closed.
struct CallEnded: View {
    let model: AppModel
    let obstacle: CallObstacle

    var body: some View {
        HStack(alignment: .top, spacing: Space.x8) {
            ErrorLine(message: obstacle.message)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let settings = obstacle.settings {
                Button("Open System Settings") { NSWorkspace.shared.open(settings) }
                    .buttonStyle(.pill)
            }
            Button("Close") { model.endCall() }
                .buttonStyle(.pill)
        }
    }
}

extension Call {
    /// True from the moment a call is placed until it is over.
    var isUp: Bool {
        if case .ended = phase { false } else { true }
    }
}
