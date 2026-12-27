# ghswitch

**The right GitHub account for every project, automatically.**

If you use more than one GitHub account (personal, work, clients), sooner or later a commit goes out with the wrong email or a push is refused because you're signed in as someone else. ghswitch makes git pick the right account by itself:

- every project uses the account of the repo's **owner** (`github.com/devstudio/…` uses your "dev" account);
- **commits** carry that account's name and email;
- **push and pull** use that account's token;
- you can choose a different account for a single project, and the choice follows the project when you move its folder;
- before a commit or push it looks for **secrets** (keys, tokens, passwords) and files you may not want to publish, and asks you.

It's a Mac app with a menu bar icon, plus a command for the terminal. On Windows you can [build it yourself](#install-on-windows) for now. Tokens stay in the system Keychain, never in plain text on disk. English and Italian.

## Download for Mac

### [⬇ Download ghswitch-mac.dmg](../../raw/main/download/ghswitch-mac.dmg)

For Macs with an Apple chip (M1 or later), macOS 11 or later. You also need git: if it's missing, macOS offers to install it.

1. Open the `.dmg` and drag **ghswitch** onto **Applications**.
2. Open it. Apple hasn't verified this app, so macOS blocks it the first time: close the warning.
3. Go to **System Settings → Privacy & Security**, scroll down and press **Open Anyway**.

After each update the Keychain asks again for permission to read your tokens: choose **Always Allow**.

**Before deleting the app**, turn off "ghswitch on" in Settings: git uses the app to sign in to GitHub. If you move it to another folder, reopen it and press **Repair**.

## Install on Windows

There's no ready-made installer yet, so for now you build it yourself on your PC. It takes a few steps, only the first time. **It hasn't been tried on Windows yet**: something may not work.

You need Windows 10 or 11, and these free programs:

- [Git for Windows](https://git-scm.com/download/win);
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/): in the installer, select **Desktop development with C++**;
- [Rust](https://www.rust-lang.org/tools/install), with the default options;
- [Node.js](https://nodejs.org), LTS version;
- on Windows 10 only, [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/), if it isn't there already.

Then:

1. On this page press **Code → Download ZIP** and extract it.
2. Open the extracted folder, then its `app` folder. Click the address bar, type `cmd` and press Enter: a Command Prompt opens there.
3. Run this command. The first time it takes several minutes:

   ```bat
   npx @tauri-apps/cli@2 build
   ```

4. Open `app\src-tauri\target\release\bundle\nsis` and double-click the file ending in `-setup.exe`.
5. If Windows shows "Windows protected your PC", press **More info → Run anyway**: the app isn't signed.
6. Open **ghswitch** from the Start menu and follow [Getting started](#getting-started).

**Before uninstalling**, turn off "ghswitch on" in Settings, as on the Mac.

## Getting started

1. **Add your accounts.** In **Accounts**, the app opens GitHub's token page with the right permissions already selected. Generate the token, copy it, paste it into the app. Repeat for each account.
2. **Turn it on.** Press **Turn on**. ghswitch saves a copy of your git configuration first, and puts it back if you turn it off.
3. **Work as usual.** `git commit`, `git push` and `git pull` now use the right account in the app, in the terminal and in editors like VS Code. The checks work even when the app is closed.

If an organization uses single sign-on (SSO), open **Configure SSO** next to the token on GitHub and authorize it.

## What you can do in the app

### Projects

All the projects on your computer, grouped by account. The little branch next to each name shows where it stands: a single dot (not on GitHub yet), dashed (changes to commit), with an arrow (commits to push), full (all saved and pushed), broken and red (something to fix, with the button to fix it).

- **Commit, push, pull**, choosing which files to include. **Pull all** updates every project at once.
- **See what changed** line by line, and **discard** what you don't want. Discarded versions go to the Trash.
- **History**: look at past commits and undo them. The last commit, if it isn't on GitHub yet, is simply taken back; the others are undone with a new commit, so nothing already shared is rewritten.
- **Branches**: create, switch, merge and delete them. You're asked before any commit could be lost.
- **Conflicts**: when two sides changed the same lines, choose what to keep at each point: yours, the incoming version, or both. You can cancel at any time and go back to before the merge.
- **Put on GitHub**: turn a local folder into a repo, private or public.
- **Fix past commits** made with the wrong email, or remove AI signatures (`Co-Authored-By: …`) from them. Commits already on GitHub are only replaced if you ask for it explicitly.
- **Change owner** when a project points to the wrong account.

- **Remove from the list** the projects and repos you don't want to see. Nothing is deleted, and you can put them back from Settings.

Projects connected to someone else's repo are kept in a separate group. You can pull their updates, or create your own repo and carry on there.

### GitHub

The repos of all your accounts in one list. Download them already set up, create new ones, or **manage** them: description, public or private, name, people and invitations, archive. For safety the token can't delete repos, so for that the app takes you to GitHub.

The page also shows which ones are already on your computer, even when the folder has another name or is linked to another copy, and what exists only there. So you don't download the same project twice.

### Settings

Turn ghswitch on or off, open it at login, choose the language and the folders to search, and remove AI signatures from new commits.

### AI agents

ghswitch can work for Claude, ChatGPT and Codex, Muse Code, Hermes and any other agent that supports [MCP](https://modelcontextprotocol.io). In **Settings → AI agents** press **Connect** (for Claude it covers both the chat and Claude Code), then quit and reopen the agent. Now you can ask things like:

- "Check my projects and tell me what doesn't add up": wrong accounts or emails, expired tokens, two folders linked to the same repo, repos that no longer exist, work never pushed.
- "Commit and push what I did today in the shop project."
- "Pull this project and help me sort out the conflicts."

An agent can read your projects, commit, push, pull, work with branches and conflicts, choose accounts and create private repos. It **can't** see tokens, delete anything, discard changes, make a repo public, invite people or rewrite commits: those stay in the app. If the secrets check finds something, the question comes to you in a window, not to the agent. The window says which project and which agent it's for; meanwhile the agent tells you it's waiting, and can bring the window back to the front.

What an agent looks at, such as project names and changed lines, is sent to the service that runs it. Lines that look like secrets are hidden first.

For other agents, the command to configure is `ghswitch mcp`; **Other agents…** shows the text to copy.

## The secrets check

Before a commit or push ghswitch looks for:

- **secrets**: API keys and tokens (GitHub, AWS, OpenAI, Anthropic, Google, Stripe, Slack), private keys, addresses with a password inside, suspicious assignments such as `api_key = "…"`;
- **suspicious file names**: `.env`, `*.pem`, `*.key`, `id_rsa*`, `credentials.json` and so on;
- **files for AI tools** (`CLAUDE.md`, `AGENTS.md`, `.cursor/`), which often contain internal notes;
- **documents and media added for the first time**, and any file over 5 MB.

For each one you decide: publish it anyway, take it out of git (it stays on your disk), or stop and fix it. Everything happens on your computer and nothing is sent anywhere. It isn't infallible: it uses known patterns and can't read the content of images and PDFs.

Your answers are remembered outside the project, in the ghswitch settings, and apply to that version of the file: if it changes, ghswitch asks again. Secrets are kept only as SHA-256 fingerprints.

To skip the check once: `GHSWITCH_SKIP_SCAN=1 git push`. This works for people, not for AI agents.

## What AI agents can put online

When an agent uploads something, ghswitch shows you where it goes, which commits and files it contains and why, and you decide:

- **private repo**: you approve the first upload, then the agent can go on alone;
- **public repo**, or one whose visibility is unknown: you approve every upload;
- **secrets and private files**: always asked, even in a repo you already approved;
- deleting an online branch or replacing commits that are already online: always asked.

In **AI rules** you can change this for one project or for all of them, list what must never go online, what needs a question and what is fine, and leave a note. Every connected agent reads the same rules, and ghswitch enforces them even if an agent ignores them. Agents can suggest a rule; you accept it or not.

**Activity** shows what each agent did, when, on which files, why, and what you answered. An agent that runs plain git with `--no-verify` can skip the checks: ghswitch can't always prevent it, but it marks those commits and uploads.

## Full backup

GitHub only has what you committed. **Backup** copies the whole project folder, including files that aren't on GitHub and the history, to a place you choose: an external disk, a server connected from Finder, iCloud Drive, or the folder of Google Drive or Dropbox if you have their app. Only what changed is copied, and earlier versions and deleted files are kept for 30 days. Folders that can be rebuilt (`node_modules`, `target` and similar) are left out unless you tick them. Before sending passwords or keys off your computer, ghswitch asks.

To get something back, open the backup folder and copy it: it's made of normal files, in `Backup ghswitch/<project>/files`.

## From the terminal

The app doesn't need any of this. To use only the command, install [Rust](https://www.rust-lang.org/tools/install) and run, from the project folder:

```sh
cargo install --path .
ghswitch add personal   # asks for name, email, token and owners
ghswitch setup          # connects git; asks first and saves a copy of ~/.gitconfig
```

| Command | What it does |
|---|---|
| `ghswitch status` | Shows which account this project uses, and why |
| `ghswitch use [name]` | Chooses the account for this project; `--auto` goes back to the automatic choice |
| `ghswitch add [name]` | Adds an account, or replaces the token of an existing one |
| `ghswitch list` · `remove <name>` · `default <name>` | Lists accounts, removes one, sets the one for projects not on GitHub |
| `ghswitch owner [owner[/repo]]` | Fixes the owner in the project's address; offers to create the repo if it doesn't exist |
| `ghswitch repos` · `clone [owner/repo]` | Lists your repos; downloads one already set up |
| `ghswitch scan [--all]` | Runs the secrets check now |
| `ghswitch doctor [folder] [--fix]` | Checks every project under a folder and fixes what it can |
| `ghswitch hooks install` | Adds ghswitch to projects with their own hooks folder, such as husky |
| `ghswitch mcp` | Lets AI agents use ghswitch (they start it themselves) |
| `ghswitch uninstall` | Puts your git configuration back as it was |

`ghswitch <command> --help` has the details.

## What changes on your computer

| Where | What |
|---|---|
| `~/.gitconfig` | A block between `# >>> ghswitch` and `# <<< ghswitch`, and the default account's name and email |
| `~/.config/ghswitch/` | Accounts (never the tokens), git hooks, and backups of `~/.gitconfig` |
| System Keychain | The tokens, under the name `ghswitch` |

On Windows the ghswitch folder is `%APPDATA%\ghswitch`, and the tokens are in Credential Manager.

Turning ghswitch off (or running `ghswitch uninstall`) restores `~/.gitconfig`. If you changed the file in the meantime, only the ghswitch parts are removed.

The hooks already in your projects keep working: ghswitch runs them after its own.

## Good to know

- Only `github.com` over HTTPS. Projects that use SSH are pointed out, and the app converts them in one click.
- GitHub Desktop, and other programs that don't use git's own credentials, push with their own account.
- `git commit --no-verify` skips every check, as with any git hook.
- Tokens don't travel between computers: add your accounts again on each one.

## Building it

You need Rust and Node.

```sh
cargo test                                   # tests, in a temporary environment
cd app && npx @tauri-apps/cli@2 build        # the app, for this computer
app/pacchetto.sh                             # from the root: the .dmg in download/
```

With an "Apple Development" certificate, set `APPLE_SIGNING_IDENTITY` when building: the Keychain then remembers its permission between versions.

The app is written in Rust with [Tauri](https://tauri.app); the interface is plain HTML, CSS and JavaScript in `app/ui`.

## License

ghswitch is free to use, but it is **not open source**. You may use it, read the code and build an unmodified copy for yourself. You may not modify it or redistribute it: to share it, share the link to this page. See [LICENSE](LICENSE).

The components by other authors keep their own licenses, listed in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
