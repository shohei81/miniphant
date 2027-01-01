# On the phone

The phone apps are made for touch, and have the sessions of all your machines.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/phone-sessions-dark.webp">
<img src="images/phone-sessions-light.webp" width="195" alt="The first page: a command that waits for a yes or no, then the sessions of each machine">
</picture>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/phone-session-dark.webp">
<img src="images/phone-session-light.webp" width="195" alt="A session: your message, the steps of the agent, its reply with code, and the text field">
</picture>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/phone-execution-dark.webp">
<img src="images/phone-execution-light.webp" width="195" alt="Execution: the commands, searches and edits of an agent, and over them a test run that failed, with its output">
</picture>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/phone-ssh-dark.webp">
<img src="images/phone-ssh-light.webp" width="195" alt="Connect over SSH: host, user, and the phone's own key to add on the server">
</picture>
</p>

- **To look around first**, tap **See how it works** on the Android app's first page. A
  machine called *Demo* lives in the app: it needs no computer and no network, and you
  can remove it like any other.
- **The first page** has what waits for you, with its answers on it, then the sessions by
  machine. `+` starts one.
- **A session** is its conversation. You write in a text field, with photos, files,
  prompts you keep and, after `/`, the agent's own commands. What you write stays
  until it is sent, without a connection too.
- **Its menu** leads to its terminal, with a row for Esc, Tab, Ctrl and the arrows, to its
  files and changes, and to **Execution**: every command the agent ran and every file
  it touched, with the output.
- **A page an agent serves**, such as `http://localhost:5173`, and an HTML file it wrote
  open with a tap on their name in the Android app, or from **Pages** in the menu. The
  speech bubble over a page puts its picture and its address into your message. On an
  unfolded phone the page stands beside the conversation. It needs Miniphant 0.1.21 on the
  computer, too.
- **Notifications** say when an agent waits or is done. A question that fits is answered
  from there; a longer one opens the app, which shows all of it.
  While it is connected, Android shows a notification that says so. **Hide** on it leads to
  the page where you switch it off; questions still arrive.
- **A computer** with an agent at work, or one that waits for you, stays awake for the
  phone, unless its lid is closed ([more](install.md#a-computer-that-sleeps)). To start
  work on it at any time, choose **When plugged in** there.
- **Away from home** the first line says why nothing comes, and has the button to what
  helps. *Use … from anywhere* on a machine's page leads you through
  [Tailscale](reach.md), step by step.
- **Machines** shows each with its state, what is left of your limits, and a shell. The
  phone reaches them on the same network, over [Tailscale](reach.md), or over SSH.

## Getting it

- **Android** 8 or later: [Google Play, as a tester, or the APK](install.md#on-android).
  From then on it follows your machines and updates itself
  ([more](install.md#on-android)).
- **iPhone and iPad**, iOS 17 or later: [through AltStore](install.md#on-an-iphone-or-ipad),
  with a free Apple account. Each new version comes as an update there.

**Add a phone** in the sidebar on a computer, or `mphd pair` on a server, shows the code to scan
([step by step](install.md#a-phone)).
