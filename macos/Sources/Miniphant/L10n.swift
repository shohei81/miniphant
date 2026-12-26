import SwiftUI

/// The language the app speaks. Changing it takes effect at once: views read
/// the resolved language from the environment, so nothing restarts.
enum AppLanguage: String, CaseIterable, Identifiable, Sendable {
    case system
    case english = "en"
    case japanese = "ja"

    /// The language a view draws in, after the system's preference is applied.
    enum ResolvedLanguage: Equatable, Sendable {
        case en
        case ja
    }

    var id: String { rawValue }

    private static let key = "appLanguage"

    /// The stored choice; the system's language until one is made.
    static var stored: AppLanguage {
        UserDefaults.standard.string(forKey: key).flatMap(AppLanguage.init) ?? .system
    }

    func save() {
        UserDefaults.standard.set(rawValue, forKey: Self.key)
    }

    var resolved: ResolvedLanguage {
        switch self {
        case .english: .en
        case .japanese: .ja
        case .system:
            Locale.preferredLanguages.first?.hasPrefix("ja") == true ? .ja : .en
        }
    }

    func displayName(in lang: ResolvedLanguage) -> String {
        switch self {
        case .system: lang.t("System", "システム設定")
        case .english: "English"
        case .japanese: "日本語"
        }
    }
}

private struct AppLanguageKey: EnvironmentKey {
    static let defaultValue = AppLanguage.ResolvedLanguage.en
}

extension EnvironmentValues {
    /// The language every view under here draws its words in.
    var appLanguage: AppLanguage.ResolvedLanguage {
        get { self[AppLanguageKey.self] }
        set { self[AppLanguageKey.self] = newValue }
    }
}

/// The app's words are written where they are used, in English and Japanese:
/// `lang.t("Close", "閉じる")`.
enum L10n {
    /// The language the app speaks now, for words outside its views.
    static var now: AppLanguage.ResolvedLanguage { AppLanguage.stored.resolved }
}

extension AppLanguage.ResolvedLanguage {
    func t(_ english: String, _ japanese: String) -> String {
        self == .ja ? japanese : english
    }
}
