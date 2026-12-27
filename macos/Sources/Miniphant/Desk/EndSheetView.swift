import MphantFFI
import SwiftUI

/// A session is to end that has a working tree of its own: what becomes of
/// that.
struct EndSheetView: View {
    let sheet: DeskEndSheet
    let act: (DeskSheetAction) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    private static let actions: [DeskSheetAction] = [.keep, .remove]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.x10) {
            HStack(spacing: Space.x8) {
                AgentMark(icon: sheet.icon, size: Size.largeIcon)
                    .foregroundStyle(theme.secondary)
                Text(sheet.title)
                    .text(.name, .semibold)
                    .lineLimit(1)
                    .accessibilityAddTraits(.isHeader)
            }
            if let text = sheet.text {
                Text(text).text(.chat).foregroundStyle(theme.secondary)
            }
            VStack(spacing: 0) {
                ForEach(Self.actions.indices, id: \.self) { index in
                    ChoiceRow(
                        number: index + 1, choice: sheet.choices[index],
                        chosen: index == Int(sheet.chosen)
                    ) { act(Self.actions[index]) }
                }
            }
            .padding(.horizontal, -Space.x8)
            Button {
                act(.close)
            } label: {
                HStack(spacing: Space.x6) {
                    KeyLabel(keys: "esc")
                    Text(lang.t("Cancel", "キャンセル"))
                }
                .font(TextStyle.detail.font())
                .foregroundStyle(theme.secondary)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .foregroundStyle(theme.ink)
        .padding(.horizontal, Space.x16)
        .padding(.top, Space.x16)
        .padding(.bottom, Space.x14)
        .frame(width: Size.requestCard)
        .panel(floats: true)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityLabel(sheet.title)
    }
}
