import HubSession
import MphantFFI
import SwiftUI
import UIKit

/// Another machine that wants to connect to one of the user's.
struct Ask: Identifiable {
    struct ID: Hashable {
        let machine: UUID
        let ask: UInt64
    }

    let machine: HubSession
    let wants: WantsIn

    var id: ID { ID(machine: machine.id, ask: wants.ask) }
}

/// What is asked over whatever is on screen.
enum Asked: Identifiable {
    /// Whether another machine is let in to one of the user's.
    case letIn(Ask)
    /// Whether the user's devices and those of another become one.
    case join(Joining)
    /// Whether the user's other devices get a machine, by its hub's id.
    case share(machine: String, Sharing)

    enum ID: Hashable {
        case letIn(Ask.ID), join(UInt64), share(String)
    }

    var id: ID {
        switch self {
        case .letIn(let ask): .letIn(ask.id)
        case .join(let joining): .join(joining.number)
        case .share(let machine, _): .share(machine)
        }
    }
}

/// A card with a question over whatever is on screen, sheets included: in a
/// window of its own, under the one of the lock.
@MainActor
final class AskWindow {
    private var window: UIWindow?

    func show(_ asked: Asked?, of model: AppModel) {
        guard asked != nil else {
            window = nil
            return
        }
        guard window == nil,
            let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
                .first
        else { return }
        // The keyboard would stand over it.
        scene.windows.forEach { $0.endEditing(true) }
        let window = UIWindow(windowScene: scene)
        window.windowLevel = .alert
        window.backgroundColor = .clear
        let host = UIHostingController(
            rootView: AskOverlay(model: model).dressed(model.preferences))
        host.view.backgroundColor = .clear
        host.view.accessibilityViewIsModal = true
        window.rootViewController = host
        window.isHidden = false
        self.window = window
    }
}

/// Whoever asks first; the next one follows it.
struct AskOverlay: View {
    let model: AppModel

    var body: some View {
        ZStack(alignment: .bottom) {
            // Not to be tapped away: that would leave the other side waiting.
            Color.black.opacity(0.4).ignoresSafeArea().accessibilityHidden(true)
            if let asked = model.card {
                ViewThatFits(in: .vertical) {
                    card(asked)
                    ScrollView { card(asked) }
                }
                .id(asked.id)
                .background {
                    UnevenRoundedRectangle(
                        topLeadingRadius: Radius.panel, topTrailingRadius: Radius.panel
                    )
                    .fill(Theme.raised).ignoresSafeArea()
                }
            }
        }
        .onChange(of: model.card?.id, initial: true) {
            UIAccessibility.post(notification: .screenChanged, argument: nil)
        }
    }

    private func card(_ asked: Asked) -> some View {
        Group {
            switch asked {
            case .letIn(let ask): AskCard(ask: ask, model: model)
            case .join(let joining): JoinCard(joining: joining, model: model)
            case .share(let machine, let sharing):
                ShareCard(machine: machine, sharing: sharing, model: model)
            }
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.x16)
        .padding(.top, 32)
        .padding(.bottom, Space.x12)
    }
}

extension View {
    /// Sets `settled` once `value` has been on screen long enough to be meant
    /// by a tap. The card may have come, or changed, under a finger on its way
    /// to something else: that gives nothing away.
    fileprivate func settles<Value: Equatable>(_ value: Value, _ settled: Binding<Value?>)
        -> some View
    {
        task(id: value) {
            guard (try? await Task.sleep(for: .milliseconds(500))) != nil else { return }
            settled.wrappedValue = value
        }
    }
}

/// What a card asks, over its answers.
private struct AskedWords: View {
    let symbol: Symbol
    let title: String
    let detail: String

    var body: some View {
        Badge(symbol: symbol, size: 56)
        VStack(spacing: Space.x4) {
            Text(verbatim: title).type(.headline).foregroundStyle(Theme.ink)
                .accessibilityAddTraits(.isHeader)
            Text(verbatim: detail).type(.detail).foregroundStyle(Theme.secondary)
        }
    }
}

/// Whether to join the devices of another, whose code was just used here.
/// Neither answer stands out.
struct JoinCard: View {
    let joining: Joining
    let model: AppModel
    @ViewState private var settled: Joining?

    var body: some View {
        VStack(spacing: Space.x12) {
            AskedWords(
                symbol: .monitorSmartphone, title: joining.title, detail: joining.meaning)
            VStack(spacing: Space.x8) {
                Button("Join") { if settled == joining { model.devices.join(joining) } }
                Button {
                    model.devices.decline(joining)
                } label: {
                    if let machine = model.name(of: joining.machineId) {
                        Text("Only \(machine)")
                    } else {
                        Text("Not now")
                    }
                }
            }
            .buttonStyle(.pill)
            .padding(.top, Space.x4)
        }
        .settles(joining, $settled)
    }
}

/// Whether the user's other devices get a machine, too.
struct ShareCard: View {
    let machine: String
    let sharing: Sharing
    let model: AppModel
    @ViewState private var busy = false
    @ViewState private var failure: String?
    @ViewState private var settled: Sharing?

    var body: some View {
        let name = model.name(of: machine) ?? ""
        let others = listed(sharing.others.map(\.name))
        VStack(spacing: Space.x12) {
            AskedWords(
                symbol: .monitorSmartphone,
                title: sharing.first
                    ? String(localized: "Are these your devices?")
                    : String(localized: "Give \(name) to your other devices too?"),
                detail: sharing.first
                    ? String(localized: "They open the sessions of \(name) then: \(others)")
                    : others)
            if let failure { ErrorLine(text: failure) }
            VStack(spacing: Space.x8) {
                Button(action: give) {
                    HStack(spacing: Space.x8) {
                        if busy { Spinner() }
                        Text("Give")
                    }
                }
                // Whose devices these are the user has yet to say.
                .buttonStyle(.pill(sharing.first ? .standard : .primary))
                Button("Only here") { model.devices.keepHere(machine) }.buttonStyle(.pill)
            }
            .disabled(busy)
            .padding(.top, Space.x4)
        }
        .settles(sharing, $settled)
    }

    private func give() {
        guard settled == sharing else { return }
        busy = true
        failure = nil
        Task {
            // Given, it is not asked any more, and this card goes.
            do { try await model.devices.share(machine) } catch {
                failure = error.userMessage
                busy = false
            }
        }
    }
}

private struct AskCard: View {
    let ask: Ask
    let model: AppModel
    @ViewState private var busy = false
    @ViewState private var failure: String?
    /// The request that has been on screen long enough to be meant by a tap.
    @ViewState private var settled: WantsIn?

    var body: some View {
        let asker = ask.wants.name
        let asked = model.name(of: ask.machine)
        VStack(spacing: Space.x12) {
            AskedWords(
                symbol: ask.wants.kind.symbol,
                title: String(localized: "\(asker) wants to connect"),
                detail: String(localized: "It asks \(asked), on the same network."))
            Digits(number: ask.wants.number)
            Text("Is this number on its screen?").type(.detail).foregroundStyle(Theme.secondary)
            if let failure { ErrorLine(text: failure) }
            VStack(spacing: Space.x8) {
                Button("Allow") { answer(.allow) }.buttonStyle(.pill(.primary))
                if ask.wants.both {
                    Button("Allow both ways") { answer(.allowBoth) }.buttonStyle(.pill)
                }
                Button("Refuse") { answer(.refuse) }.buttonStyle(.pill(.danger))
            }
            .disabled(busy)
            .padding(.top, Space.x4)
            Group {
                if ask.wants.both {
                    Text(
                        "Allowed, \(asker) may type in the sessions of \(asked). Both ways, \(asked) also in those of \(asker)."
                    )
                } else {
                    Text("\(asker) may type in the sessions of \(asked)")
                }
            }
            .type(.caption).foregroundStyle(Theme.secondary)
        }
        .settles(ask.wants, $settled)
    }

    private func answer(_ answer: AskAnswer) {
        // Refusing does no harm.
        guard answer == .refuse || settled == ask.wants else { return }
        busy = true
        failure = nil
        Task {
            // Taken, it ends the asking, and with it this card.
            do { try await ask.machine.answer(ask: ask.wants.ask, answer) } catch {
                failure = error.userMessage
                busy = false
            }
        }
    }
}

/// Six digits in two groups, to be compared with another screen.
struct Digits: View {
    let number: String
    @Environment(\.self) private var environment

    var body: some View {
        HStack(spacing: environment.scaled(20)) {
            Text(verbatim: String(number.prefix(3)))
            Text(verbatim: String(number.dropFirst(3)))
        }
        .font(.system(size: environment.scaled(52), weight: .semibold))
        .monospacedDigit()
        .kerning(1)
        .lineLimit(1)
        .minimumScaleFactor(0.5)
        .foregroundStyle(Theme.ink)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: number).speechSpellsOutCharacters())
    }
}
