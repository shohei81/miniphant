import ConnectionRules
import HubSession
import MphantFFI
import SwiftUI

/// Where Tailscale is got, and opened once it is there.
@MainActor private func openTailscale() {
    UIApplication.shared.open(URL(string: "https://apps.apple.com/app/tailscale/id1470499037")!)
}

/// How to reach a machine away from home, for somebody who has never heard of
/// Tailscale. Each step is ticked once the phone sees that it is done.
struct AnywherePage: View {
    let model: AppModel
    let machine: HubSession

    var body: some View {
        let name = model.name(of: machine)
        let here = model.place.tailscale
        let there = model.isOnTailscale(machine)
        let proven = model.proven.contains(machine.id)
        CardPage {
            Text(
                "At home the two find each other. Elsewhere they need a private network, and Tailscale makes one. Tailscale is an app of another company, with an account of its own, free for personal use."
            )
            .type(.control).foregroundStyle(Theme.secondary)
            CardGroup {
                step(String(localized: "Get Tailscale on this phone"), done: here || proven) {
                    Button("Get it", action: openTailscale).buttonStyle(.smallPill)
                }
                step(
                    String(localized: "Sign in and turn it on"), done: here,
                    detail: String(
                        localized:
                            "Remember the account: it has to be the same on \(name). If another VPN is on, this one takes its place."
                    )
                ) {
                    if proven {
                        Button("Open Tailscale", action: openTailscale).buttonStyle(.smallPill)
                    }
                }
                step(
                    String(localized: "The same on \(name)"), done: there,
                    detail: String(
                        localized:
                            "At home, open Miniphant there: Settings › Devices › Use from anywhere. Sign in with the same account."
                    ))
                step(
                    String(localized: "Miniphant tries it by itself"), done: proven,
                    detail: String(localized: "Leave this page open for a moment.")
                ) {
                    if here, there, !proven { Spinner() }
                }
            }
            if proven, here {
                Text("Leave Tailscale on here and there: \(name) works from anywhere now.")
                    .type(.control).foregroundStyle(Theme.ink)
            }
        }
        .page(String(localized: "Use \(name) from anywhere"))
        .task(id: model.active) {
            while model.active, !Task.isCancelled, !model.proven.contains(machine.id) {
                model.lookAround()
                await model.tryFromAnywhere(machine)
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    private func step<Control: View>(
        _ title: String, done: Bool, detail: String? = nil,
        @ViewBuilder control: () -> Control = { EmptyView() }
    ) -> some View {
        CardRow(symbol: done ? .check : .circle, title: title, detail: done ? nil : detail) {
            if !done { control() }
        }
        .accessibilityElement(children: .contain)
        .accessibilityValue(done ? Text("Done") : Text(verbatim: ""))
    }
}

/// Why nothing comes from a machine, and the button to what helps. It waits a
/// moment: a phone that changes its network is back within that.
struct AwayCard: View {
    let model: AppModel
    let machine: HubSession
    let silence: Silence
    /// The page it is on; `nil` in the list.
    var from: Screen?
    @ViewState private var isSilent = false

    var body: some View {
        // There from the start: what is empty has no task.
        VStack(spacing: 0) {
            if isSilent {
                VStack(alignment: .leading, spacing: Space.x8) {
                    Text(verbatim: title).type(.contentStrong).foregroundStyle(Theme.ink)
                        .accessibilityAddTraits(.isHeader)
                    Text(verbatim: detail).type(.detail).foregroundStyle(Theme.secondary)
                    switch silence {
                    case .offline, .asleep: EmptyView()
                    case .tailscaleOff:
                        Button("Open Tailscale", action: openTailscale).buttonStyle(.pill(.primary))
                    case .homeOnly:
                        Button("Set it up") { model.open(.anywhere(machine.id), from: from) }
                            .buttonStyle(.pill(.primary))
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Space.x16)
                .panel(Theme.card)
                .padding(.top, Space.x8)
            }
        }
        .task {
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled { isSilent = true }
        }
    }

    private var name: String { model.name(of: machine) }

    private var title: String {
        switch silence {
        case .offline: String(localized: "This phone is offline")
        case .asleep: String(localized: "\(name) may be asleep")
        case .tailscaleOff: String(localized: "Turn on Tailscale here")
        case .homeOnly: String(localized: "\(name) is reached at home only")
        }
    }

    private var detail: String {
        switch silence {
        case .offline:
            String(localized: "Turn on Wi-Fi or mobile data, and this goes on by itself.")
        case .asleep: String(localized: "Wake it, or turn it on, and this goes on by itself.")
        case .tailscaleOff: String(localized: "Away from home, that is the way to \(name).")
        case .homeOnly:
            String(
                localized:
                    "This goes on by itself once you are back. To reach it from anywhere, set that up: half of it now, the rest at home."
            )
        }
    }
}
