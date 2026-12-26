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

/// The card with the six digits, over whatever is on screen, sheets included:
/// in a window of its own, under the one of the lock.
@MainActor
final class AskWindow {
    private var window: UIWindow?

    func show(_ ask: Ask?, of model: AppModel) {
        guard ask != nil else {
            window = nil
            return
        }
        guard window == nil,
            let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first
        else { return }
        // The keyboard would stand over it.
        scene.windows.forEach { $0.endEditing(true) }
        let window = UIWindow(windowScene: scene)
        window.windowLevel = .alert
        window.backgroundColor = .clear
        let host = UIHostingController(rootView: AskOverlay(model: model).dressed(model.preferences))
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
            if let ask = model.ask {
                ViewThatFits(in: .vertical) {
                    AskCard(ask: ask, model: model)
                    ScrollView { AskCard(ask: ask, model: model) }
                }
                .id(ask.id)
                .background {
                    UnevenRoundedRectangle(
                        topLeadingRadius: Radius.panel, topTrailingRadius: Radius.panel
                    )
                    .fill(Theme.raised).ignoresSafeArea()
                }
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
            Badge(symbol: symbol, size: 56)
            VStack(spacing: Space.x4) {
                Text("\(asker) wants to connect").type(.headline).foregroundStyle(Theme.ink)
                    .accessibilityAddTraits(.isHeader)
                Text("It asks \(asked), on the same network.").type(.detail)
                    .foregroundStyle(Theme.secondary)
            }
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
        .task(id: ask.wants) {
            guard (try? await Task.sleep(for: .milliseconds(500))) != nil else { return }
            settled = ask.wants
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.x16)
        .padding(.top, 32)
        .padding(.bottom, Space.x12)
    }

    private var symbol: Symbol {
        switch ask.wants.kind {
        case .computer: .monitor
        case .phone: .smartphone
        case .tablet: .tablet
        }
    }

    private func answer(_ answer: AskAnswer) {
        // The card may have come, or changed, under a finger on its way to
        // something else: that allows nothing. Refusing does no harm.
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
