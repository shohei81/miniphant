import MphantFFI
import SwiftUI

/// One bot: its name and what answers for it, the ways to call it, see its
/// routines and change it, and below that its conversation.
struct BotDetailView: View {
    let model: AppModel
    let machine: MachineConnection
    let ref: BotRef

    var body: some View {
        if let bot = machine.bot(named: ref.bot) {
            let onCall = model.call.map { $0.ref == ref && $0.isUp } ?? false
            VStack(spacing: 0) {
                PaneHeader(model: model, name: bot.title, detail: bot.engineLabel) {
                    IconButton(
                        symbol: "waveform", label: onCall ? "End call" : "Call", on: onCall
                    ) {
                        if onCall {
                            model.endCall()
                        } else {
                            model.startCall(ref)
                        }
                    }
                    .disabled(!machine.control || machine.state != .connected)
                    IconButton(symbol: "clock", label: "Routines") {
                        model.routines = ref
                    }
                    IconMenu(symbol: "ellipsis", label: "More") {
                        [
                            .item("Memory…") { model.memory = ref },
                            .item("Export…") { model.exportBot(ref) },
                            .separator,
                            .item("Edit bot…", enabled: machine.control) {
                                model.botSheet = .edit(ref)
                            },
                            .item("New conversation…", enabled: machine.control) {
                                model.resettingBot = ref
                            },
                            .separator,
                            .item("Remove bot…", enabled: machine.control) {
                                model.removingBot = ref
                            },
                        ]
                    }
                }
                BotChatView(model: model, machine: machine, bot: bot)
                    // A fresh view per bot, so each gets its own draft and scroll position.
                    .id(ref)
            }
        } else if machine.state == .connected {
            EmptyNote("This bot was removed")
        } else {
            ConnectingView(machine: machine)
        }
    }
}

extension Bot {
    /// What answers for the bot: the engine, with the model when one is set.
    var engineLabel: String {
        model.map { "\(engine) · \($0)" } ?? engine
    }

    /// A row's second line: what answers, and how many routines it has.
    var detail: String {
        switch routines.count {
        case 0: engineLabel
        case 1: "\(engineLabel) · 1 routine"
        case let count: "\(engineLabel) · \(count) routines"
        }
    }
}
