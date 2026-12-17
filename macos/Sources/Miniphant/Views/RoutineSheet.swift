import AppKit
import HubSession
import MphantFFI
import SwiftUI

/// The work a bot starts by itself: its routines, with add and remove.
struct RoutinesSheet: View {
    let model: AppModel
    let ref: BotRef

    @Environment(\.dismiss) private var dismiss
    @ViewState private var adding = false
    @ViewState private var failure: String?
    /// The routine whose removal is on its way to the hub.
    @ViewState private var removing: String?

    var body: some View {
        if let machine = model.machine(id: ref.machine), let bot = machine.bot(named: ref.bot) {
            SheetFrame(
                title: "Routines",
                message:
                    "What \(bot.title) does by itself, at a time of day or on an interval.",
                width: Size.wideSheet
            ) {
                if bot.routines.isEmpty {
                    DetailText("No routines yet")
                } else {
                    SettingsGroup {
                        ForEach(bot.routines, id: \.name) { routine in
                            SettingsRow(label: routine.name, detail: detail(of: routine)) {
                                Button("Remove") { remove(routine, on: machine) }
                                    .buttonStyle(.pill(height: Size.smallButton))
                                    .disabled(!machine.control || removing != nil)
                                    .accessibilityLabel("Remove routine “\(routine.name)”")
                            }
                        }
                    }
                }
                if !machine.control {
                    DetailText("This device is paired read-only")
                }
                if let failure {
                    ErrorLine(message: failure)
                }
            } actions: {
                Button("Add routine") { adding = true }
                    .buttonStyle(.pill)
                    .disabled(!machine.control)
                Button("Done") { dismiss() }
                    .buttonStyle(.pill(.primary))
                    .keyboardShortcut(.defaultAction)
            }
            .onExitCommand { dismiss() }
            .sheet(isPresented: $adding) {
                RoutineSheet(machine: machine, bot: bot)
            }
        } else {
            // The bot is gone, and its routines with it.
            Color.clear.onAppear { dismiss() }
        }
    }

    /// When it runs, whether it acts or only reports, and the instruction.
    private func detail(of routine: Routine) -> String {
        var parts = [routine.schedule, routine.report ? "reports only" : "acts"]
        if let until = routine.until { parts.append("until \(until)") }
        return parts.joined(separator: " · ") + "\n" + routine.what
    }

    private func remove(_ routine: Routine, on machine: HubSession) {
        removing = routine.name
        Task {
            do {
                try await machine.removeRoutine(routine.name, bot: ref.bot)
                failure = nil
            } catch {
                failure = error.userMessage
            }
            removing = nil
        }
    }
}

/// Adds a routine to a bot, or changes or removes one: what to do, and
/// either a time of day with optional weekdays or an interval.
struct RoutineSheet: View {
    let machine: HubSession
    let bot: Bot
    /// The routine being changed; `nil` for a new one.
    var editing: Routine?

    @Environment(\.dismiss) private var dismiss
    @ViewState private var name = ""
    @ViewState private var what = ""
    @ViewState private var timing = Timing.timeOfDay
    @ViewState private var time =
        Calendar.current.date(bySettingHour: 8, minute: 0, second: 0, of: Date()) ?? Date()
    @ViewState private var days: Set<Weekday> = []
    @ViewState private var interval = 30
    @ViewState private var unit = IntervalUnit.minutes
    @ViewState private var reportOnly = false
    @ViewState private var ends = false
    @ViewState private var lastDay = Date()
    @ViewState private var failure: String?
    @ViewState private var busy = false

    private enum Timing {
        case timeOfDay, interval
    }

    /// Weekdays as the hub names them.
    private enum Weekday: String, CaseIterable, Identifiable {
        case mon, tue, wed, thu, fri, sat, sun

        var id: String { rawValue }
        var label: String { rawValue.capitalized }
    }

    private enum IntervalUnit: String {
        case minutes = "m"
        case hours = "h"
    }

    var body: some View {
        SheetFrame(
            title: editing == nil ? "New routine" : "Change routine", message: "For \(bot.title)",
            width: Size.wideSheet
        ) {
            VStack(alignment: .leading, spacing: Space.x12) {
                Field(label: "Name") {
                    if let editing {
                        Text(editing.name)
                            .text(.body)
                    } else {
                        TextBox(label: "Name", prompt: "a-z, 0-9 and -", text: $name)
                    }
                }
                Field(label: "What") {
                    TextBox(
                        label: "What", prompt: "The instruction, in your words", text: $what,
                        lines: 3...6)
                }
                Field(label: "Runs") {
                    Tabs(
                        selection: $timing,
                        items: [
                            TabItem(value: Timing.timeOfDay, title: "At a time of day"),
                            TabItem(value: Timing.interval, title: "On an interval"),
                        ])
                }
                switch timing {
                case .timeOfDay:
                    Field(label: "Time") {
                        DateField(selection: $time, elements: .hourMinute)
                            .fixedSize()
                            .fieldBox()
                    }
                    Field(
                        label: "Days",
                        note: "Every day when none is chosen. The time is “\(machine.name)”'s own."
                    ) {
                        HStack(spacing: Space.x2) {
                            ForEach(Weekday.allCases) { day in
                                ChoicePill(title: day.label, isOn: selected(day))
                            }
                        }
                    }
                case .interval:
                    Field(label: "Every") {
                        HStack(spacing: Space.x8) {
                            TextField("Interval", value: $interval, format: .number)
                                .fieldBox()
                                .frame(width: Size.numberField)
                            Select(
                                label: "Unit", selection: $unit,
                                options: [
                                    SelectOption(value: IntervalUnit.minutes, title: "minutes"),
                                    SelectOption(value: IntervalUnit.hours, title: "hours"),
                                ], tall: true)
                        }
                    }
                }
                SettingsGroup {
                    SettingsRow(
                        label: "Report only",
                        detail: "The bot changes nothing and only tells you what it found"
                    ) {
                        Switch(label: "Report only", isOn: $reportOnly)
                    }
                    SettingsRow(label: "Ends") {
                        Switch(label: "Ends", isOn: $ends)
                    }
                    if ends {
                        SettingsRow(label: "Last day") {
                            DateField(selection: $lastDay, elements: .yearMonthDay)
                                .fixedSize()
                                .fieldBox()
                        }
                    }
                }
            }
            if let failure {
                ErrorLine(message: failure)
            }
        } actions: {
            if editing != nil {
                Button("Remove", action: remove)
                    .buttonStyle(.pill)
                    .disabled(busy)
                Spacer(minLength: 0)
            }
            Button("Cancel") { dismiss() }
                .buttonStyle(.pill)
                .keyboardShortcut(.cancelAction)
            Button(editing == nil ? "Add" : "Save", action: add)
                .buttonStyle(.pill(.primary))
                .keyboardShortcut(.defaultAction)
                .disabled(busy || !isComplete)
        }
        .onAppear(perform: prefill)
    }

    /// What the routine being changed has now.
    private func prefill() {
        guard let editing else { return }
        name = editing.name
        what = editing.what
        if let at = editing.at {
            timing = .timeOfDay
            let clock = at.split(separator: ":").compactMap { Int($0) }
            if clock.count == 2 {
                time =
                    Calendar.current.date(
                        bySettingHour: clock[0], minute: clock[1], second: 0, of: Date()) ?? time
            }
            days = Set(editing.days.compactMap(Weekday.init(rawValue:)))
        } else if let every = editing.every, let number = Int(every.dropLast()) {
            timing = .interval
            switch every.last {
            case "h":
                unit = .hours
                interval = number
            case "d":
                unit = .hours
                interval = number * 24
            default:
                unit = .minutes
                interval = number
            }
        }
        reportOnly = editing.report
        if let until = editing.until {
            let parts = until.split(separator: "-").compactMap { Int($0) }
            if parts.count == 3,
                let day = Calendar(identifier: .gregorian).date(
                    from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
            {
                ends = true
                lastDay = day
            }
        }
    }

    private var isComplete: Bool {
        !name.trimmingCharacters(in: .whitespaces).isEmpty
            && !what.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && (timing == .timeOfDay || interval > 0)
    }

    private func selected(_ day: Weekday) -> Binding<Bool> {
        Binding(
            get: { days.contains(day) },
            set: { isOn in
                if isOn { days.insert(day) } else { days.remove(day) }
            })
    }

    private var routine: Routine {
        // The hub reads plain digits; the user's calendar may not be Gregorian.
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .current
        let clock = calendar.dateComponents([.hour, .minute], from: time)
        let day = calendar.dateComponents([.year, .month, .day], from: lastDay)
        return Routine(
            name: name.trimmingCharacters(in: .whitespaces),
            what: what.trimmingCharacters(in: .whitespacesAndNewlines),
            at: timing == .timeOfDay
                ? String(format: "%02d:%02d", clock.hour ?? 0, clock.minute ?? 0) : nil,
            days: timing == .timeOfDay
                ? Weekday.allCases.filter(days.contains).map(\.rawValue) : [],
            every: timing == .interval ? "\(interval)\(unit.rawValue)" : nil,
            report: reportOnly,
            until: ends
                ? String(format: "%04d-%02d-%02d", day.year ?? 0, day.month ?? 0, day.day ?? 0)
                : nil,
            // Derived by the hub; ignored when sending.
            schedule: "")
    }

    /// Adds the routine, or replaces the one of the same name.
    private func add() {
        busy = true
        Task {
            do {
                try await machine.setRoutine(routine, bot: bot.name)
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }

    private func remove() {
        guard let editing else { return }
        busy = true
        Task {
            do {
                try await machine.removeRoutine(editing.name, bot: bot.name)
                dismiss()
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
