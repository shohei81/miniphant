# Trying the connectors against the real services (#18)

Every entry of the [catalogue](../crates/mphantd/connectors.toml) is tested
against a scripted stand-in for its service
(`crates/mphantd/tests/hub/connectors.rs`): its sign-in, `mph connector
check`, reads that run without asking, outward tools that wait and send
nothing when denied, and results with embedded resources, images and
errors. What only a real account can show is whether the vendor's server
still matches: its tool names, its sign-in, and what it returns. This
runbook is for that. You need a real account for each service, so the owner
runs it.

Each try uses a hub of its own in a temporary directory, with the vault in a
file there. It never touches `~/.mphant`, the Keychain or the installed app,
and deleting the directory removes everything it kept. Accounts and tokens
start read-only. The outward tool is always denied, so nothing is sent even
where the scopes would allow it.

| Service | Signs in with | Section | Status |
| --- | --- | --- | --- |
| GitHub | fine-grained token | [GitHub](#github) | done (#18) |
| Gmail | OAuth, your Google Cloud client | [Google Workspace](#google-workspace-gmail-calendar-drive) | to do |
| Google Calendar | OAuth, the same client | [Google Workspace](#google-workspace-gmail-calendar-drive) | to do |
| Google Drive | OAuth, the same client | [Google Workspace](#google-workspace-gmail-calendar-drive) | to do |
| Microsoft 365 | OAuth, your Entra app | [Microsoft 365](#microsoft-365) | to do |
| Slack | OAuth, your Slack app | [Slack](#slack) | to do |
| Notion | OAuth, registered by the hub | [Notion](#notion) | to do |
| Todoist | OAuth, registered by the hub | [Todoist](#todoist) | to do |
| Linear | OAuth, registered by the hub | [Linear](#linear) | to do |
| Jira and Confluence | OAuth, registered by the hub | [Atlassian](#jira-and-confluence) | to do |
| GitLab | OAuth, registered by the hub | [GitLab](#gitlab) | to do |
| Brave Search | API key | [Brave Search](#brave-search) | to do |
| Google Maps | API key | [Google Maps](#google-maps) | to do |
| Browser | nothing (local) | [Browser](#browser) | to do, no login needed |
| Grok Bot routine | webhook URL and key | [Grok Bot](#grok-bot-routine) | to do |

## A test hub of its own

From the repository, in one terminal:

```sh
cargo build --release -p mphantd -p mphant
export T="$(mktemp -d /tmp/mph-live.XXXXXX)"
export MPHANT_HOME="$T/hub" MPHANT_VAULT=file \
       MPHANT_LISTEN=127.0.0.1:4799 HERDR_SOCKET_PATH="$T/herdr.sock"
target/release/mphd            # the hub; leave it running
```

In a second terminal, pair a client with its own home, and use `mph` only
through it:

```sh
export T=/tmp/mph-live.XXXXXX  # the same directory
MPHANT_HOME="$T/hub" MPHANT_VAULT=file target/release/mphd pair laptop
export MPHANT_HOME="$T/client"
mph() { "$PWD/target/release/mph" "$@"; }
mph login '<the link it printed>'
mph connectors                 # the catalogue, every entry "not added"
```

`MPHANT_VAULT=file` keeps every key and sign-in in `$T/hub`, not in the
Keychain. The hub's complaints about herdr are expected: there is none.

## Each try

1. **Narrow the scopes**, where the section says so: copy the entry from
   `crates/mphantd/connectors.toml` into `$T/hub/connectors.toml` and change
   only `scopes`. A file there replaces the built-in entry of the same name;
   the hub reads it again on the next command.
2. **Add and sign in:** `mph connector add <name>` asks for what the entry
   needs (input is hidden), opens the sign-in in a browser, then starts the
   server. It ends with "<Title> is ready." or says what failed.
3. **Check:** `mph connector check <name>` says "It works.".
4. **Compare the tools:**
   `MPH="$PWD/target/release/mph" scripts/connectors-drift.sh <name>`. Note every tool listed that is not in
   `reads` or `outward`, and every one in them that is gone.
5. **Read:** `mph app tools <name>` shows each tool's arguments. Call the
   reads listed in the section with `mph app call <name> <tool> '<json>'`.
   They run at once, without an approval. Look for text where the service
   returned a file or a resource; `[resource]` or `[image]` alone where
   text was expected is a bug.
6. **Outward, denied:** call the outward tool the section names. The call
   waits. In the first terminal or a third one, `mph approvals` shows it as
   `<name>: <tool>`; `mph deny <id>`. The call ends with "the user denied
   this call". Check in the service that nothing happened.
7. **Refused:** where the section names a refused tool, call it. It fails at
   once with "never done for a bot" and does not appear in `mph approvals`.
8. **Report** what differed on #18, and fix the catalogue where tool names
   moved: a read belongs in `reads`, and anything that sends, creates,
   changes or deletes belongs in `outward`, and must match `ask` or
   `refuse`. The catalogue's unit test enforces this.

## Cleaning up

```sh
mph connector remove <name> --forget   # drops its keys and sign-in from the vault
# stop mphd (Ctrl-C), then
rm -rf "$T"
```

Then revoke at the service, as each section says. The vault was a file in
`$T`, so nothing is left on the Mac.

## GitHub

Done: checked live, read-only, on an isolated hub (see #18). The steps are
kept here for when tools move.

- **Account:** a fine-grained personal access token
  (Settings → Developer settings → Fine-grained tokens). Grant access to
  one test repository only, with read-only Contents, Issues, Pull requests
  and Metadata.
- **Add:** `mph connector add github`, paste the token.
- **Reads:** `get_me`; `list_issues`, `issue_read`, `list_pull_requests`,
  `get_file_contents` (a README; its text must come back, not
  `[resource]`), `list_commits`, `search_code`.
- **Outward, deny:** `issue_write` (a new issue in the test repository).
- **Refused:** `delete_file`.
- **Revoke:** delete the token.

## Google Workspace (Gmail, Calendar, Drive)

The three share one OAuth client. Use a Google account made for this, or
your own one with read-only scopes only.

- **Account:** in a Google Cloud project of your own, enable the Gmail API,
  the Google Calendar API and the Google Drive API, and their MCP services
  (Gmail MCP API, Calendar MCP API, Drive MCP API). Configure the OAuth
  consent screen as External, in testing, with yourself as the only test
  user. Under Data Access add only the read-only scopes below. Then go to
  Credentials → Create credentials → OAuth client ID → Desktop app.
- **Scopes, first pass** (override `scopes` in `$T/hub/connectors.toml`):
  - gmail: `https://www.googleapis.com/auth/gmail.readonly`
  - google-calendar: `https://www.googleapis.com/auth/calendar.calendarlist.readonly`,
    `https://www.googleapis.com/auth/calendar.events.readonly`,
    `https://www.googleapis.com/auth/calendar.events.freebusy`
  - google-drive: `https://www.googleapis.com/auth/drive.readonly`

  Keep `params = { access_type = "offline", prompt = "consent" }`; without
  it Google gives no refresh token. A second pass with the catalogue's own
  scopes checks that the consent screen accepts them. Google's list of the
  scopes each MCP server needs is in
  [Configure the Google Workspace MCP servers](https://developers.google.com/workspace/guides/configure-mcp-servers).
  Note that it names `gmail.modify` where the catalogue asks for
  `gmail.labels`; check labelling and trashing on that pass.
- **Add:** `mph connector add gmail`, paste the client ID and secret, sign
  in. Then the same for `google-calendar` and `google-drive`, with the same
  client.
- **Reads:**
  - gmail: `list_labels`, `search_threads` (e.g. `newer_than:7d`),
    `get_thread` on a thread it found, `list_drafts`.
  - google-calendar: `list_calendars`, `list_events` for this week,
    `get_event` on one of them, `suggest_time`.
  - google-drive: `list_recent_files`, `search_files`, `get_file_metadata`,
    then `read_file_content` on a Google Doc and `download_file_content` on
    a PDF. The contents must come back as text, not `[resource]`.
- **Outward, deny:** gmail `send_message` to yourself; google-calendar
  `create_event`; google-drive `create_file`.
- **Refused:** gmail `forward`; google-drive any tool with `delete` in its
  name, if the server lists one.
- **Not covered by denying:** Google asks for its own confirmation before
  it sends or deletes (`confirm = "ALLOW_ONCE"`). Only an allowed call
  reaches that question. If you want to try it, use a harmless call on the
  second pass, such as gmail `create_draft` to yourself, and allow it.
- **Revoke:** remove the app at
  [myaccount.google.com/permissions](https://myaccount.google.com/permissions),
  delete the OAuth client, and disable the MCP APIs if the project was made
  only for this.

## Microsoft 365

It works only for a work or school account in a tenant where Work IQ is
turned on, and only through an app the tenant registered with an
administrator's consent. Skip it if you have no such tenant. A Microsoft 365
developer tenant is the narrowest place to try it.

- **Account:** in Microsoft Entra, App registrations → New registration
  (accounts in any organizational directory). In the manifest, add the
  redirect URI `http://127.0.0.1/callback` of type Web. Under API
  permissions, add only Work IQ → Delegated → `WorkIQAgent.Ask` and have an
  administrator grant consent. Under Certificates & secrets, create a client
  secret with the shortest expiry.
- **Scopes:** the catalogue's, `WorkIQAgent.Ask` and `offline_access`.
  There is no read-only variant; the hub's approvals are what keep it
  read-only.
- **Add:** `mph connector add microsoft-365`, paste the client ID and the
  secret's Value, sign in.
- **Reads:** `get_schema`, `search_paths`, `fetch` on `/me` and
  `/me/messages?$top=3`, `fetch_blob` on a OneDrive file, `ask`.
- **Outward, deny:** `do_action` with `/me/sendMail` to yourself.
- **Revoke:** delete the client secret and the app registration, and
  remove the consent under Enterprise applications.

## Slack

- **Account:** a free test workspace of your own. At
  [api.slack.com/apps](https://api.slack.com/apps?new_app=1), Create New
  App → From scratch in that workspace. Under OAuth & Permissions, add the
  redirect URL `http://127.0.0.1`, and only these User Token Scopes:
  `search:read.public`, `search:read.private`, `search:read.mpim`,
  `search:read.im`, `search:read.files`, `search:read.users`, `files:read`,
  `channels:history`, `groups:history`, `mpim:history`, `im:history`,
  `channels:read`, `groups:read`, `mpim:read`, `im:read`, `users:read`,
  `users:read.email`, `reactions:read`, `canvases:read`.
- **Scopes, first pass:** the same list as `scopes` in the override,
  without `chat:write`, `reactions:write`, `canvases:write` and
  `files:write`.
- **Add:** `mph connector add slack`, paste the Client ID and Client
  Secret, sign in.
- **Compare:** the catalogue names only `slack_complete_file_upload`, so
  the drift check lists Slack's other tools. Put each one into `reads` or
  `outward`; this is the main finding to bring back.
- **Reads:** whichever search, read-channel and read-thread tools it
  lists, e.g. a search for a word you posted in the test workspace.
- **Outward, deny:** its send-message tool, to a channel of the test
  workspace.
- **Revoke:** delete the app, or the whole test workspace.

## Notion

- **Account:** a free workspace of your own with one test page. The hub
  registers itself with Notion, so there is nothing to type in. On Notion's
  consent screen, choose only the test page.
- **Add:** `mph connector add notion`, sign in.
- **Reads:** `notion-ai-search` for the test page, `notion-get-teams`, and
  whatever fetch tool it lists, on the test page. Its content must come back
  as text.
- **Outward, deny:** `notion-create-pages` under the test page.
- **Compare:** the catalogue names only some reads; take any read it lists
  that is not named into `reads`.
- **Revoke:** Settings → Connections, disconnect Miniphant.

## Todoist

- **Account:** a free Todoist account made for this, with one test
  project. The hub registers itself; Todoist's sign-in grants the access
  its server needs, which cannot be narrowed, so use the separate account.
- **Add:** `mph connector add todoist`, sign in.
- **Reads:** `get-overview`, `find-projects`, `find-tasks` in the test
  project, `find-tasks-by-date` for today, `search`, then `fetch` on a
  task it found.
- **Outward, deny:** `add-tasks` in the test project.
- **Revoke:** remove Miniphant from the integrations in Todoist's
  settings; delete the account.

## Linear

- **Account:** a free workspace made for this, with one team and one issue.
  The hub registers itself. If the consent screen offers a choice, allow
  read only on the first pass.
- **Add:** `mph connector add linear`, sign in.
- **Compare:** Linear does not publish its tool names, so the catalogue has
  no `reads` and only verbs in `outward` (`create_*`, `save_*`, `update_*`,
  `delete_*`). Write the reads it lists into `reads`, and check that every
  tool that writes matches `ask`.
- **Reads:** its list-issues and get-issue tools.
- **Outward, deny:** its create- or save-issue tool.
- **Revoke:** revoke Miniphant among the authorized applications in
  Linear's account settings; delete the workspace.

## Jira and Confluence

- **Account:** a free Atlassian Cloud site made for this, with one Jira
  project and one Confluence space. The hub registers itself, and you pick
  the site on the consent screen.
- **Scopes, first pass:** `read:me`, `read:account`, `offline_access`,
  `read:jira:agent-interface`, `search:jira:agent-interface`,
  `read:confluence:agent-interface`, `search:confluence:agent-interface`.
  These are the catalogue's scopes without the `write:` ones.
- **Add:** `mph connector add atlassian`, sign in, choose the test site.
- **Reads:** `discover`, `searchJiraIssuesUsingJql` (`project = TEST`),
  `getJiraIssue`, `listJiraIssueComments`, `searchConfluence`,
  `getConfluenceContent`, and `executeRead` on a read `discover` offered.
- **Outward, deny:** `createJiraIssue`, and `executeWrite` on a write
  `discover` offered. With read scopes only, an allowed call would fail;
  denied, it is not sent at all.
- **Refused:** `executeDestructive`, `deleteJiraIssue`.
- **Revoke:** [id.atlassian.com](https://id.atlassian.com) → Connected
  apps → remove; delete the site.

## GitLab

- **Account:** a GitLab.com account with a test group and project. The
  top-level group has to allow the MCP server.
  The hub registers itself, with the single `mcp` scope.
- **Add:** `mph connector add gitlab`, sign in.
- **Reads:** `get_project`, `list_merge_requests`, `get_merge_request`,
  `get_repository_file` (its text must come back), `list_work_items`,
  `search`.
- **Outward, deny:** `save_note` on a test issue.
- **Refused:** `delete_pipeline`.
- **Check:** the toolsets header keeps GitLab Duo's tools out. The drift
  check must not list any tool that starts an agent session.
- **Revoke:** User settings → Applications → revoke Miniphant.

## Brave Search

- **Account:** a Brave Search API key on the free plan, made only for
  this.
- **Needs:** Node.js 22 or later on this Mac; the hub runs
  `@brave/brave-search-mcp-server@2.2.0` with `npx`.
- **Add:** `mph connector add brave-search`, paste the key.
- **Reads:** `brave_web_search`, `brave_news_search`, `brave_image_search`
  (images are links in text, not `[image]`), `brave_local_search`,
  `brave_summarizer`.
- **Outward:** none (`read_only`). The drift check must list nothing new.
- **Revoke:** delete the key in the dashboard.

## Google Maps

- **Account:** in a Google Cloud project with billing, enable only the Maps
  Experience agent tools API. Create an API key restricted to that API, with
  a low daily quota. A Maps Demo Key works too.
- **Add:** `mph connector add google-maps`, paste the key.
- **Reads:** `search_places`, `lookup_weather`, `compute_routes`,
  `search_along_route`, `resolve_maps_urls`.
- **Outward:** none (`read_only`). The drift check must list nothing new.
- **Revoke:** delete the key.

## Browser

No account and no sign-in, so it needs no login of the owner's. It needs
Node.js and Chrome, Edge or Chromium. The real Playwright MCP is run against
a local page by

```sh
cargo test -p mphantd --test hub browser::real -- --ignored --nocapture
```

On the test hub, `mph connector add browser` and the drift check show
whether the pinned Playwright MCP still lists the tools the hub knows how to
judge. The browser belongs to a bot, so `mph app call` cannot use it: reads
and the `browser_file_upload` approval are tried by a bot
(`mph bot new pal opencode`, then `mph chat pal …`). Removing the connector
closes the browser, and `$T` held its profile.

## Grok Bot routine

- **Account:** your Grok account. Make a routine that does something
  harmless, such as summarising the day into a note, and ask Grok Bot for a
  webhook trigger on it.
- **Add:** `mph connector add grok-bot`, paste the webhook URL and the key.
  The hub serves this connector itself, so `mph connector check` sends
  nothing.
- **Outward, deny:** `start_routine` with a message. Denied, Grok Bot shows
  no run.
- **Optionally, allowed:** once, to see that a run starts. Grok Bot's
  answer stays in Grok Bot.
- **Revoke:** remove the webhook trigger from the routine.
