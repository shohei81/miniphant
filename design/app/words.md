# Words of the screens

For connecting, starting and the settings. The apps take them from here. `{name}` stands for a machine or a device,
`{other}` for a second one. `python3 design/app/build.py --ja` draws the
screens with the right column. Sentences in a table that no mockup shows are
for the states it names. The same English may have another Japanese in another
table: the one of the screen counts.

## Sheet: Add a phone or computer

| English | 日本語 |
|---|---|
| Add a phone | スマートフォンを追加 |
| Add a phone or computer | スマートフォンやパソコンを追加 |
| Open Miniphant or the camera on the phone and point it here. | スマートフォンのMiniphantかカメラで、このコードを読み取ってください。 |
| Works once, for 10 minutes | 10分間、1回だけ使えます |
| In the sessions | セッションでできること |
| May type | 操作 |
| Only watch | 表示のみ |
| Copy link for a computer | パソコン用のリンクをコピー |
| Link copied | リンクをコピーしました |
| On the same network, or from anywhere with Tailscale on | 同じネットワークから。Tailscaleをオンにすれば、どこからでも |
| On the same network. From anywhere with Tailscale on at both ends | 同じネットワークから。どこからでも使うには、両方でTailscaleをオンに |
| How it is reached | 接続方法 |
| macOS may ask about incoming connections for mphd. Allow is right. | macOSがmphdへの接続について尋ねたら、「許可」を選んでください。 |
| This code is out of date. | このコードは期限切れです。 |
| Each one works once, for 10 minutes | コードは10分間、1回だけ使えます |
| New code | 新しいコード |
| {name} is connected | {name}を接続しました |
| It may type in the sessions of these machines. | 次のマシンのセッションを操作できます。 |
| It may watch the sessions of these machines. | 次のマシンのセッションを表示できます。 |
| Give it your other machines too? | ほかのマシンも使えるようにしますか？ |
| Not now | 今はしない |
| Give them | 追加する |
| Added | 追加済み |
| This Mac | このMac |
| This computer | このパソコン |
| Not reachable now. Add it later with a code of its own. | 現在つながりません。あとでそのマシンのコードから追加してください。 |
| No machine is connected that this device may add others to. | ほかのデバイスを追加できるマシンに接続していません。 |
| Add another | 続けて追加 |
| Done | 完了 |

## Picker: Add a machine

| English | 日本語 |
|---|---|
| Add a machine | マシンを追加 |
| Search, or paste a link | 検索、またはリンクを貼り付け |
| Nearby | 近くのマシン |
| Looking for machines nearby… | 近くのマシンを探しています… |
| From ~/.ssh/config | ~/.ssh/config から |
| Elsewhere | そのほか |
| {name}, through bastion | {name}（bastion経由） |
| Paste a link | リンクを貼り付け |
| mphd pair prints one | mphd pair が表示します |
| Connect with this link | このリンクで接続 |
| Connecting… | 接続中… |
| {name} shows the same number | {name}にも同じ数字が出ています |
| If it does, choose Allow there. If not, stop here. | 同じなら、相手の画面で許可してください。違うときは中止してください。 |
| {name} allowed it. Does it show {number}? | {name}が許可しました。相手の画面にも{number}と出ていますか？ |
| Connect | 接続 |
| {name} also wants to type in the sessions of this computer. | {name}は、このパソコンのセッションの操作も求めています。 |
| Connect both ways | 双方向で接続 |
| Waiting for its answer | 相手の返事を待っています |
| Stop | 中止 |
| {name} wants you to sign in | {name}へのサインインが必要です |
| Its password or a new host key has to be answered in a terminal. Miniphant goes on by itself afterwards. | パスワードやホスト鍵の確認は、ターミナルで行います。終わると自動で接続を続けます。 |
| Open a terminal | ターミナルを開く |
| Not now | あとで |
| Install Miniphant on {name}? | {name}にMiniphantをインストールしますか？ |
| This line runs in a terminal, where you can watch it. | 次のコマンドをターミナルで実行します。 |
| Install | インストール |
| {name} is added | {name}を追加しました |
| {name} is added. It may also type in the sessions of this computer. | {name}を追加しました。{name}からもこのパソコンのセッションを操作できます。 |
| {name} refused | {name}が接続を拒否しました |
| Allow it on the screen of {name}, then try again. | {name}の画面で許可してから、もう一度試してください。 |
| Try again | もう一度試す |
| Run ssh {name} in a terminal once, then try again. With agents running on this computer, Miniphant opens that terminal itself. | ターミナルで一度 ssh {name} を実行してから、もう一度試してください。このパソコンでエージェントを動かしていれば、そのターミナルはMiniphantが開きます。 |

## Card: another machine asks

| English | 日本語 |
|---|---|
| {name} wants to connect | {name}が接続を求めています |
| It asks {name}, on the same network. | 同じネットワークから{name}への接続です。 |
| Is this number on its screen? | 相手の画面にも同じ数字が出ていますか？ |
| Allow | 許可 |
| {name} may type in the sessions of {other} | {name}から{other}のセッションを操作できます |
| Allow both ways | 双方向で許可 |
| {name} may also type in the sessions of {other} | {name}からも{other}のセッションを操作できます |
| Refuse | 拒否 |
| Allowed, {name} may type in the sessions of {other}. Both ways, {third} also in those of {fourth}. | 許可すると、{name}から{other}のセッションを操作できます。双方向では、{other}からも{name}のセッションを操作できます。 |

## Picker: New session

| English | 日本語 |
|---|---|
| New session | 新しいセッション |
| Search, or type a path | 検索、またはパスを入力 |
| Search | 検索 |
| Agent | エージェント |
| Model | モデル |
| Effort | エフォート |
| Machine | マシン |
| Shell | シェル |
| Default | デフォルト |
| Default model | デフォルトのモデル |
| Default effort | デフォルトのエフォート |
| {n} providers | プロバイダ{n}件 |
| Not signed in | 未サインイン |
| Sign in | サインイン |
| Not installed | 未インストール |
| Install | インストール |
| Reading the models… | モデルを読み込み中… |
| No matches | 一致なし |
| Folder | フォルダ |
| Browse folders | フォルダを選ぶ |
| Start in {name} | {name}で開始 |

## Importing from another terminal

| English | 日本語 |
|---|---|
| Import from | 取り込み元 |
| Name of a terminal | ターミナルの名前 |
| From a file… | ファイルから… |
| Import from {name} | {name}から取り込む |
| light and dark | ライトとダーク |
| Keys for windows | ウィンドウ操作のキー |
| Stays in {name}: {what} | {name}に残る設定: {what} |
| Import | 取り込む |
| Imported from {name}. {keys} undoes it | {name}から取り込みました。{keys} で元に戻せます |
| What came from {name} is taken back | {name}から取り込んだものを元に戻しました |
| All of it is here already | すべて取り込み済みです |

## First start

| English | 日本語 |
|---|---|
| Welcome to Miniphant | Miniphantへようこそ |
| Set up what you like now, the rest at any time in Settings. | 必要なものだけ設定してください。残りはいつでも「設定」で変更できます。 |
| This Mac | このMac |
| This computer | このパソコン |
| Run agents on this Mac | このMacでエージェントを動かす |
| Run agents on this computer | このパソコンでエージェントを動かす |
| Keep this Mac awake | このMacを起こしておく |
| Keep this computer awake | このパソコンを起こしておく |
| While agents work | エージェントの作業中 |
| When plugged in | 電源に接続中 |
| Never | しない |
| May be asleep · away since {time} | スリープ中かもしれません · {time}から切断 |
| They go on when Miniphant is closed | Miniphantを閉じても動き続けます |
| Setting up… | 準備中… |
| Agents | エージェント |
| Sign in to {name} | {name}にサインイン |
| Install {name} | {name}をインストール |
| Appearance | 外観 |
| When an agent waits for you or is done | 回答待ちと完了をお知らせします |
| Computers on the same network see each other | 同じネットワークのパソコンと互いに見つけられます |
| Other devices | ほかのデバイス |
| Go on with your sessions from there | セッションの続きをスマートフォンで |
| A computer whose sessions show here | ほかのパソコンのセッションをここに表示 |
| Run agents on this Mac, or add a machine, to start. | このMacでエージェントを動かすか、マシンを追加すると始められます。 |
| Start | はじめる |

## Settings

| English | 日本語 |
|---|---|
| Settings | 設定 |
| General | 一般 |
| Keys | キー |
| Notifications | 通知 |
| Devices | デバイス |
| App | アプリ |
| Language | 言語 |
| English | 日本語 |
| Usage limits | 利用上限 |
| What Claude and Codex have left, below the sessions | ClaudeとCodexの残量をセッションの下に表示 |
| Configuration file | 設定ファイル |
| Colours, keys, agents and sounds | 配色、キー、エージェント、通知音 |
| Open | 開く |
| The configuration file has a mistake in line {n}. Nothing can be changed here until it is put right. | 設定ファイルの{n}行目に誤りがあります。直すまで、ここでは変更できません。 |
| Reset | デフォルトに戻す |
| On {name} | {name} |
| Sessions | セッション |
| Conversation | 会話 |
| Terminal | ターミナル |
| Automatic | 自動 |
| Light | ライト |
| Dark | ダーク |
| Window | ウィンドウ |
| Colours | 配色 |
| Miniphant | Miniphant |
| Dark only | ダークのみ |
| Light only | ライトのみ |
| Theme | テーマ |
| Vim | Vim |
| Vim mode | Vimモード |
| Normal and Insert in every text field, the agents' own too | 入力欄でVimのキー操作を使います（エージェントの入力欄も） |
| Open as | 表示方法 |
| Import from another terminal | ほかのターミナルから取り込む |
| Colours, font and keys, from Ghostty, iTerm2, Terminal and others | Ghostty、iTerm2、ターミナルなどの配色・フォント・キー |
| Import… | 取り込む… |
| Imported from {name} | {name}から取り込みました |
| Undo | 元に戻す |
| From the desktop | デスクトップの設定 |
| Blur | 背景のぼかし |
| Sidebar | サイドバー |
| Terminals and code | ターミナルとコード |
| Font | フォント |
| Font size | 文字サイズ |
| Esc at a shell's prompt | シェルでのEscキー |
| To the app | アプリへ |
| To the shell | シェルへ |
| Begins the app's own commands | アプリのコマンドの最初に押すキー |
| Hints after | キー候補を表示するまでの時間 |
| How long to wait before the keys that may follow show | 続きのキーを待つ長さ |
| Sounds | 通知音 |
| When one waits | 回答待ちのとき |
| When one is done | 完了したとき |
| Permissions | 権限 |
| About | 情報 |
| Opacity | 不透明度 |
| Left | 左 |
| Right | 右 |
| Commands | コマンド |
| Leader | リーダーキー |
| Space | スペース |
| Press a key… | キーを押してください… |
| {n} ms | {n} ms |
| All keys | キーの一覧 |
| Show | 表示 |
| Your own keys | キーの変更 |
| In the configuration file | 設定ファイルで変更します |
| Tell me about | 通知する項目 |
| Sessions waiting for you | 回答待ちのセッション |
| An agent needs your answer. | エージェントが回答を待っています。 |
| Sessions that finished | 完了したセッション |
| An agent finished its work. | エージェントが作業を終えました。 |
| Notices | お知らせ |
| Something an agent or a device wants you to see now. | エージェントやほかのデバイスが今すぐ伝えたいことです。 |
| These switches are for this Mac; your other devices keep their own. | このMacの通知の設定です。ほかのデバイスはそれぞれの設定を使います。 |
| None | なし |
| Choose… | 選択… |
| Play | 再生 |
| {name} · {n} sessions | {name} · {n}セッション |
| {name} · 1 session | {name} · 1セッション |
| 1 session | 1セッション |
| {n} sessions | {n}セッション |
| Start at login | ログイン時に起動 |
| The sessions are there again after a restart | 再起動後もセッションが戻ります |
| How it is reached | 接続方法 |
| From anywhere, over Tailscale | どこからでも（Tailscale経由） |
| On no network now | ネットワークに接続していません |
| Your devices | 登録したデバイス |
| Its sessions show here | セッションをここに表示 |
| May use this Mac | このMacを操作可能 |
| May only watch this Mac | このMacを表示のみ可能 |
| Its sessions show here · May use this Mac | セッションをここに表示 · このMacを操作可能 |
| Its sessions show here · May only watch this Mac | セッションをここに表示 · このMacを表示のみ可能 |
| On the same network | 同じネットワーク |
| Over Tailscale | Tailscale経由 |
| Reconnecting… | 再接続中… |
| Yesterday | 昨日 |
| 3 weeks ago | 3週間前 |
| Bring its login over | 接続情報を引き継ぐ |
| macOS may ask for your password once | macOSがパスワードを一度確認することがあります |
| Add a phone or computer | スマートフォンやパソコンを追加 |
| It uses this Mac | このMacにつなぐ |
| Name | 名前 |
| Rename | 名前を変更 |
| Here | このアプリ |
| It may use | 使えるマシン |
| May type in the sessions | セッションを操作可能 |
| May only watch | 表示のみ |
| Take away | 許可を取り消す |
| Remove | 削除 |
| Remove? | 削除しますか？ |
| Its sessions no longer show here, and it can no longer use {machines}. What runs on it goes on. | セッションはここに表示されなくなり、{machines}も使えなくなります。実行中のセッションは続きます。 |
| It can no longer use {machines}. | {machines}を使えなくなります。 |
| Its sessions no longer show here. What runs on it goes on. | セッションはここに表示されなくなります。実行中のセッションは続きます。 |
| Removed here. Remove this Mac on {name}, too: Settings › Devices. | ここから削除しました。{name}の「設定」›「デバイス」でも、このMacを削除してください。 |
| Your devices come to this Mac directly, on the network both are on or over Tailscale. Everything is encrypted, and only devices you let in get an answer. | デバイスは、同じネットワークかTailscaleで、このMacに直接つながります。通信はすべて暗号化され、許可したデバイスだけがつながります。 |
| On this network | このネットワーク |
| Port {n} | ポート {n} |
| Reached from anywhere, by devices with Tailscale on | Tailscaleがオンのデバイスから、どこからでもつながります |
| Off on this Mac | このMacではオフ |
| Turn it on here and on your devices to reach this Mac from anywhere | このMacと使うデバイスの両方でオンにすると、どこからでもつながります |
| Open Tailscale | Tailscaleを開く |
| The firewall of this Mac keeps other machines out. Allow incoming connections for mphd in System Settings › Network › Firewall › Options. | このMacのファイアウォールが、ほかのマシンからの接続を拒否しています。「システム設定」›「ネットワーク」›「ファイアウォール」›「オプション」で、mphdへの接続を許可してください。 |
| macOS asks you only when you turn one of these on. | macOSの確認は、オンにしたときだけ表示されます。 |
| macOS does not let Miniphant notify you | macOSで通知が許可されていません |
| Open System Settings | システム設定を開く |
| Find devices nearby | 近くのデバイスを探す |
| Computers on the same network see each other and may ask to connect | 同じネットワークのパソコンと互いに見つけ、接続を求められます |
| Version {n} | バージョン{n} |
| First start | 初期設定 |
| Agents, colours and permissions on one page | エージェント、配色、権限をまとめて設定 |
| Licences | ライセンス |
| Of the software in this app | このアプリに含まれるソフトウェア |
| Source | ソースコード |

## Conversation and sidebar

| English | 日本語 |
|---|---|
| Message {name} | {name}へのメッセージ |
| Remove {name} | {name}を外す |
| Show sidebar | サイドバーを表示 |
| Hide sidebar | サイドバーを隠す |
| Move the sidebar to the other side | サイドバーを反対側に移す |
| {n} sessions wait for you | {n}セッションが回答待ちです |

## Phones

| English | 日本語 |
|---|---|
| Scan the code on the computer | パソコンのコードを読み取る |
| Open Miniphant there and choose Add a phone. On a server, run mphd pair. | パソコンのMiniphantで「スマートフォンを追加」を選びます。サーバーでは mphd pair を実行します。 |
| Scan | 読み取る |
| Without a code | コードを使わない |
| The one Copy link gives you | パソコンでコピーしたリンク |
| Connect over SSH | SSHで接続 |
| For a server you sign in to | サインインできるサーバー向け |
| Scan the code | コードを読み取る |
| The code of Add a phone or computer, or of mphd pair | 「スマートフォンやパソコンを追加」か mphd pair のコード |
| Scan a new code | 新しいコードを読み取る |
| Choose New code on the computer. Each one works once, for 10 minutes. | パソコンで「新しいコード」を選んでください。コードは10分間、1回だけ使えます。 |
| Scan again | もう一度読み取る |
| Check the machine and the network | マシンとネットワークを確認 |
| It has to be on, and both on the same network or on Tailscale. The same code still works. | マシンの電源を入れ、両方を同じネットワークかTailscaleにつないでください。同じコードをそのまま使えます。 |
| Scan a code of Miniphant, or paste a link | Miniphantのコードを読み取るか、リンクを貼り付ける |
| Update Miniphant there | Miniphantを更新してください |
| Run this line on it, then scan again. | マシンで次の行を実行してから、もう一度読み取ってください。 |
| Allow the camera | カメラを許可 |
| Allow it in the system's settings, or paste a link. | システムの設定で許可するか、リンクを貼り付けてください。 |
| Connected to {name} | {name}に接続しました |
| The other machines of {name} came along. | {name}に登録されたほかのマシンも追加しました。 |
| Show sessions | セッションを表示 |
| Check the connection | 接続を確認 |
| Answered in {n} ms | 応答{n}ミリ秒 |
| How it is reached | 接続方法 |
| Connected | 接続済み |
| On the same network | 同じネットワーク |
| Over Tailscale | Tailscale経由 |
| Away from its network, turn Tailscale on there and here. | 別のネットワークからは、両方でTailscaleをオンにしてください。 |
| That this phone is on its network. To reach it from anywhere, turn Tailscale on there and here, then connect once on that network. | このスマートフォンが同じネットワークにあること。どこからでも使うには、両方でTailscaleをオンにして、同じネットワークで一度つないでください。 |
| Open a shell | シェルを開く |
| Folders used last | 最近使ったフォルダ |
| This machine | このマシン |
| Remove from this phone | このスマートフォンから削除 |
| Its sessions go on. Only this phone forgets it. | セッションは続きます。このスマートフォンの登録だけが消えます。 |
| New sessions in {name} | 新しいセッションは {name} |
| New sessions in the folder used last | 新しいセッションは前回のフォルダ |
| The agent's own command for it runs in a terminal on {name}. | {name}のターミナルで、エージェント公式のコマンドを実行します。 |
| Cancel | キャンセル |
