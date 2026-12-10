import MphantFFI
import SwiftUI

/// A voice call, shown where the chat's message field is; the conversation
/// stays readable above it.
struct CallPanel: View {
    let model: AppModel
    let call: Call
    let bot: Bot

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: "phone.fill")
                    .foregroundStyle(.green)
                Text("Call with \(bot.title)")
                    .font(.headline)
                Spacer()
                state
            }
            if case .ended(let obstacle) = call.phase {
                ended(obstacle)
            } else {
                exchange
                approvals
                controls
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.bar)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Call with \(bot.title)")
    }

    @ViewBuilder
    private var state: some View {
        switch call.activity {
        case .connecting:
            StateLabel(text: "Connecting…", symbol: "phone.connection")
        case .listening:
            // Still on purpose: this is where a call rests, and an animated
            // symbol would redraw the window for as long as it lasts.
            StateLabel(text: "Listening", symbol: "waveform")
        case .speaking:
            StateLabel(text: "Speaking", symbol: "speaker.wave.2.fill")
        case .working:
            HStack(spacing: 6) {
                ProgressView()
                    .controlSize(.small)
                Text("Working")
            }
            .foregroundStyle(.secondary)
            .accessibilityElement(children: .combine)
        case .muted:
            StateLabel(text: "Muted", symbol: "mic.slash.fill")
        case .ended:
            StateLabel(text: "Ended", symbol: "phone.down.fill")
        }
    }

    /// What was said last on each side, as the hub wrote it into the chat.
    @ViewBuilder
    private var exchange: some View {
        if let heard = call.heard {
            Label {
                Text(heard)
                    .lineLimit(2)
            } icon: {
                Image(systemName: "person.wave.2")
            }
            .foregroundStyle(.secondary)
            .accessibilityLabel("You: \(heard)")
        }
        if let reply = call.reply {
            // The whole of it is in the chat above.
            Text(Markdown.plainText(reply, limit: 400))
                .lineLimit(3)
                .accessibilityLabel("\(bot.title): \(reply)")
        }
    }

    /// Answered here with the buttons, never by voice.
    @ViewBuilder
    private var approvals: some View {
        let waiting = call.machine.approvals.filter { $0.bot == bot.name }
        ForEach(waiting, id: \.id) { approval in
            ApprovalCard(
                model: model,
                pending: AppModel.PendingApproval(machine: call.machine, approval: approval))
        }
    }

    private var controls: some View {
        HStack {
            Button {
                call.toggleMute()
            } label: {
                Label(
                    call.muted ? "Unmute" : "Mute",
                    systemImage: call.muted ? "mic.slash.fill" : "mic.fill")
            }
            .help(call.muted ? "Let the bot hear you again" : "Stop the bot from hearing you")
            Spacer()
            Button(role: .destructive) {
                model.endCall()
            } label: {
                Label("End", systemImage: "phone.down.fill")
            }
            .tint(.red)
            .help("End the call")
        }
    }

    private func ended(_ obstacle: CallObstacle) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(obstacle.message, systemImage: "exclamationmark.triangle")
                .textSelection(.enabled)
            HStack {
                if let settings = obstacle.settings {
                    Button("Open System Settings") { NSWorkspace.shared.open(settings) }
                }
                Spacer()
                Button("Close") { model.endCall() }
            }
        }
    }
}

private struct StateLabel: View {
    let text: String
    let symbol: String

    var body: some View {
        Label(text, systemImage: symbol)
            .foregroundStyle(.secondary)
    }
}
