import BotRules
import HubSession
import MphantFFI
import SwiftUI

/// The skills a bot may follow: every one on its machine, or those switched
/// on. A phone paired read-only sees them without switches.
struct SkillsScreen: View {
    let machine: HubSession
    let botName: String
    @Environment(\.dismiss) private var dismiss
    @ViewState private var failure: String?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.x16) {
                    if let bot = machine.bot(named: botName), let skills = machine.skills {
                        list(bot: bot, skills: skills)
                    } else {
                        HStack {
                            Spacer()
                            ProgressView()
                            Spacer()
                        }
                    }
                    if let failure { ErrorLine(text: failure) }
                }
                .padding(Space.x16)
            }
            .navigationTitle("Skills")
            .screen()
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task(id: machine.state == .connected) { await load() }
        }
        .tint(Theme.ink)
    }

    private var editable: Bool { machine.control && machine.state == .connected }

    @ViewBuilder
    private func list(bot: Bot, skills: [SkillInfo]) -> some View {
        let names = skills.map(\.name)
        SettingsGroup {
            SettingsRow(
                label: "All skills on \(machine.name)",
                detail: bot.skills == nil
                    ? (names.isEmpty ? "No skills yet" : names.joined(separator: ", ")) : nil
            ) {
                toggle(
                    "All skills",
                    isOn: bot.skills == nil,
                    set: { choose(SkillChoice.all($0, skills: names)) })
            }
            if let allowed = bot.skills {
                let rows = SkillChoice.rows(allowed: allowed, skills: names)
                ForEach(rows.chosen, id: \.self) { name in
                    row(name, allowed: allowed, skills: skills)
                }
                ForEach(rows.missing, id: \.self) { name in
                    SettingsRow(label: name, detail: "Not on \(machine.name)") {
                        switchOf(name, allowed: allowed)
                    }
                }
                if !rows.others.isEmpty {
                    SettingsRow(label: "Others", detail: "It may not follow these") {
                        EmptyView()
                    }
                    ForEach(rows.others, id: \.self) { name in
                        row(name, allowed: allowed, skills: skills)
                    }
                }
            }
        }
        if !machine.control {
            Text("This phone is paired read-only").font(.caption13)
                .foregroundStyle(Theme.secondary)
        }
    }

    private func row(_ name: String, allowed: [String], skills: [SkillInfo]) -> some View {
        SettingsRow(label: name, detail: skills.first { $0.name == name }?.description) {
            switchOf(name, allowed: allowed)
        }
    }

    private func switchOf(_ name: String, allowed: [String]) -> some View {
        toggle(
            name, isOn: SkillChoice.isOn(name, in: allowed),
            set: { choose(SkillChoice.setting(name, on: $0, in: allowed)) })
    }

    @ViewBuilder
    private func toggle(_ label: String, isOn: Bool, set: @escaping (Bool) -> Void) -> some View {
        if machine.control {
            Toggle(label, isOn: Binding(get: { isOn }, set: set))
                .labelsHidden()
                .tint(Theme.ink)
                .disabled(!editable)
        }
    }

    private func choose(_ skills: [String]?) {
        Task {
            do {
                try await machine.setBotSkills(skills, of: botName)
                failure = nil
            } catch {
                failure = error.userMessage
            }
        }
    }

    private func load() async {
        guard machine.state == .connected else { return }
        do {
            try await machine.loadSkills()
            failure = nil
        } catch {
            failure = error.userMessage
        }
    }
}
