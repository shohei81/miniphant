import MphantFFI
import SwiftUI

/// Lets a phone or a computer in: a code to scan, and once it was used, what
/// the device got. Drawn over the windows, not as a sheet of the system's, so
/// that the desk has its keys.
struct InviteSheetView: View {
    let sheet: DeskInviteSheet
    /// The code leads to this Mac.
    let isThisMac: Bool
    /// The height of the window.
    let room: CGFloat
    let act: (DeskSheetAction) -> Void
    @Environment(\.appLanguage) private var lang
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(title)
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
            if case .connected(let name, _, let icon, let machines, let question) = sheet.state {
                connected(name, icon: icon, machines: machines, question: question)
            } else if sheet.app {
                app
            } else {
                // Only for a window lower than the smallest code takes.
                ScrollView { VStack(spacing: 0) { invitation } }
                    .scrollBounceBehavior(.basedOnSize)
            }
        }
        .foregroundStyle(theme.ink)
        .padding(.horizontal, Space.x24)
        .padding(.bottom, Space.x20)
        .frame(width: Size.inviteSheet.width, height: height, alignment: .top)
        .panel(floats: true)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityLabel(title)
    }

    private var title: String {
        sheet.app
            ? lang.t("Get Miniphant on the phone", "スマートフォンにMiniphantを入れる")
            : lang.t("Add a phone or computer", "スマートフォンやパソコンを追加")
    }

    /// Some of the window stays in sight around it.
    private var height: CGFloat { min(Size.inviteSheet.height, room - 2 * Space.x12) }

    // MARK: - The code

    @ViewBuilder private var invitation: some View {
        tile
        words
            .multilineTextAlignment(.center)
            .padding(.horizontal, Space.x24)
            .padding(.top, Space.x14)
        SettingsGroup {
            GroupRow(
                icon: Glyph.download.rawValue,
                label: lang.t("No app on the phone yet?", "アプリがない場合")
            ) {
                Button(lang.t("Get the app", "アプリを入手")) { act(.app) }.buttonStyle(.pill)
            }
            GroupRow(
                icon: Glyph.keyboard.rawValue,
                label: lang.t("In the sessions", "セッションでできること")
            ) {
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
        if case .waiting = sheet.state, isThisMac {
            // Right after the code was used, and never again.
            DetailText(
                lang.t(
                    "macOS may ask about incoming connections for mphd. Allow is right.",
                    "macOSがmphdへの接続について尋ねたら、「許可」を選んでください。")
            )
            .lineLimit(1)
            .minimumScaleFactor(0.9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, Space.x10)
        }
        if let about {
            HStack(alignment: .firstTextBaseline, spacing: Space.x12) {
                DetailText(about)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if isThisMac {
                    Button(lang.t("Use from anywhere", "どこからでも使う")) { act(.reach) }
                        .buttonStyle(.plain)
                        .font(TextStyle.detail.font())
                        .foregroundStyle(theme.accent)
                }
            }
            .padding(.top, Space.x4)
        }
    }

    /// The page with the app, in the place of the code: there is never more than
    /// one to scan.
    @ViewBuilder private var app: some View {
        code(appPage(japanese: lang == .ja)).modifier(CodeGround())
        say(
            lang.t(
                "Point the phone's camera here.\nIt opens the page with the app.",
                "スマートフォンのカメラでこのコードを読み取ると、\nアプリのページが開きます。"),
            lang.t("Install it there, then connect the phone.", "インストールしてから、接続に進みます。")
        )
        .multilineTextAlignment(.center)
        .padding(.top, Space.x14)
        Spacer(minLength: 0)
        button(lang.t("Connect the phone", "接続に進む"), .app, key: "⏎", primary: true)
    }

    /// As large as the window has room for.
    private func code(_ text: String) -> QRCode {
        QRCode(text: text, room: height - Size.besideCode)
    }

    private var tile: some View {
        ZStack {
            switch sheet.state {
            case .waiting(let link, _):
                code(link)
            case .outOfDate:
                // A code of nothing: the one that was here leads nowhere.
                code(Self.nothing).opacity(0.08)
                    .accessibilityHidden(true)
                newCode
            case .failed:
                code(Self.nothing).hidden()
                newCode
            case .preparing, .connected:
                // The tile seldom changes when the code comes.
                code(Self.nothing).hidden()
                Spinner()
            }
        }
        .modifier(CodeGround())
    }

    /// As long as most links.
    private static let nothing = String(repeating: "mphant://pair/", count: 9)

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
                lang.t("Make a new code", "新しいコードを作成"),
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

    /// Where the device has to be.
    private var about: String? {
        guard case .waiting(let link, _) = sheet.state else { return nil }
        return invitedFrom(
            onTailscale: linkOnTailscale(link: link), elsewhere: isThisMac ? nil : sheet.machine,
            japanese: lang == .ja)
    }

    // MARK: - Once it was used

    @ViewBuilder
    private func connected(
        _ name: String, icon: String, machines: [DeskInvitedMachine], question: DeskInviteQuestion?
    ) -> some View {
        // The device says what it is called, at any length.
        ScrollView {
            VStack(spacing: 0) {
                Badge(icon: icon)
                Text(lang.t("\(name) is connected", "\(name)を接続しました"))
                    .text(.title, .semibold)
                    .fixedSize(horizontal: false, vertical: true)
                    .multilineTextAlignment(.center)
                    .padding(.top, Space.x16)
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
                SettingsGroup {
                    ForEach(machines.indices, id: \.self) { index in
                        machine(machines[index])
                    }
                }
                .padding(.top, Space.x24)
            }
            .padding(.top, 28)
            .frame(maxWidth: .infinity)
            .overlayScrollers()
        }
        .scrollBounceBehavior(.basedOnSize)
        if let question {
            VStack(spacing: Space.x2) {
                Text(question.title)
                    .text(.name, .semibold)
                    .fixedSize(horizontal: false, vertical: true)
                    .multilineTextAlignment(.center)
                DetailText(question.text)
                    .fixedSize(horizontal: false, vertical: true)
                    .multilineTextAlignment(.center)
            }
            .padding(.top, Space.x12)
            .announced("\(question.title) \(question.text)")
            answers(question.no, .notNow, question.yes, .give, keys: true)
        } else {
            answers(lang.t("Add another", "続けて追加"), .newCode, lang.t("Done", "完了"), .close)
        }
    }

    private func answers(
        _ other: String, _ otherAction: DeskSheetAction, _ main: String,
        _ mainAction: DeskSheetAction, keys: Bool = false
    ) -> some View {
        // Below each other where a machine's long name is in them.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.x8) {
                button(other, otherAction, key: keys ? "esc" : nil)
                button(main, mainAction, key: keys ? "⏎" : nil, primary: true)
            }
            VStack(spacing: Space.x8) {
                button(main, mainAction, key: keys ? "⏎" : nil, primary: true)
                button(other, otherAction, key: keys ? "esc" : nil)
            }
        }
        .padding(.top, Space.x12)
    }

    private func button(
        _ says: String, _ action: DeskSheetAction, key: String?, primary: Bool = false
    ) -> some View {
        Button {
            act(action)
        } label: {
            HStack(spacing: Space.x8) {
                Text(says).lineLimit(nil).multilineTextAlignment(.center)
                if let key { if primary { KeyText(keys: key) } else { KeyLabel(keys: key) } }
            }
            .padding(.vertical, Space.x6)
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(.pill(primary ? .primary : .normal))
    }

    private func machine(_ machine: DeskInvitedMachine) -> some View {
        HStack(spacing: Space.x12) {
            Icon(machine.icon).foregroundStyle(theme.secondary)
            VStack(alignment: .leading, spacing: 0) {
                Text(machine.name).font(TextStyle.name.font())
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(minHeight: 20)
                if machine.here {
                    DetailText(lang.t("This Mac", "このMac"))
                } else if machine.state == .missed {
                    DetailText(
                        lang.t(
                            "Add it with a code of its own once it is on.",
                            "電源が入ったら、そのマシンのコードで追加できます。")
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
                Icon(.wifiOff, label: lang.t("Away", "切断"))
                    .foregroundStyle(theme.tertiary)
            }
        }
        .padding(.horizontal, Space.x16)
        .padding(.vertical, Space.x8)
        .frame(minHeight: 48)
        .accessibilityElement(children: .combine)
    }
}

/// The white a code stands on, in every theme.
private struct CodeGround: ViewModifier {
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        content
            .background(.white, in: RoundedRectangle(cornerRadius: Radius.panel))
            .overlay(
                RoundedRectangle(cornerRadius: Radius.panel)
                    .strokeBorder(theme.line, lineWidth: Size.line))
    }
}
