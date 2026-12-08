import MphantFFI
import SwiftUI

/// One bot: its session when it runs, exactly as the Sessions tab shows it,
/// or a way to start it; its routines sit beside either in an inspector.
struct BotDetailView: View {
    let model: AppModel
    let machine: MachineConnection
    let ref: BotRef
    @AppStorage("showRoutines") private var showRoutines = true

    var body: some View {
        if let bot = machine.bot(named: ref.bot) {
            let session = machine.session(of: bot)
            content(bot, session)
                .navigationTitle(bot.title)
                .navigationSubtitle(
                    "\(machine.name) · \(bot.harness) · \(session == nil ? "stopped" : "running")"
                )
                .inspector(isPresented: $showRoutines) {
                    RoutinesView(model: model, machine: machine, ref: ref, bot: bot)
                        .inspectorColumnWidth(min: 220, ideal: 280, max: 420)
                }
                .toolbar {
                    ToolbarItemGroup {
                        Button {
                            model.removingBot = ref
                        } label: {
                            Label("Remove Bot", systemImage: "trash")
                        }
                        .help("Remove this bot")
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

    @ViewBuilder
    private func content(_ bot: Bot, _ session: Session?) -> some View {
        if let session {
            SessionContentView(model: model, machine: machine, session: session)
                // A fresh view per session, so each gets its own terminal.
                .id(SessionRef(machine: machine.id, session: session.id))
        } else {
            ContentUnavailableView {
                Label("\(bot.title) Is Not Running", systemImage: "moon.zzz")
            } description: {
                Text(
                    "Starting opens a herdr workspace on “\(machine.name)” and launches \(bot.harness) with the bot's instructions and memory."
                )
            } actions: {
                if model.startingBots.contains(ref) {
                    ProgressView("Starting…")
                        .controlSize(.small)
                } else {
                    Button("Start") { model.startBot(ref) }
                        .disabled(!machine.control)
                }
                if !machine.control {
                    ReadOnlyLine()
                }
            }
        }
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
