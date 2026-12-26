import MphantFFI
import SwiftUI

/// Lets a phone or a computer in: a code to scan, and once it was used, what
/// the device got. Drawn over the windows, not as a sheet of the system's, so
/// that the desk has its keys.
struct InviteSheetView: View {
    let sheet: DeskInviteSheet
    /// How devices reach this Mac from afar, when the code leads to it.
    let relay: LocalHub.Relay?
    let act: (DeskSheetAction) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(lang.t("Add a phone or computer", "スマートフォンやパソコンを追加"))
                    .font(.system(size: 16, weight: .semibold))
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
                Button {
                    act(.close)
                } label: {
                    Icon(.x, size: Size.largeIcon)
                }
                .buttonStyle(IconButtonStyle(on: false))
                .help(lang.t("Close", "閉じる"))
                .accessibilityLabel(lang.t("Close", "閉じる"))
                .padding(.trailing, -Space.x8)
            }
            .frame(height: 56)
            if case .connected(let name, _, let icon, let machines, let asks) = sheet.state {
                connected(name, icon: icon, machines: machines, asks: asks)
            } else {
                invitation
            }
        }
        .foregroundStyle(theme.ink)
        .padding(.horizontal, Space.x24)
        .padding(.bottom, Space.x20)
        .frame(width: Size.inviteSheet.width, height: Size.inviteSheet.height, alignment: .top)
        .panel(floats: true)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityLabel(lang.t("Add a phone or computer", "スマートフォンやパソコンを追加"))
    }

    // MARK: - The code

    @ViewBuilder private var invitation: some View {
        tile
        words
            .multilineTextAlignment(.center)
            .padding(.horizontal, Space.x24)
            .padding(.top, Space.x14)
        SettingsGroup {
            row(.keyboard, lang.t("In the sessions", "セッションでできること")) {
                Segments(
                    label: lang.t("In the sessions", "セッションでできること"),
                    selection: sheet.control,
                    options: [
                        SelectOption(value: true, title: lang.t("May type", "操作")),
                        SelectOption(value: false, title: lang.t("Only watch", "表示のみ")),
                    ]
                ) { _ in act(.control) }
            }
        }
        .padding(.top, Space.x14)
        if case .waiting = sheet.state {
            Button {
                act(.copyLink)
            } label: {
                HStack(spacing: Space.x8) {
                    Icon(.link)
                    Text(lang.t("Copy link for a computer", "パソコン用のリンクをコピー"))
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill)
            .padding(.top, Space.x14)
        }
        Spacer(minLength: 0)
        if case .waiting = sheet.state, relay != nil {
            // Right after the code was used, and never again.
            DetailText(
                lang.t(
                    "macOS may ask about incoming connections for mphd. Allow is right.",
                    "macOSがmphdへの接続について尋ねたら、「許可」を選んでください。")
            )
            .lineLimit(1)
            .minimumScaleFactor(0.9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.bottom, Space.x4)
        }
        if let about {
            HStack(spacing: Space.x12) {
                DetailText(about)
                    .lineLimit(1)
                    .minimumScaleFactor(0.9)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button(lang.t("Change", "変更")) { act(.relay) }
                    .buttonStyle(.plain)
                    .font(TextStyle.detail.font())
                    .foregroundStyle(theme.accent)
            }
        }
    }

    private var tile: some View {
        ZStack {
            switch sheet.state {
            case .waiting(let link, _):
                QRCode(text: link)
            case .outOfDate:
                // A code of nothing: the one that was here leads nowhere.
                QRCode(text: String(repeating: "mphant://pair/", count: 9)).opacity(0.08)
                    .accessibilityHidden(true)
                newCode
            case .failed:
                newCode
            case .preparing, .connected:
                Spinner()
            }
        }
        // What most codes take: the tile seldom changes when one comes.
        .frame(minWidth: 220, minHeight: 220)
        .padding(Space.x20)
        .background(.white, in: RoundedRectangle(cornerRadius: Radius.panel))
        .overlay(
            RoundedRectangle(cornerRadius: Radius.panel)
                .strokeBorder(theme.line, lineWidth: Size.line))
    }

    private var newCode: some View {
        Button {
            act(.newCode)
        } label: {
            HStack(spacing: Space.x8) {
                Icon(.refresh)
                Text(lang.t("New code", "新しいコード"))
            }
        }
        .buttonStyle(.pill(.primary))
    }

    @ViewBuilder private var words: some View {
        switch sheet.state {
        case .outOfDate:
            say(
                lang.t("This code is out of date.", "このコードは期限切れです。"),
                lang.t("Each one works once, for 10 minutes", "コードは10分間、1回だけ使えます"))
        case .failed(let problem):
            ErrorLine(message: problem)
        case .preparing, .waiting, .connected:
            say(
                lang.t(
                    "Open Miniphant or the camera\non the phone and point it here.",
                    "スマートフォンのMiniphantかカメラで、\nこのコードを読み取ってください。"),
                lang.t("Works once, for 10 minutes", "10分間、1回だけ使えます"))
        }
    }

    private func say(_ text: String, _ detail: String) -> some View {
        VStack(spacing: Space.x2) {
            Text(text)
                .text(.name)
                .fixedSize(horizontal: false, vertical: true)
            DetailText(detail)
        }
    }

    /// What passes between the device and this Mac when they are apart.
    private var about: String? {
        switch relay?.choice {
        case .everyones:
            lang.t(
                "Away from home it may pass through a public relay, encrypted.",
                "外出先では公開の中継を通ることがあります（暗号化済み）")
        case .own:
            lang.t(
                "Away from home it may pass through your relay, encrypted.",
                "外出先では自分の中継を通ることがあります（暗号化済み）")
        case .off:
            lang.t(
                "Without a relay it may not reach this Mac from elsewhere.",
                "中継を使わないため、外出先からはつながらないことがあります")
        case nil: nil
        }
    }

    private func row<Control: View>(
        _ icon: Glyph, _ label: String, detail: String? = nil,
        @ViewBuilder control: () -> Control
    ) -> some View {
        HStack(spacing: Space.x12) {
            Icon(icon).foregroundStyle(theme.secondary)
            VStack(alignment: .leading, spacing: 0) {
                Text(label).font(TextStyle.name.font()).frame(minHeight: 20)
                if let detail { DetailText(detail).lineLimit(1).truncationMode(.tail) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            control()
        }
        .padding(.horizontal, Space.x16)
        .frame(minHeight: 48)
        .accessibilityElement(children: .contain)
    }

    // MARK: - Once it was used

    @ViewBuilder
    private func connected(
        _ name: String, icon: String, machines: [DeskInvitedMachine], asks: Bool
    ) -> some View {
        VStack(spacing: Space.x16) {
            Badge(icon: icon)
            VStack(spacing: 0) {
                Text(lang.t("\(name) is connected", "\(name)を接続しました"))
                    .text(.title, .semibold)
                    .lineLimit(2)
                    .multilineTextAlignment(.center)
                Text(
                    sheet.control
                        ? lang.t(
                            "It may type in the sessions of these machines.",
                            "次のマシンのセッションを操作できます。")
                        : lang.t(
                            "It may watch the sessions of these machines.",
                            "次のマシンのセッションを表示できます。")
                )
                .text(.name)
                .foregroundStyle(theme.secondary)
            }
        }
        .padding(.top, 28)
        ScrollView {
            SettingsGroup {
                ForEach(machines.indices, id: \.self) { index in
                    machine(machines[index])
                }
            }
            .overlayScrollers()
        }
        .scrollBounceBehavior(.basedOnSize)
        .padding(.top, Space.x24)
        if asks {
            VStack(spacing: Space.x2) {
                Text(lang.t("Give it your other machines too?", "ほかのマシンも使えるようにしますか？"))
                    .text(.name, .semibold)
                    .multilineTextAlignment(.center)
                DetailText(sheet.others.joined(separator: ", "))
                    .lineLimit(2)
                    .multilineTextAlignment(.center)
            }
            .padding(.top, Space.x12)
            answers(
                lang.t("Not now", "今はしない"), .notNow, lang.t("Give them", "追加する"), .give,
                keys: true)
        } else {
            answers(lang.t("Add another", "続けて追加"), .newCode, lang.t("Done", "完了"), .close)
        }
    }

    private func answers(
        _ other: String, _ otherAction: DeskSheetAction, _ main: String,
        _ mainAction: DeskSheetAction, keys: Bool = false
    ) -> some View {
        HStack(spacing: Space.x8) {
            Button {
                act(otherAction)
            } label: {
                HStack(spacing: Space.x8) {
                    Text(other)
                    if keys { KeyLabel(keys: "esc") }
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill)
            Button {
                act(mainAction)
            } label: {
                HStack(spacing: Space.x8) {
                    Text(main)
                    if keys { KeyText(keys: "⏎") }
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill(.primary))
        }
        .padding(.top, Space.x12)
    }

    private func machine(_ machine: DeskInvitedMachine) -> some View {
        HStack(spacing: Space.x12) {
            Icon(machine.icon).foregroundStyle(theme.secondary)
            VStack(alignment: .leading, spacing: 0) {
                Text(machine.name).font(TextStyle.name.font()).lineLimit(1)
                    .frame(minHeight: 20)
                if machine.here {
                    DetailText(lang.t("This Mac", "このMac"))
                } else if machine.state == .missed {
                    DetailText(
                        lang.t(
                            "Not reachable now. Add it later with a code of its own.",
                            "現在つながりません。あとでそのマシンのコードから追加してください。")
                    )
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            switch machine.state {
            case .added:
                Icon(.check, label: lang.t("Added", "追加済み")).foregroundStyle(theme.added)
            case .coming:
                Spinner()
            case .missed:
                Icon(.wifiOff, label: lang.t("Not reachable", "接続できません"))
                    .foregroundStyle(theme.tertiary)
            }
        }
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x8)
        .frame(minHeight: 48)
        .accessibilityElement(children: .combine)
    }
}
