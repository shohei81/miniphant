import MphantFFI
import SwiftUI

/// One bot: its conversation, with its routines beside it in an inspector.
struct BotDetailView: View {
    let model: AppModel
    let machine: MachineConnection
    let ref: BotRef
    @AppStorage("showRoutines") private var showRoutines = true

    var body: some View {
        if let bot = machine.bot(named: ref.bot) {
            BotChatView(model: model, machine: machine, bot: bot)
                // A fresh view per bot, so each gets its own draft and scroll position.
                .id(ref)
                .navigationTitle(bot.title)
                .navigationSubtitle("\(machine.name) · \(bot.engineLabel)")
                .inspector(isPresented: $showRoutines) {
                    RoutinesView(model: model, machine: machine, ref: ref, bot: bot)
                        .inspectorColumnWidth(min: 220, ideal: 280, max: 420)
                }
                .toolbar {
                    ToolbarItemGroup {
                        Group {
                            Button {
                                if model.call?.ref == ref {
                                    model.endCall()
                                } else {
                                    model.startCall(ref)
                                }
                            } label: {
                                if model.call?.ref == ref {
                                    Label("End Call", systemImage: "phone.down.fill")
                                } else {
                                    Label("Call", systemImage: "phone")
                                }
                            }
                            .help(
                                !machine.control
                                    ? "This device is paired read-only and cannot call"
                                    : model.call?.ref == ref ? "End the call" : "Talk with the bot")
                            Button {
                                model.resettingBot = ref
                            } label: {
                                Label("New Conversation", systemImage: "square.and.pencil")
                            }
                            .help("Start the conversation over")
                            Button {
                                model.botSheet = .edit(ref)
                            } label: {
                                Label("Edit Bot", systemImage: "slider.horizontal.3")
                            }
                            .help("Change the bot's title, engine or instructions")
                            Button {
                                model.removingBot = ref
                            } label: {
                                Label("Remove Bot", systemImage: "trash")
                            }
                            .help("Remove this bot")
                        }
                        .disabled(!machine.control)
                        Button {
                            showRoutines.toggle()
                        } label: {
                            Label("Routines", systemImage: "calendar.badge.clock")
                        }
                        .help("Show or hide the bot's routines")
                    }
                }
        } else if machine.state == .connected {
            ContentUnavailableView(
                "Bot Removed", systemImage: "person.crop.circle.badge.xmark",
                description: Text("This bot no longer exists on “\(machine.name)”."))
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
}

/// The work a bot starts by itself, with add and remove.
private struct RoutinesView: View {
    let model: AppModel
    let machine: MachineConnection
    let ref: BotRef
    let bot: Bot
    @ViewState private var adding = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Routines")
                    .font(.headline)
                Spacer()
                Button {
                    adding = true
                } label: {
                    Label("Add Routine", systemImage: "plus")
                }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("Add a routine")
                .disabled(!machine.control)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            if !machine.control {
                ReadOnlyLine()
                    .padding(.horizontal, 12)
                    .padding(.bottom, 8)
            }
            Divider()
            if bot.routines.isEmpty {
                Text(
                    "No routines. A routine is work the bot starts by itself, at a time of day or on an interval."
                )
                .font(.callout)
                .foregroundStyle(.secondary)
                .padding(12)
                Spacer(minLength: 0)
            } else {
                List(bot.routines, id: \.name) { routine in
                    RoutineRow(routine: routine, canRemove: machine.control) {
                        model.removeRoutine(routine.name, from: ref)
                    }
                }
            }
        }
        .sheet(isPresented: $adding) {
            RoutineSheet(machine: machine, bot: bot)
        }
    }
}

/// Name, schedule, whether it acts or only reports, and the instruction.
private struct RoutineRow: View {
    let routine: Routine
    let canRemove: Bool
    let remove: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(routine.name)
                    .fontWeight(.medium)
                    .lineLimit(1)
                Spacer()
                Button(action: remove) {
                    Label("Remove Routine “\(routine.name)”", systemImage: "trash")
                }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("Remove this routine")
                .disabled(!canRemove)
            }
            Text(schedule)
                .font(.caption)
                .foregroundStyle(.secondary)
            Text(routine.what)
                .font(.callout)
                .lineLimit(4)
        }
        .padding(.vertical, 2)
    }

    private var schedule: String {
        var parts = [routine.schedule, routine.report ? "reports only" : "acts"]
        if let until = routine.until { parts.append("until \(until)") }
        return parts.joined(separator: " · ")
    }
}
