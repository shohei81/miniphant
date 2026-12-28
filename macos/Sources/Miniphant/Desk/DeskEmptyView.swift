import MphantFFI
import SwiftUI

/// A window with nothing in it yet: the keys that start something. While a
/// session starts it says so, and afterwards why it did not.
struct DeskEmptyView: View {
    /// Commands with their keys, in symbols, from the desk; none while
    /// something else is looked at.
    let keys: [(keys: String, title: String)]
    let starting: Bool
    let problem: String?
    /// The keys `problem` names.
    let problemKeys: [DeskSpan]
    /// A click on one of `keys`, by its place.
    let onRun: (Int) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(spacing: Space.x20) {
            if starting || problem != nil || !keys.isEmpty {
                Icon(.miniphant, size: 72)
                    .foregroundStyle(theme.pressed)
                    .padding(.bottom, Space.x10)
            }
            if starting {
                LoadingLine(text: lang.t("Starting the session", "セッションを起動しています"))
            } else {
                if let problem {
                    Group {
                        if problemKeys.isEmpty {
                            ErrorLine(message: problem)
                        } else {
                            // It has ended, as the user wanted.
                            ViewThatFits(in: .horizontal) {
                                KeyedText(text: problem, keys: problemKeys)
                                Text(problem).text(.body)
                            }
                            .foregroundStyle(theme.secondary)
                        }
                    }
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: Size.sheet)
                }
                Grid(alignment: .leading, horizontalSpacing: Space.x14, verticalSpacing: Space.x6) {
                    ForEach(keys.indices, id: \.self) { index in
                        GridRow {
                            // Without a key its place in the grid stays.
                            ZStack { KeyLabel(keys: keys[index].keys, sought: true) }
                                .gridColumnAlignment(.trailing)
                            Button {
                                onRun(index)
                            } label: {
                                Text(keys[index].title)
                                    .text(.body)
                                    .foregroundStyle(theme.secondary)
                                    .lineLimit(1)
                                    .padding(.vertical, Space.x2)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityHint(keys[index].keys)
                        }
                    }
                }
            }
        }
        .padding(Space.x24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
