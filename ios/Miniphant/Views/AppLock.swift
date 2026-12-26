import LocalAuthentication
import SwiftUI
import UIKit

/// The lock on the app: Face ID, Touch ID or the phone's passcode, asked for
/// when the user comes back. While the app is not in front, its content is
/// covered, also in the system's list of apps.
@MainActor
@Observable
final class AppLock {
    enum Outcome {
        case opened, refused
        /// The phone has none of them set up.
        case unavailable(String)
    }

    private(set) var isLocked = false
    /// The user is away: covered, whether locked or not.
    private(set) var isCovered = false
    @ObservationIgnored private let preferences: Preferences
    /// The question that is up. What came of an earlier one opens nothing.
    @ObservationIgnored private var question: LAContext?
    @ObservationIgnored private var curtain: UIWindow?
    /// The window that had the keyboard's attention before.
    @ObservationIgnored private weak var covered: UIWindow?
    /// Whether the content is covered now: nothing under the curtain may take
    /// the keyboard then, whatever asks for it.
    private(set) static var covers = false

    init(_ preferences: Preferences) {
        self.preferences = preferences
        isLocked = preferences.locksApp
    }

    /// What opens it on this phone.
    static var name: String {
        switch kind {
        case .faceID, .opticID: "Face ID"
        case .touchID: "Touch ID"
        default: String(localized: "Passcode")
        }
    }

    static var symbol: Symbol {
        switch kind {
        case .faceID, .opticID: .scanFace
        case .touchID: .fingerprint
        default: .lock
        }
    }

    private static var kind: LABiometryType {
        let context = LAContext()
        // The kind is known only after this was asked.
        _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
        return context.biometryType
    }

    static func ask(_ context: LAContext = LAContext()) async -> Outcome {
        var problem: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &problem) else {
            return .unavailable(problem?.localizedDescription ?? "")
        }
        let opened = try? await context.evaluatePolicy(
            .deviceOwnerAuthentication, localizedReason: String(localized: "Open Miniphant"))
        return opened == true ? .opened : .refused
    }

    func changed(to phase: ScenePhase) {
        guard preferences.locksApp || isLocked else { return cover(false) }
        switch phase {
        case .background:
            // An answer that is only now on its way was given before the app
            // was left: the next one to open it is asked again.
            question?.invalidate()
            question = nil
            isLocked = true
            cover(true)
        case .active:
            if isLocked { open() } else { cover(false) }
        default:
            // Its own question puts the app in this phase too.
            if question == nil { cover(true) }
        }
    }

    func open() {
        guard question == nil else { return }
        let context = LAContext()
        question = context
        cover(true)
        Task {
            let outcome = await Self.ask(context)
            guard question === context else { return }
            question = nil
            switch outcome {
            case .opened, .unavailable:
                // Without a passcode there is nothing left to ask for, and
                // nothing the lock could keep anyone from.
                isLocked = false
                cover(false)
            case .refused: break
            }
        }
    }

    /// In a window of its own, over sheets and everything else. It is the key
    /// window: what is typed, also on an attached keyboard, would go to the
    /// terminal under it otherwise.
    private func cover(_ covers: Bool) {
        isCovered = covers
        Self.covers = covers
        guard covers else {
            guard let curtain else { return }
            curtain.isHidden = true
            self.curtain = nil
            covered?.makeKey()
            return
        }
        guard
            let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first
        else { return }
        for window in scene.windows where window !== curtain { window.endEditing(true) }
        if curtain == nil {
            covered = scene.keyWindow
            let window = UIWindow(windowScene: scene)
            window.windowLevel = .alert + 1
            window.rootViewController = UIHostingController(
                rootView: LockView(lock: self).dressed(preferences))
            curtain = window
        }
        curtain?.makeKeyAndVisible()
    }
}

/// What stands before the app while it is locked.
struct LockView: View {
    let lock: AppLock

    var body: some View {
        VStack(spacing: Space.x16) {
            Spacer()
            Icon(.miniphant, size: 72).foregroundStyle(Theme.ink)
            if lock.isLocked {
                Text("Miniphant is locked").type(.headline).foregroundStyle(Theme.ink)
                Spacer()
                Button {
                    lock.open()
                } label: {
                    HStack(spacing: Space.x8) {
                        Icon(AppLock.symbol)
                        Text("Unlock")
                    }
                }
                .buttonStyle(.pill(.primary))
            } else {
                Spacer()
            }
        }
        .padding(Space.x16)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background { Rectangle().fill(Theme.background).ignoresSafeArea() }
    }
}
