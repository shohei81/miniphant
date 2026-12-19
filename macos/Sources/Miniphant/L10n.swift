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
        case .system: lang == .ja ? "システム設定" : "System"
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

/// The app's words in English and Japanese. `t` is for strings written where
/// they are used; `localized` looks a common English label up in the table.
enum L10n {
    typealias Strings = [String: String]

    static func t(_ en: String, _ ja: String, lang: AppLanguage.ResolvedLanguage) -> String {
        lang == .ja ? ja : en
    }

    static func localized(_ english: String, lang: AppLanguage.ResolvedLanguage) -> String {
        guard lang == .ja else { return english }
        return strings[english] ?? english
    }

    /// Natural Japanese for every common label in the app.
    static let strings: Strings = [
        // Sidebar & Navigation
        "Sessions": "セッション",
        "Bots": "ボット",
        "Notifications": "通知",
        "Inbox": "受信トレイ",
        "New session": "新規セッション",
        "Import bot": "ボットを読み込む",
        "Settings": "設定",
        "Hide sidebar": "サイドバーを隠す",
        "Show sidebar": "サイドバーを表示",
        "No sessions": "セッションがありません",
        "No matching sessions": "一致するセッションがありません",
        "No bots yet": "ボットはまだありません",
        "Search sessions": "セッションを検索",

        // Right Pane
        "Terminal": "ターミナル",
        "Files": "ファイル",
        "Diff": "差分",
        "Refresh": "更新",
        "Fill the window": "ウィンドウいっぱいに表示",
        "Show the conversation": "会話を表示",
        "Close pane": "ペインを閉じる",
        "Reading the folder": "フォルダを読み込んでいます",
        "Reading the file": "ファイルを読み込んでいます",
        "Reading the changes": "変更を読み込んでいます",
        "This folder is empty": "このフォルダは空です",
        "No changes": "変更はありません",
        "This turn changed nothing": "このターンでは何も変更されませんでした",
        "Working tree": "作業ツリー",
        "A binary file": "バイナリファイル",
        "Too many changes to show here": "変更が多すぎてここには表示できません",
        "This file is not text": "このファイルはテキストではありません",
        "This file is too large to show here": "このファイルは大きすぎてここには表示できません",
        "Open in Finder": "Finderで開く",

        // Usage Footer
        "Usage limits": "利用上限",
        "Claude": "Claude",
        "Codex": "Codex",
        "left": "残り",
        "until": "まで",
        "5h": "5時間",
        "Week": "週",
        "Day": "日",

        // Chat & Questions
        "Copy": "コピー",
        "Copied": "コピーしました",
        "Show source": "ソースを表示",
        "Show preview": "プレビューを表示",
        "Message": "メッセージ",
        "Send": "送信",
        "Stop": "停止",
        "Command": "コマンド",
        "Model": "モデル",
        "Effort": "推論強度",
        "Cancel": "キャンセル",
        "Enter": "Enter",
        "Type a response…": "応答を入力…",
        "Waiting for you": "あなたの対応待ち",
        "Nothing waits for you": "対応待ちはありません",
        "Nothing was said in this session yet": "このセッションではまだ何も発言されていません",
        "Say something to": "メッセージを送る",
        "Allow": "許可",
        "Deny": "拒否",
        "Open chat": "チャットを開く",
        "Open diff": "差分を開く",
        "Open terminal": "ターミナルを開く",
        "Watch": "ウォッチ",
        "This device is paired read-only": "このデバイスは読み取り専用でペアリングされています",

        // Bots & Import
        "Connect external bot": "外部ボットを接続",
        "From archive (.zip)": "アーカイブ（.zip）から",
        "Harnesses": "ハーネス",
        "Remote agents & providers": "リモートエージェントとプロバイダー",
        "Custom command": "カスタムコマンド",
        "Ready": "準備完了",
        "Not installed": "未インストール",
        "Needs an API key": "APIキーが必要",
        "Needs a model": "モデルが必要",
        "Name": "名前",
        "Title": "タイトル",
        "Engine": "エンジン",
        "Working directory": "作業ディレクトリ",
        "Instructions": "指示",
        "Import": "読み込む",
        "Edit bot…": "ボットを編集…",
        "Memory…": "メモリ…",
        "Routines…": "ルーティン…",
        "Export…": "エクスポート…",
        "New conversation…": "新しい会話…",
        "Remove bot…": "ボットを削除…",
        "Call": "通話",
        "End call": "通話を終了",
        "Browser": "ブラウザ",
        "Bot page": "ボットページ",
        "More": "その他",

        // Settings
        "General": "一般",
        "Voice": "音声",
        "Devices": "デバイス",
        "Appearance": "外観",
        "Language": "言語",
        "Light": "ライト",
        "Dark": "ダーク",
        "System": "システム",
        "Follow system": "システムに合わせる",
        "Machines": "マシン",
        "Add a machine": "マシンを追加",
        "Add": "追加",
        "Check": "確認",
        "Remove": "削除",
        "Pair again": "再ペアリング",
        "Save": "保存",
        "Close": "閉じる",
        "Turn off": "オフにする",
        "Provider": "プロバイダー",
        "API key": "APIキー",
        "Tell me about": "通知する項目",

        // Menus & Dialogs
        "New machine…": "新しいマシン…",
        "Find…": "検索…",
        "Find next": "次を検索",
        "Find previous": "前を検索",
        "Find session…": "セッションを検索…",
        "Split right": "右に分割",
        "Split down": "下に分割",
        "Show pane": "ペインを表示",
        "Hide pane": "ペインを隠す",
        "Attach agent terminal": "エージェントのターミナルを接続",
        "Open a new herdr pane": "新しいherdrペインを開く",
        "A bot finished answering while its chat was not open.": "チャットを開いていない間にボットが回答を終えました。",
        "A bot may only do something once you allow it.": "ボットが操作を行うには許可が必要です。",
        "A hub is set up on this Mac": "このMacにはハブが設定されています",
        "A hub runs on this Mac": "このMacでハブが動作しています",
        "A session needs your answer.": "セッションが回答を待っています。",
        "A voice call connects this Mac's microphone and speaker to a speech-to-speech model. The hub holds the connection to the provider and keeps its key.": "音声通話では、このMacのマイクとスピーカーを音声対話モデルに接続します。ハブがプロバイダーへの接続を維持し、キーを保管します。",
        "Add another machine": "別のマシンを追加",
        "Add machine": "マシンを追加",
        "Address": "アドレス",
        "An agent finished its work.": "エージェントが作業を終えました。",
        "Approvals": "承認",
        "Asking GitHub": "GitHubに問い合わせ中",
        "Asks GitHub for the newest release once a day": "最新リリースを毎日GitHubで確認します",
        "Bot": "ボット",
        "Bots and routines then work while Miniphant is closed": "Miniphantを閉じてもボットとルーチンが動作します",
        "CODE": "コード",
        "Can control": "操作可能",
        "Change": "変更",
        "Changes": "変更内容",
        "Check automatically": "自動で確認",
        "Check connection…": "接続を確認…",
        "Check now": "今すぐ確認",
        "Choose no voice model; calls cannot be placed then": "音声モデルを解除すると通話できなくなります",
        "Close settings": "設定を閉じる",
        "Command line": "コマンドライン",
        "Connect an external bot or harness you chat with or call": "外部ボットやハーネスを接続してチャットや通話ができます",
        "Connecting": "接続中",
        "Could not load image": "画像を読み込めませんでした",
        "Could not start the shell": "シェルを起動できませんでした",
        "Custom": "カスタム",
        "Devices of the hub on this Mac": "このMacのハブに接続するデバイス",
        "Download": "ダウンロード",
        "Edit…": "編集…",
        "Find": "検索",
        "Focus prompt": "入力欄にフォーカス",
        "Folder": "フォルダ",
        "GitHub could not be asked": "GitHubに接続できませんでした",
        "Goes to the hub's vault, not kept on this Mac": "ハブの保管庫に保存し、このMacには残しません",
        "How much of Claude’s and Codex’s usage windows is left, below the list": "ClaudeとCodexの利用可能な残量をリストの下に表示します",
        "Hub": "ハブ",
        "Import a bot": "ボットを読み込む",
        "Import bot…": "ボットを読み込む…",
        "Import from archive…": "アーカイブから読み込む…",
        "Install": "インストール",
        "Interface language (applies immediately)": "表示言語（すぐに反映されます）",
        "Loading image…": "画像を読み込み中…",
        "Local shells run on this Mac. Open a herdr pane to run commands on the remote machine.": "ローカルシェルはこのMacで動作します。リモートマシンでコマンドを実行するにはherdrペインを開いてください。",
        "Machine": "マシン",
        "Miniphant may not notify you yet": "Miniphantの通知はまだ許可されていません",
        "More files than can be listed here": "件数が多いため一部のみ表示しています",
        "Move line down": "境界線を下へ",
        "Move line left": "境界線を左へ",
        "Move line right": "境界線を右へ",
        "Move line up": "境界線を上へ",
        "New shell": "再起動",
        "Next match": "次の一致",
        "Next pane": "次のペイン",
        "Next session": "次のセッション",
        "No bot selected": "ボットが選択されていません",
        "No machines yet": "マシンがありません",
        "No matches": "一致なし",
        "No pairing link": "ペアリングリンクなし",
        "No session selected": "セッションが選択されていません",
        "No voice model is chosen for this machine yet. Choose one to call its bots.": "音声モデルが未設定です。このマシンのボットと通話するにはモデルを選んでください。",
        "Not checked yet": "未確認",
        "Not connected": "未接続",
        "Not set up. It keeps your bots and sessions, in the background": "未設定です。バックグラウンドでボットとセッションを管理します",
        "Not the hub it was paired with": "ペアリングしたハブと異なります",
        "Notices from bots": "ボットからのお知らせ",
        "Notifications are off for Miniphant": "Miniphantの通知はオフです",
        "Off": "オフ",
        "On": "オン",
        "Open System Settings": "システム設定を開く",
        "Pair": "ペアリング",
        "Pair a phone": "スマートフォンをペアリング",
        "Pair again…": "再ペアリング…",
        "Pair another phone": "別のスマートフォンをペアリング",
        "Pair with it": "このハブとペアリング",
        "Pane above": "上のペイン",
        "Pane below": "下のペイン",
        "Pane on the left": "左のペイン",
        "Pane on the right": "右のペイン",
        "Preview": "プレビュー",
        "Previous match": "前の一致",
        "Previous pane": "前のペイン",
        "Previous session": "前のセッション",
        "Read-only": "読み取り専用",
        "Relay": "リレー",
        "Relay…": "リレー…",
        "Remove…": "削除…",
        "Rename": "名前を変更",
        "Rename…": "名前を変更…",
        "Replies from bots": "ボットからの返信",
        "Resize pane": "ペインのサイズを変更",
        "Restart shell": "シェルを再起動",
        "Results of routines": "ルーチンの結果",
        "Retry": "再試行",
        "Revoke": "ペアリングを解除",
        "Run Miniphant on this Mac": "このMacでMiniphantを実行",
        "Run the hub": "ハブを起動",
        "Running": "実行中",
        "Select pane": "ペインを選択",
        "Session": "セッション",
        "Sessions that finished": "完了したセッション",
        "Sessions waiting for you": "回答待ちのセッション",
        "Set up": "設定する",
        "Settings…": "設定…",
        "Share space evenly": "均等に分割",
        "Shell exited": "シェルが終了しました",
        "Show chat": "チャットを表示",
        "Show notifications": "通知を表示",
        "Shows a code for the Android app to scan": "Androidアプリで読み取るコードを表示します",
        "Something a bot wants you to see now.": "ボットから今すぐ確認してほしい情報があります。",
        "Source": "ソース",
        "Speech-to-speech model": "音声対話モデル",
        "Start": "起動",
        "Start at login": "ログイン時に起動",
        "Start shell on this Mac": "このMacでシェルを起動",
        "Starting": "起動中",
        "Starting the hub": "ハブを起動中",
        "Stopped": "停止中",
        "The app pairs with it, and starts it if it is stopped.": "アプリがハブとペアリングし、停止中なら起動します。",
        "The devices of a hub on another machine are managed there: “mphd pair <name>” prints a pairing link for a new device, “mphd devices” lists the paired ones with when each was last connected, “mphd rename <name> <new-name>” renames one, and “mphd revoke <name>” removes one.": "別のマシンのハブに接続するデバイスはそのマシンで管理します。「mphd pair <name>」でリンクを発行し、「mphd devices」で一覧と最終接続日時を確認できます。「mphd rename <name> <new-name>」で名前を変更し、「mphd revoke <name>」で解除できます。",
        "The hub no longer knows this device": "このデバイスはハブに登録されていません",
        "The hub no longer knows this device, for example after “mphd revoke”": "「mphd revoke」の実行などにより、このデバイスの登録が解除されました",
        "The hub's certificate does not match the pairing link. Check the hub before pairing again.": "ハブの証明書がペアリングリンクと一致しません。再ペアリングする前にハブを確認してください。",
        "The pairing link is missing from the Keychain": "キーチェーンにペアリングリンクがありません",
        "The provider's name for it": "プロバイダーでの名称",
        "These switches are for this Mac; your other devices keep their own.": "この設定はこのMacのみに適用されます。他のデバイスの設定は変わりません。",
        "This Mac": "このMac",
        "This Mac is paired with": "このMacのペアリング先",
        "This Mac only": "このMacのみ",
        "This device must be paired again": "このデバイスは再ペアリングが必要です",
        "This folder is not a Git repository": "このフォルダはGitリポジトリではありません",
        "This is the newest version": "最新バージョンです",
        "Turn them on in System Settings, under Notifications.": "システム設定の「通知」でオンにしてください。",
        "Uninstall": "アンインストール",
        "Uninstall hub": "ハブをアンインストール",
        "Updates": "アップデート",
        "Voice calls with bots on": "ボットと音声通話するマシン",
        "Voice…": "音声…",
        "What a bot found or did when one of its routines ran.": "ルーチンでボットが見つけた情報や実行した内容です。",
        "With the pairing link that “mphd pair” prints on it": "追加するマシンで「mphd pair」が出力するリンクを使います",
        "Your bots and sessions live in a hub: a small program that keeps running in the background on this Mac and starts when you log in.": "ボットとセッションはハブで管理されます。ハブはログイン時に起動し、このMacのバックグラウンドで動作します。",
        "folded": "折りたたみ",
        "offline": "オフライン",
        "open": "展開",
        "working": "作業中",
    ]
}

extension AppLanguage.ResolvedLanguage {
    /// A string written where it is used, in this language.
    func t(_ en: String, _ ja: String) -> String {
        L10n.t(en, ja, lang: self)
    }

    /// A common English label, in this language.
    func localized(_ english: String) -> String {
        L10n.localized(english, lang: self)
    }
}
