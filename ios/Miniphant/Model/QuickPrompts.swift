import Foundation

/// A prompt the user sends often, and what the menu calls it.
struct QuickPrompt: Codable, Equatable, Identifiable {
    var id = UUID()
    var name: String
    var text: String
}

extension QuickPrompt {
    /// One kept before prompts had names is called by its first line.
    init(from decoder: any Decoder) throws {
        let kept = try decoder.container(keyedBy: CodingKeys.self)
        id = try kept.decode(UUID.self, forKey: .id)
        text = try kept.decode(String.self, forKey: .text)
        name =
            try kept.decodeIfPresent(String.self, forKey: .name)
            ?? text.split(separator: "\n").first.map(String.init) ?? ""
    }
}

/// The quick prompts as this phone keeps them; a few to start with until the
/// user changes them.
enum QuickPrompts {
    static let key = "quickPrompts"

    static func load(from defaults: UserDefaults) -> [QuickPrompt] {
        guard let data = defaults.data(forKey: key),
            let kept = try? JSONDecoder().decode([QuickPrompt].self, from: data)
        else { return initial }
        return kept
    }

    static func save(_ prompts: [QuickPrompt], to defaults: UserDefaults) {
        defaults.set(try? JSONEncoder().encode(prompts), forKey: key)
    }

    private static var initial: [QuickPrompt] {
        [
            QuickPrompt(
                name: String(localized: "quickPrompt.continue", defaultValue: "Continue"),
                text: String(localized: "Go on where you stopped.")),
            QuickPrompt(
                name: String(localized: "Review"),
                text: String(
                    localized: "Read the changes as a strict reviewer and say what is wrong.")),
            QuickPrompt(
                name: String(localized: "Run the tests"),
                text: String(localized: "Run all tests and fix what fails.")),
            QuickPrompt(
                name: String(localized: "Commit"), text: String(localized: "Commit the changes.")),
        ]
    }
}
