import HubSession
import MphantFFI
import Observation
import SwiftUI

extension Question {
    /// What the card and the notification say is asked: an approval in plain
    /// words, a question as the agent puts it.
    var heading: String {
        guard kind == .approval else {
            return text.isEmpty ? title ?? String(localized: "Waiting for your answer") : text
        }
        guard let code else { return String(localized: "Allow this?") }
        return Self.isPatch(code)
            ? String(localized: "Change this file?") : String(localized: "Run this command?")
    }

    /// What else there is to say under the heading, without the agent's own
    /// `Do you want to proceed?`, which says no more than the heading does;
    /// without a command it may be all there is.
    var explanation: String? {
        guard kind == .approval else { return nil }
        var lines = text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        if let last = lines.last?.trimmingCharacters(in: .whitespaces),
            last.hasSuffix("?") || last.hasSuffix("？"),
            code != nil || lines.count > 1
        {
            lines.removeLast()
        }
        let rest = lines.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        return rest.isEmpty ? nil : rest
    }

    /// A change to a file rather than a command.
    static func isPatch(_ code: String) -> Bool {
        let lines = code.split(separator: "\n")
        if lines.contains(where: { $0.hasPrefix("@@ ") || $0.hasPrefix("diff --git ") }) {
            return true
        }
        // Agents show a change with line numbers, or with its signs alone.
        let changed = lines.count { $0.contains(/^\s*\d*\s*[+\-](\s|\S)/) }
        return changed > 0 && lines.allSatisfy { $0.contains(/^\s*(\d+\s|[+\-]|\d+$|\.\.\.|…)/) }
    }

    /// The title of its notification: what an approval is of. A question is
    /// said in full under the title, which is one line and would only repeat
    /// its beginning.
    var noticeTitle: String? { kind == .approval ? heading : nil }

    /// What its notification says, at most six lines of it, from its beginning;
    /// and whether that and its buttons are all there is to know. Else it cannot
    /// be answered there.
    var notice: (text: String, isWhole: Bool) {
        let whole = [explanation, code].compactMap { $0 }
        let lines = (whole.isEmpty ? text : whole.joined(separator: "\n")).split(separator: "\n")
            .map { String($0.replacing(/\s+$/, with: "")) }.filter { !$0.isEmpty }
        let fits = !cut && lines.reduce(0) { $0 + Self.rows($1) } <= Self.noticeRows
        let isSaid = buttons.allSatisfy {
            Self.rows($0.name) == 1 && (kind == .question || $0.explanation == nil)
        }
        if fits { return (lines.joined(separator: "\n"), isSaid) }
        // One row offers the rest.
        var (shown, room) = ([String](), Self.noticeRows - 1)
        for line in lines where room > 0 {
            var part = line
            while Self.rows(part) > room {
                part.removeLast(max(1, part.count - room * Self.columns))
            }
            shown.append(part)
            room -= Self.rows(part)
            if part != line { break }
        }
        let offer = String(localized: "Show all of it?")
        return ((cut ? [offer] + shown : shown + [offer]).joined(separator: "\n"), false)
    }

    private static let noticeRows = 6
    /// What a line of a notification holds on the narrowest phone.
    private static let columns = 36

    /// How many lines a line takes in a notification; a Japanese character is
    /// as wide as two others.
    private static func rows(_ line: String) -> Int {
        let width = line.unicodeScalars.reduce(0) { $0 + ($1.value < 0x1100 ? 1 : 2) }
        return max(1, (width + columns - 1) / columns)
    }

    /// The answers in the order of an approval's buttons: what allows once,
    /// what allows more, what else there is, the refusal.
    var buttons: [Choice] {
        func rank(_ choice: Choice) -> Int {
            switch choice.kind {
            case .allow: 0
            case .allowMore: 1
            case .pick: 2
            case .deny: 3
            }
        }
        return choices.enumerated().sorted {
            (rank($0.element), $0.offset) < (rank($1.element), $1.offset)
        }
        .map(\.element)
    }
}

extension Choice {
    private static var mark: Regex<Substring> { /\s*\((?i:recommended|推奨|おすすめ)\)\s*$/ }

    /// Whether the agent itself recommends it.
    var isRecommended: Bool { label.contains(Self.mark) || detail?.contains(Self.mark) == true }

    /// The answer without the agent's word that it recommends it, which the
    /// row shows as a tag.
    var name: String { label.replacing(Self.mark, with: "") }
    var explanation: String? {
        detail.map { $0.replacing(Self.mark, with: "") }.flatMap { $0.isEmpty ? nil : $0 }
    }
}

/// What became of a question, in one quiet line: `Allowed once · npm install`.
struct Answer: Equatable, Identifiable {
    let id = UUID()
    let at: Date
    let text: String
    let symbol: Symbol

    init(_ choice: Choice, own words: String?, to question: Question, at: Date = .now) {
        self.at = at
        let said =
            switch choice.kind {
            case .allow: String(localized: "Allowed once")
            case .allowMore: String(localized: "Allowed")
            case .deny: String(localized: "Refused")
            case .pick: words ?? choice.name
            }
        let about = question.code?.split(separator: "\n").first.map {
            $0.trimmingCharacters(in: .whitespaces)
        }
        text = [said, about].compactMap { $0 }.joined(separator: " · ")
        symbol = question.kind == .approval ? .shield : .messageCircleQuestion
    }
}

/// Which question a card has shown long enough, in one place, to be meant by
/// a tap. One may come up, change or move under a finger on its way to
/// something else: that answers nothing.
@MainActor
@Observable
final class Standing {
    /// Nothing while it is too new.
    private var settled: Question?
    @ObservationIgnored private var shown: Question?
    @ObservationIgnored private var place = CGRect.zero
    @ObservationIgnored private var wait: Task<Void, Never>?
    private let pause: Duration

    init(after pause: Duration = .milliseconds(500)) { self.pause = pause }

    func takes(_ question: Question?) -> Bool { question != nil && question == settled }

    /// `question` is on show from now on, if it was not before.
    func show(_ question: Question?) {
        guard question != shown else { return }
        shown = question
        begin()
    }

    /// `place`: where it is but for what the user scrolled. The same but for
    /// how it was rounded is the same.
    func move(to place: CGRect) {
        let old = self.place
        guard
            abs(place.minX - old.minX) > 1 || abs(place.minY - old.minY) > 1
                || abs(place.width - old.width) > 1 || abs(place.height - old.height) > 1
        else { return }
        self.place = place
        begin()
    }

    private func begin() {
        wait?.cancel()
        if settled != nil { settled = nil }
        guard let shown else { return }
        wait = Task { [weak self, pause] in
            guard (try? await Task.sleep(for: pause)) != nil else { return }
            self?.settled = shown
        }
    }
}

/// Reads what a waiting session asks, again and again while that is on show,
/// and answers it: the hub looks at the question once more before a key is
/// pressed. The session's screen and the list share one.
@MainActor
@Observable
final class QuestionReader {
    private(set) var question: Question?
    /// The answers given here, which the agents' transcripts do not have.
    private(set) var answers: [Answer] = []
    private(set) var note: String?
    private(set) var failure: String?
    private(set) var busy = false
    /// What was answered, which may still be on the agent's screen for a
    /// moment.
    private var answered: String?
    private let every: Duration
    /// Where it is on show; the last to come asks for all, beginning at once.
    @ObservationIgnored private var lookers: [UUID] = []
    /// Whether what the session waits with was answered here just now.
    var isAnswered: Bool { answered != nil && question == nil }

    init(every: Duration = .seconds(2)) { self.every = every }

    /// Until cancelled.
    func read(_ ask: @MainActor () async throws -> Question?) async {
        let looker = UUID()
        lookers.append(looker)
        defer { lookers.removeAll { $0 == looker } }
        while !Task.isCancelled {
            if !busy, lookers.last == looker {
                do {
                    take(try await ask())
                    failure = nil
                } catch {
                    if !Task.isCancelled { failure = error.userMessage }
                }
            }
            try? await Task.sleep(for: every)
        }
    }

    private func take(_ now: Question?) {
        if let now, now.seen == answered { return }
        answered = nil
        guard now != question else { return }
        question = now
        note = nil
    }

    /// The session waits no more.
    func forget() {
        question = nil
        answered = nil
        note = nil
        failure = nil
    }

    func pick(_ choice: Choice, own words: String? = nil, session: String, on machine: HubSession) {
        guard !busy, let question else { return }
        busy = true
        Task {
            do {
                switch try await machine.answer(
                    session: session, seen: question.seen, keys: choice.keys, text: words)
                {
                case .pressed:
                    note = nil
                    answered = question.seen
                    self.question = nil
                    answers.append(Answer(choice, own: words, to: question))
                case .changed(let now):
                    self.question = now
                    note =
                        now == nil
                        ? String(localized: "That question is over. Nothing was pressed.")
                        : String(
                            localized:
                                "Answer what it asks now. The question had changed, and nothing was pressed."
                        )
                }
                failure = nil
            } catch {
                failure = error.userMessage
            }
            busy = false
        }
    }
}
