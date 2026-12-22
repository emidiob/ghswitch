//! `ghswitch mcp`: lascia usare ghswitch agli agenti AI (Claude, Codex…) col protocollo MCP, una riga
//! JSON per messaggio su stdin e stdout.
//!
//! Un agente può guardare, trovare incongruenze e fare il lavoro di tutti i giorni. Restano fuori, da
//! fare nell'app: eliminare, scartare modifiche, rendere pubblico, invitare, riscrivere la storia,
//! toccare i token. Se il controllo dei segreti trova qualcosa, la domanda arriva all'utente in una
//! finestra e mai all'agente. I testi per gli agenti sono in inglese; gli errori nella lingua scelta.

use crate::api::{self, ProjectView};
use crate::changes::{self, Diff};
use crate::conflicts::{self, Answer};
use crate::scan::{self, Kind, rules};
use crate::settings::Settings;
use crate::work::Conflict;
use crate::{branches, commands, git::Git, work};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "ghswitch makes git use the right GitHub account for every project on this computer. \
Start with find_problems to spot inconsistencies, or list_projects to get the paths that the other tools need. \
Before committing, look at the changes and tell the user what you are about to publish. \
If the secrets check finds something, a window asks the user: never work around it. \
Deleting, discarding changes, making a repo public, inviting people, rewriting commits and handling tokens \
are not available here: the user does them in the ghswitch app.";

/// Da chiamare a inizio processo, prima di ogni altro thread.
pub fn prepare() {
    // SAFETY: c'è un solo thread. Le domande vanno in una finestra (il terminale è dell'agente) e il
    // controllo dei segreti non si salta.
    unsafe {
        std::env::set_var("GHSWITCH_ASK", "window");
        std::env::remove_var("GHSWITCH_SKIP_SCAN");
    }
}

pub fn run() -> Result<()> {
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = answer(&line) {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
    }
    Ok(())
}

/// La risposta a un messaggio; `None` per le notifiche.
fn answer(line: &str) -> Option<Value> {
    let error = |id: Value, code: i32, message: &str| {
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }))
    };
    let Ok(request) = serde_json::from_str::<Value>(line) else {
        return error(Value::Null, -32700, "Parse error");
    };
    let id = request.get("id").filter(|i| !i.is_null())?.clone();
    let params = &request["params"];
    let result = match request["method"].as_str() {
        Some("initialize") => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.iter().find(|v| **v == asked);
            json!({
                "protocolVersion": version.unwrap_or(&VERSIONS[0]),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "ghswitch", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })
        }
        Some("ping") => json!({}),
        Some("tools/list") => json!({ "tools": tools() }),
        Some("tools/call") => {
            let name = params["name"].as_str().unwrap_or_default();
            if !TOOLS.iter().any(|t| t.name == name) {
                return error(id, -32602, "Unknown tool");
            }
            let (text, failed) = match call(name, &Args(&params["arguments"])) {
                Ok(Value::String(text)) => (text, false),
                Ok(value) => (value.to_string(), false),
                Err(e) => (format!("{e:#}"), true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
        }
        _ => return error(id, -32601, "Method not found"),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

// ------------------------------------------------------------- strumenti

struct Tool {
    name: &'static str,
    title: &'static str,
    about: &'static str,
    /// Nome, tipo e descrizione; un `?` in fondo al nome vuol dire facoltativo.
    args: &'static [(&'static str, &'static str, &'static str)],
    /// Cosa può fare: solo leggere, cambiare questo computer, o anche GitHub.
    reach: Reach,
}

#[derive(PartialEq)]
enum Reach {
    Read,
    Local,
    Online,
}
use Reach::{Local, Online, Read};

const PROJECT: (&str, &str, &str) = (
    "project",
    "string",
    "Absolute path of the project folder, as given by list_projects",
);

const TOOLS: [Tool; 21] = [
    Tool {
        name: "find_problems",
        title: "Find problems",
        about: "Checks everything at once and lists what looks wrong or inconsistent: accounts and tokens, projects \
                with the wrong account or email, two folders linked to the same repo, repos that no longer exist, work \
                not saved or not pushed. Each item says which tool can fix it, if there is one. Takes a few seconds.",
        args: &[],
        reach: Read,
    },
    Tool {
        name: "list_projects",
        title: "List projects",
        about: "The git projects on this computer, most recent first, with their GitHub repo, account, branch and \
                pending work.",
        args: &[(
            "search?",
            "string",
            "Only projects whose name, repo or path contains this text",
        )],
        reach: Read,
    },
    Tool {
        name: "project_details",
        title: "Project details",
        about: "One project in full: problems found, changed files, branches and conflicts to resolve.",
        args: &[PROJECT],
        reach: Read,
    },
    Tool {
        name: "show_changes",
        title: "Show changes",
        about: "The changes to one file not committed yet, or those made by one commit. Lines that look like secrets \
                are hidden.",
        args: &[
            PROJECT,
            (
                "file?",
                "string",
                "A changed file, as listed by project_details",
            ),
            (
                "commit?",
                "string",
                "A commit id from history, instead of a file",
            ),
        ],
        reach: Read,
    },
    Tool {
        name: "history",
        title: "History",
        about: "The latest commits of the current branch, and whether each one is already on GitHub.",
        args: &[PROJECT],
        reach: Read,
    },
    Tool {
        name: "list_accounts",
        title: "List accounts",
        about: "The GitHub accounts set up in ghswitch and the owners each one manages. Never includes tokens.",
        args: &[],
        reach: Read,
    },
    Tool {
        name: "list_github_repos",
        title: "List GitHub repos",
        about: "The repos on GitHub that the accounts can see.",
        args: &[(
            "search?",
            "string",
            "Only repos whose name contains this text",
        )],
        reach: Read,
    },
    Tool {
        name: "set_account",
        title: "Choose the account",
        about: "Chooses which account a project uses. Without an account, goes back to the automatic choice.",
        args: &[
            PROJECT,
            ("account?", "string", "Account name from list_accounts"),
        ],
        reach: Local,
    },
    Tool {
        name: "fix_email",
        title: "Fix the email",
        about: "Makes the next commits of a project use the name and email of its account. Past commits don't change.",
        args: &[PROJECT],
        reach: Local,
    },
    Tool {
        name: "use_https",
        title: "Switch to HTTPS",
        about: "Switches a project's GitHub links from SSH to HTTPS, so ghswitch can choose the account.",
        args: &[PROJECT],
        reach: Local,
    },
    Tool {
        name: "commit",
        title: "Commit",
        about: "Commits the chosen files with the right account. Doesn't push. If the secrets check finds something, \
                the user is asked in a window and this waits for the answer.",
        args: &[
            PROJECT,
            ("message", "string", "What changed, in a few words"),
            (
                "files",
                "array",
                "Changed files to include, exactly as listed by project_details",
            ),
        ],
        reach: Local,
    },
    Tool {
        name: "push",
        title: "Push",
        about: "Uploads the commits of the current branch to GitHub with the right account.",
        args: &[PROJECT],
        reach: Online,
    },
    Tool {
        name: "pull",
        title: "Pull",
        about: "Downloads new commits from GitHub and merges them. If the same lines changed on both sides, the merge \
                stays open: use resolve_conflict on each file, then finish_merge.",
        args: &[PROJECT],
        reach: Local,
    },
    Tool {
        name: "create_branch",
        title: "Create a branch",
        about: "Creates a branch from the current one and switches to it.",
        args: &[PROJECT, ("name", "string", "Name of the new branch")],
        reach: Local,
    },
    Tool {
        name: "switch_branch",
        title: "Switch branch",
        about: "Switches a project to another branch.",
        args: &[PROJECT, ("name", "string", "Branch name")],
        reach: Local,
    },
    Tool {
        name: "merge_branch",
        title: "Merge a branch",
        about: "Merges another branch into the current one, on this computer. Conflicts work as in pull.",
        args: &[PROJECT, ("name", "string", "Branch to merge")],
        reach: Local,
    },
    Tool {
        name: "resolve_conflict",
        title: "Resolve a conflict",
        about: "Decides a file in conflict. To combine both versions, edit the file first and use \"disk\".",
        args: &[
            PROJECT,
            ("file", "string", "The file in conflict"),
            (
                "keep",
                "string",
                "\"mine\", \"theirs\", or \"disk\" for the file as it is now",
            ),
        ],
        reach: Local,
    },
    Tool {
        name: "finish_merge",
        title: "Finish the merge",
        about: "Completes an open merge once every conflict is decided. With cancel, goes back to before the merge.",
        args: &[
            PROJECT,
            ("cancel?", "boolean", "Go back to before the merge"),
        ],
        reach: Local,
    },
    Tool {
        name: "put_on_github",
        title: "Put on GitHub",
        about: "Creates a private repo on GitHub and links the project to it. Then use push to upload the commits.",
        args: &[PROJECT, ("repo", "string", "owner/name of the new repo")],
        reach: Online,
    },
    Tool {
        name: "hide_project",
        title: "Remove from the list",
        about: "Removes a project from ghswitch's list. Nothing is deleted, from the disk or from GitHub.",
        args: &[PROJECT],
        reach: Local,
    },
    Tool {
        name: "unhide_project",
        title: "Put back in the list",
        about: "Puts back a project removed with hide_project. Without a project, lists the removed ones.",
        args: &[("project?", "string", "Absolute path of the project folder")],
        reach: Local,
    },
];

fn tools() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|t| {
            let mut properties = serde_json::Map::new();
            let mut required = Vec::new();
            for (name, kind, about) in t.args {
                let key = name.trim_end_matches('?');
                if key == *name {
                    required.push(key);
                }
                let mut p = json!({ "type": kind, "description": about });
                if *kind == "array" {
                    p["items"] = json!({ "type": "string" });
                }
                properties.insert(key.into(), p);
            }
            json!({
                "name": t.name,
                "title": t.title,
                "description": t.about,
                "inputSchema": { "type": "object", "properties": properties, "required": required },
                "annotations": {
                    "title": t.title,
                    "readOnlyHint": t.reach == Read,
                    "destructiveHint": false,
                    "openWorldHint": t.reach == Online,
                },
            })
        })
        .collect()
}

struct Args<'a>(&'a Value);

impl Args<'_> {
    fn maybe(&self, key: &str) -> Option<&str> {
        self.0[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    fn text(&self, key: &str) -> Result<&str> {
        self.maybe(key)
            .with_context(|| format!("\"{key}\" is missing"))
    }

    /// Solo un progetto dentro le cartelle in cui ghswitch cerca, e solo la sua cartella principale.
    fn project(&self) -> Result<PathBuf> {
        let asked = Path::new(self.text("project")?);
        let real = asked
            .canonicalize()
            .with_context(|| format!("{} does not exist", asked.display()))?;
        let inside = Settings::load()
            .effective_roots()
            .iter()
            .any(|r| r.canonicalize().is_ok_and(|r| real.starts_with(r)));
        if !asked.is_absolute() || !inside || !asked.join(".git").exists() {
            bail!("Not a project ghswitch knows. Use a path from list_projects.");
        }
        Ok(asked.to_path_buf())
    }
}

fn call(name: &str, args: &Args) -> Result<Value> {
    match name {
        "find_problems" => return problems(),
        "list_projects" => {
            let search = args.maybe("search").unwrap_or_default().to_lowercase();
            let found: Vec<Value> = Settings::load()
                .projects()?
                .iter()
                .filter(|p| {
                    let repo = p.repo.as_deref().unwrap_or_default();
                    format!("{} {repo} {}", p.name, p.path)
                        .to_lowercase()
                        .contains(&search)
                })
                .map(summary)
                .collect();
            return Ok(json!(found));
        }
        "list_accounts" => return Ok(serde_json::to_value(api::overview()?)?),
        "list_github_repos" => {
            let search = args.maybe("search").unwrap_or_default().to_lowercase();
            let mut all = api::github_repos()?;
            all.repos
                .retain(|r| r.full_name.to_lowercase().contains(&search));
            return Ok(serde_json::to_value(all)?);
        }
        "unhide_project" => {
            let mut settings = Settings::load();
            let Some(path) = args.maybe("project") else {
                return Ok(json!(settings.hidden));
            };
            if !settings.hidden.iter().any(|p| p == Path::new(path)) {
                bail!("This project was not removed from the list.");
            }
            settings.unhide(Path::new(path))?;
            return Ok("Back in the list.".into());
        }
        _ => {}
    }

    let path = args.project()?;
    // Quello che passa dall'account giusto funziona solo con ghswitch attivo.
    if matches!(
        name,
        "commit" | "push" | "pull" | "merge_branch" | "finish_merge" | "put_on_github"
    ) {
        api::ensure_active()?;
    }
    let done = match name {
        "project_details" => {
            let view = api::project(&path)?;
            let list = branches::list(&path).ok();
            let open = conflicts::list(&path).unwrap_or_default();
            let mut all = serde_json::to_value(view)?;
            all["branches"] = serde_json::to_value(list)?;
            all["conflicts"] = json!(
                open.iter()
                    .map(|c| json!({ "file": c.path, "deleted_by_me": c.mine_gone, "deleted_by_them": c.theirs_gone }))
                    .collect::<Vec<_>>()
            );
            return Ok(all);
        }
        "show_changes" => {
            let mut diff = match (args.maybe("commit"), args.maybe("file")) {
                (Some(id), _) => changes::look_commit(&path, id)?,
                (None, Some(file)) => changes::look(&path, file)?,
                (None, None) => bail!("Give either a file or a commit."),
            };
            hide_secrets(&mut diff);
            return Ok(patch(&diff).into());
        }
        "history" => return Ok(serde_json::to_value(changes::history(&path)?)?),
        "set_account" => {
            api::set_project_account(&path, args.maybe("account"))?;
            return Ok(summary(&api::project(&path)?));
        }
        "fix_email" => {
            api::fix_identity(&path)?;
            "The next commits will use the account's name and email.".to_string()
        }
        "use_https" => {
            api::use_https(&path)?;
            "The project now uses HTTPS.".into()
        }
        "commit" => {
            let files: Vec<String> = args.0["files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| Some(f.as_str()?.to_string()))
                .collect();
            work::commit(&path, args.text("message")?, &files)?;
            "Committed. Not on GitHub yet: use push.".into()
        }
        "push" => {
            let notes = work::push(&path)?;
            format!("Pushed. {}", notes.unwrap_or_default())
        }
        "pull" => joined(work::pull(&path, true))?,
        "merge_branch" => joined(branches::merge(&path, args.text("name")?, true))?,
        "create_branch" => {
            branches::create(&path, args.text("name")?)?;
            "Created: the project is now on it.".into()
        }
        "switch_branch" => {
            branches::switch(&path, args.text("name")?)?;
            "Switched.".into()
        }
        "resolve_conflict" => {
            let keep = match args.text("keep")? {
                "mine" => Answer::Mine,
                "theirs" => Answer::Theirs,
                "disk" => Answer::Disk,
                _ => bail!("\"keep\" must be mine, theirs or disk"),
            };
            conflicts::resolve(&path, args.text("file")?, &keep)?;
            match conflicts::list(&path)?.len() {
                0 => "Decided. No conflicts left: use finish_merge.".into(),
                n => format!("Decided. Conflicts left: {n}."),
            }
        }
        "finish_merge" => {
            if args.0["cancel"].as_bool() == Some(true) {
                conflicts::abort(&path)?;
                "Merge cancelled: everything is as before.".into()
            } else {
                conflicts::finish(&path)?;
                "Merge completed. Not on GitHub yet: use push.".into()
            }
        }
        "put_on_github" => {
            if !Git::new(&path).remotes().is_empty() {
                bail!("The project is already linked to a repo.");
            }
            let exe = std::env::current_exe()?;
            let target = args.text("repo")?;
            if !commands::launch(&exe, &path, &["owner", "--create", "--", target])? {
                bail!("The user said no.");
            }
            "Private repo created and linked. Use push to upload the commits.".into()
        }
        "hide_project" => {
            Settings::load().hide(&path)?;
            "Removed from the list. The folder and the repo are untouched.".into()
        }
        _ => bail!("Unknown tool"),
    };
    Ok(done.trim().into())
}

fn joined(result: Result<usize>) -> Result<String> {
    match result {
        Ok(0) => Ok("Already up to date.".into()),
        Ok(n) => Ok(format!("Done: {n} commits merged.")),
        Err(e) => match e.downcast::<Conflict>() {
            Ok(c) => Ok(format!(
                "The merge is open: {} files changed on both sides. Look at project_details, use resolve_conflict on \
                 each file, then finish_merge (or finish_merge with cancel).",
                c.files
            )),
            Err(e) => Err(e),
        },
    }
}

fn summary(p: &ProjectView) -> Value {
    let w = p.work.as_ref();
    json!({
        "path": p.path,
        "name": p.name,
        "repo": p.repo,
        "account": p.account,
        "account_chosen_by": p.reason,
        "belongs_to_someone_else": p.foreign,
        "branch": w.and_then(|w| w.branch.clone()),
        "changed_files": w.map(|w| w.changes.len()),
        "commits_to_push": w.map(|w| w.ahead),
        "merge_open": w.is_some_and(|w| w.merging),
        "problems": p.findings.iter().map(|f| &f.text).collect::<Vec<_>>(),
    })
}

/// Le modifiche come testo: molto più corte che in JSON.
fn patch(diff: &Diff) -> String {
    let mut out = String::new();
    for f in &diff.files {
        out.push_str(&format!("=== {}\n", f.path));
        if f.binary {
            out.push_str("(binary or very large file)\n");
        }
        for l in &f.lines {
            match l.kind {
                '@' => out.push_str("...\n"),
                kind => out.push_str(&format!("{kind}{}\n", l.text)),
            }
        }
        if f.cut {
            out.push_str("(the rest is too long to show)\n");
        }
    }
    if diff.more > 0 {
        out.push_str(&format!("({} more files)\n", diff.more));
    }
    if out.is_empty() {
        out.push_str("No changes.");
    }
    out
}

/// Quello che legge un agente esce dal computer: le righe con un segreto non gli arrivano.
fn hide_secrets(diff: &mut Diff) {
    const HIDDEN: &str = "[hidden by ghswitch: looks like a secret]";
    for f in &mut diff.files {
        let text: Vec<&str> = f.lines.iter().map(|l| l.text.as_str()).collect();
        let found = scan::scan_content(&f.path, text.join("\n").as_bytes());
        // Di una chiave privata si riconosce solo la prima riga; un `.env` è tutto da non mostrare.
        let whole = rules::classify_path(&f.path, 0) == Some(Kind::SuspiciousFile)
            || text.iter().any(|l| l.contains("PRIVATE KEY"));
        let lines: Vec<usize> = found.iter().filter_map(|x| x.line).collect();
        for (i, l) in f.lines.iter_mut().enumerate() {
            if l.kind != '@' && (whole || lines.contains(&(i + 1))) {
                l.text = HIDDEN.into();
            }
        }
    }
}

// ------------------------------------------------------------- incongruenze

const MONTH: u64 = 30 * 24 * 3600;

fn problems() -> Result<Value> {
    let overview = api::overview()?;
    let projects = Settings::load().projects()?;
    let mut out = Vec::new();
    let mut add = |place: &str, kind: &str, text: String, fix: &str| {
        out.push(json!({ "where": place, "kind": kind, "text": text, "fix": fix }));
    };
    const APP: &str = "the user, in the ghswitch app";

    if !overview.active {
        add(
            "ghswitch",
            "not_active",
            "ghswitch is off: git uses its old accounts.".into(),
            APP,
        );
    }
    for r in overview.repairs {
        add("ghswitch", "needs_repair", r, APP);
    }
    for a in &overview.accounts {
        match api::token_status(&a.name) {
            Err(e) => add(&a.name, "token", format!("{e:#}"), APP),
            Ok(warnings) => {
                for w in warnings {
                    add(&a.name, "token", w, APP);
                }
            }
        }
    }
    // Se un account non risponde, un repo che manca dall'elenco potrebbe essere suo.
    let online: Option<Vec<String>> = api::github_repos()
        .ok()
        .filter(|l| l.errors.is_empty())
        .map(|l| l.repos.iter().map(|r| r.full_name.to_lowercase()).collect());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());

    let mut folders: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for p in &projects {
        for f in &p.findings {
            let fix = match f.code {
                "identity" => "fix_email",
                "ssh" => "use_https",
                "unknown_owner" => "set_account",
                _ => APP,
            };
            add(&p.path, f.code, f.text.clone(), fix);
        }
        if let Some(repo) = &p.repo {
            folders
                .entry(repo.to_lowercase())
                .or_default()
                .push(&p.path);
            let name = repo.split_once('/').map_or("", |(_, n)| n);
            if !name.eq_ignore_ascii_case(&p.name) {
                let text = format!("The folder is called {} but the repo is {repo}.", p.name);
                add(
                    &p.path,
                    "different_name",
                    text,
                    "nothing to do if it's on purpose",
                );
            }
            let missing = online
                .as_ref()
                .is_some_and(|all| !all.contains(&repo.to_lowercase()));
            if missing && !p.foreign {
                let text = format!(
                    "{repo} is not among the repos the accounts can see: it was renamed, deleted, or belongs to \
                     another account."
                );
                add(&p.path, "repo_not_found", text, APP);
            }
        }
        let Some(w) = &p.work else { continue };
        if w.merging {
            add(
                &p.path,
                "merge_open",
                "A merge was left open.".into(),
                "resolve_conflict, then finish_merge",
            );
        }
        if !w.remote {
            add(
                &p.path,
                "only_here",
                "Exists only on this computer: no backup on GitHub.".into(),
                "put_on_github",
            );
        } else if w.ahead > 0 && !p.foreign {
            add(
                &p.path,
                "not_pushed",
                format!("{} commits not on GitHub.", w.ahead),
                "push",
            );
        }
        if !w.changes.is_empty() && p.last_used > 0 && now.saturating_sub(p.last_used) > MONTH {
            let text = format!(
                "{} changed files, not committed for over a month.",
                w.changes.len()
            );
            add(&p.path, "forgotten_changes", text, "commit");
        }
    }
    for (repo, paths) in folders.iter().filter(|(_, p)| p.len() > 1) {
        let text = format!(
            "{} folders are linked to this repo: {}",
            paths.len(),
            paths.join(", ")
        );
        add(repo, "duplicate", text, "ask the user which one to keep");
    }
    Ok(
        json!({ "projects_checked": projects.len(), "github_checked": online.is_some(), "problems": out }),
    )
}
