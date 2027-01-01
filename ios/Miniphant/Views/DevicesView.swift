import MphantFFI
import SwiftUI

extension DeviceKind {
    var symbol: Symbol {
        switch self {
        case .computer: .monitor
        case .phone: .smartphone
        case .tablet: .tablet
        }
    }
}

// MARK: - What is told

/// What came about without the user, a card each until it is put away.
struct NewsCards: View {
    let model: AppModel

    var body: some View {
        ForEach(model.devices.untold, id: \.self) { news in
            ToldCard(close: { model.devices.told(news) }) {
                Text(verbatim: News.text(of: news)).type(.content).foregroundStyle(Theme.ink)
                if case .removed = news[0] {
                    Text(
                        "To have the machines it shared with them here again, scan a code on one of your devices."
                    )
                    .type(.detail).foregroundStyle(Theme.secondary)
                }
            }
        }
    }
}

/// Something that happened, until its cross is pressed.
struct ToldCard<Words: View>: View {
    let close: () -> Void
    @ViewBuilder let words: Words

    var body: some View {
        HStack(alignment: .top, spacing: Space.x12) {
            VStack(alignment: .leading, spacing: Space.x4) { words }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, Space.x14)
                .accessibilityElement(children: .combine)
            IconButton(.x, "Close", size: 18, action: close)
                .padding(.top, Space.x4)
        }
        .padding(.leading, Space.x16)
        .padding(.trailing, Space.x4)
        .panel(Theme.card)
    }
}

// MARK: - The pages

/// The user's devices, each with a page of its own behind it.
struct DevicesPage: View {
    let model: AppModel
    @ViewState private var leaves = false
    @ViewState private var leaving = false

    private var devices: UserDevices { model.devices }

    var body: some View {
        Group {
            if devices.others.isEmpty { alone } else { list }
        }
        .page(String(localized: "Your devices"))
        .task(id: model.active) { if model.active { await model.refreshDevices() } }
        .modifier(asksToLeave(at: false))
    }

    private func asksToLeave(at control: Bool) -> AsksToLeave {
        AsksToLeave(isAsked: $leaves, at: control) {
            leaving = true
            Task {
                await devices.leave()
                leaving = false
            }
        }
    }

    private var alone: some View {
        EmptyPage(
            symbol: .monitorSmartphone, title: "Only this phone",
            detail: String(
                localized:
                    "Scan the code of Add a phone on a computer of yours and say there that this phone is yours. A machine added on one of your devices is then on all of them."
            )
        ) {
            Button {
                model.path.append(.addMachine(nil))
            } label: {
                HStack(spacing: Space.x8) {
                    Icon(.qrCode)
                    Text("Scan the code")
                }
            }
            .buttonStyle(.pill(.primary))
        }
    }

    private var list: some View {
        CardPage {
            let shared = listed(devices.shared.map(\.name))
            CardSection(
                footer: shared.isEmpty
                    ? nil : String(localized: "Each of them opens the sessions of \(shared).")
            ) {
                CardGroup {
                    ForEach(devices.others, id: \.id) { device in
                        Button {
                            model.path.append(.settings(.device(device.id)))
                        } label: {
                            CardRow(
                                symbol: device.kind.symbol, title: device.name,
                                detail: model.seenText(device)
                            ) { Leads() }
                        }
                    }
                }
            }
            if let own = devices.all.first(where: \.this) {
                CardSection(title: String(localized: "This phone")) {
                    CardGroup {
                        CardRow(symbol: own.kind.symbol, title: own.name, detail: own.cameText)
                            .accessibilityElement(children: .combine)
                        Button {
                            leaves = true
                        } label: {
                            CardRow(
                                symbol: .logOut, title: String(localized: "Leave"),
                                destructive: true
                            ) { if leaving { Spinner() } }
                        }
                        .disabled(leaving)
                        .modifier(asksToLeave(at: true))
                    }
                }
            }
        }
        .buttonStyle(.cardRow)
    }
}

/// Asks before this phone goes its own way, `at` its button or for the page.
private struct AsksToLeave: ViewModifier {
    @Binding var isAsked: Bool
    let at: Bool
    let leave: () -> Void

    func body(content: Content) -> some View {
        content.asks("Leave your devices?", isPresented: $isAsked, at: at) {
            Button("Leave", role: .destructive, action: leave)
        } message: {
            Text("This phone loses the machines it shares with them. They keep theirs.")
        }
    }
}

/// One of the user's other devices: how it came to be one, when it was there
/// last, and the way to be rid of it.
struct DevicePage: View {
    let model: AppModel
    let id: String
    @ViewState private var removes = false

    private var device: CircleDevice? { model.devices.others.first { $0.id == id } }

    var body: some View {
        Group {
            if let device { page(of: device) }
        }
        .onChange(of: device == nil, initial: true) { _, isGone in
            if isGone { model.path.removeAll { $0 == .settings(.device(id)) } }
        }
    }

    private func page(of device: CircleDevice) -> some View {
        let machine = model.devices.shared.first { $0.machineId == device.machine }
        return CardPage {
            if device.cameText != nil || machine != nil {
                CardGroup {
                    if let came = device.cameText {
                        CardRow(symbol: device.kind.symbol, title: came)
                            .accessibilityElement(children: .combine)
                    }
                    if let machine {
                        CardRow(
                            symbol: .laptop, title: String(localized: "Its machine"),
                            value: RowValue(text: machine.name)
                        )
                        .accessibilityElement(children: .combine)
                    }
                }
            }
            CardGroup {
                Button {
                    removes = true
                } label: {
                    CardRow(
                        symbol: .trash, title: String(localized: "Remove from everywhere"),
                        destructive: true)
                }
                .buttonStyle(.cardRow)
            }
        }
        .page(device.name, detail: model.seenText(device))
        .sheet(isPresented: $removes) {
            RemoveDeviceSheet(devices: model.devices, device: device, machine: machine?.name)
        }
    }
}

/// Asks before a device is removed everywhere, and which of those that came in
/// through it, and whether its machine, go with it.
struct RemoveDeviceSheet: View {
    let devices: UserDevices
    let device: CircleDevice
    let machine: String?
    /// Those that are not kept.
    @ViewState private var out: Set<String> = []
    @ViewState private var machineToo = true
    @ViewState private var failure: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let letIn = devices.goesWith(device)
        ScrollView {
            VStack(alignment: .leading, spacing: Space.x12) {
                HStack(spacing: Space.x10) {
                    Icon(.trash).foregroundStyle(Theme.danger)
                    Text("Remove \(device.name) from everywhere?")
                        .type(.title).foregroundStyle(Theme.ink)
                        .accessibilityAddTraits(.isHeader)
                }
                .frame(minHeight: Size.button)
                Text(
                    "\(device.name) loses access to all your machines at once. One that is off hears of it as soon as one of your devices connects to it."
                )
                .type(.detail).foregroundStyle(Theme.secondary)
                if !letIn.isEmpty {
                    Text("It let these in. Keep those you know:")
                        .type(.detail).foregroundStyle(Theme.secondary)
                    CardGroup {
                        ForEach(letIn, id: \.id) { other in
                            SwitchRow(
                                symbol: other.kind.symbol, title: other.name,
                                detail: other.sinceText,
                                isOn: Binding(
                                    get: { !out.contains(other.id) },
                                    set: {
                                        if $0 { out.remove(other.id) } else { out.insert(other.id) }
                                    }
                                ))
                        }
                    }
                }
                if let machine {
                    CardGroup {
                        SwitchRow(
                            symbol: .laptop, title: String(localized: "Its machine, too"),
                            detail: machine, isOn: $machineToo)
                    }
                }
                if let failure { ErrorLine(text: failure) }
                VStack(spacing: Space.x8) {
                    Button("Remove") {
                        do {
                            try devices.remove(
                                device, keep: letIn.filter { !out.contains($0.id) },
                                itsMachine: machine != nil && machineToo)
                            dismiss()
                        } catch {
                            failure = error.userMessage
                        }
                    }
                    .buttonStyle(.pill(.danger))
                    Button("Cancel") { dismiss() }.buttonStyle(.pill)
                }
                .padding(.top, Space.x4)
            }
            .padding(.horizontal, Space.x16)
            .padding(.top, Space.x16)
            .padding(.bottom, Space.x12)
        }
        .scrollBounceBehavior(.basedOnSize)
        .sheetPage(detents: [.medium, .large])
    }
}

extension CircleDevice {
    fileprivate var sinceText: String? {
        since.map { AppModel.since(Date(timeIntervalSince1970: TimeInterval($0))) }
    }

    /// By which device this one was added, and when.
    fileprivate var cameText: String? {
        let parts = [letInBy.map { String(localized: "Added by \($0)") }, sinceText]
        let known = parts.compactMap { $0 }
        return known.isEmpty ? nil : known.joined(separator: " · ")
    }
}

extension AppModel {
    /// When the device was last at one of the machines, as far as those that
    /// answered know.
    fileprivate func seenText(_ device: CircleDevice) -> String? {
        guard let seen = seen(device) else { return nil }
        if seen.connected { return String(localized: "Connected") }
        return seen.lastSeen.map {
            let since = Self.since(Date(timeIntervalSince1970: TimeInterval($0)))
            return String(localized: "Last seen \(since)")
        }
    }
}
