//! `ghswitch mcp`: lascia usare ghswitch agli agenti AI (Claude, Codex…) col protocollo MCP, una riga
//! JSON per messaggio su stdin e stdout.
//!
//! Un agente può guardare, trovare incongruenze e fare il lavoro di tutti i giorni. Restano fuori, da
//! fare nell'app: eliminare, scartare modifiche, rendere pubblico, invitare, riscrivere la storia,
//! toccare i token. Se il controllo dei segreti trova qualcosa, la domanda arriva all'utente in una
//! finestra e mai all'agente. I testi per gli agenti sono in inglese; gli errori nella lingua scelta.

use crate::activity::{self, Entry};
use crate::api::{self, ProjectView};
use crate::changes::{self, Diff};
use crate::conflicts::{self, Answer};
use crate::policy::{Judge, Policy, Rules, Say, Uploads};
use crate::scan::{self, Kind, rules};
use crate::settings::Settings;
use crate::work::Conflict;
use crate::{actor, backup, branches, commands, git::Git, local, prompt, uploads, waiting, work};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "ghswitch makes git use the right GitHub account for every project on this computer. \
Start with find_problems to spot inconsistencies, or list_projects to get the paths that the other tools need. \
Before committing or pushing in a project, read its rules with read_rules: they are the user's, are the same for every \
AI, and say what can go online, what needs a question and what never does. ghswitch enforces them anyway. If something \
looks private and no rule covers it, leave it out and ask the user, or propose a rule with suggest_rule. \
Use activity to see what you and other AIs did before, and why. \
Always go through these tools and not plain git, never skip the checks (--no-verify), and say why in \"why\": the user \
reads it. Before committing, look at the changes and tell the user what you are about to publish. \
If ghswitch needs an approval, it opens a window on the user's screen: tell the user, then use wait_for_result. \
Never answer the window yourself and never work around it. \
Before cloning a repo, look at \"local\" in list_github_repos: the project may already be on this computer under \
another name, with files that are not on GitHub. Work in that folder instead of downloading another copy. \
Deleting, discarding changes, making a repo public, inviting people, rewriting commits and handling tokens \
are not available here: the user does them in the ghswitch app.";

/// Da chiamare a inizio processo, prima di ogni altro thread.
pub fn prepare() {
    // SAFETY: c'è un solo thread. Le domande vanno in una finestra (il terminale è dell'agente) e il
    // controllo dei segreti non si salta.
    unsafe {
        std::env::set_var("GHSWITCH_ASK", "window");
        std::env::remove_var("GHSWITCH_SKIP_SCAN");
        // Finché non dice il suo nome.
        std::env::set_var(actor::AGENT_VAR, "AI");
    }
}

/// Quanto si aspetta prima di dire all'agente che il lavoro continua: molti rinunciano dopo un minuto.
const PATIENCE: Duration = Duration::from_secs(45);
/// Con una finestra aperta si avvisa prima: chi è al computer deve sapere che c'è.
const WINDOW_PATIENCE: Duration = Duration::from_secs(12);
const WAIT: &str = "wait_for_result";

/// Le attese, più corte nei test.
fn patience(normal: Duration) -> Duration {
    std::env::var("GHSWITCH_MCP_PATIENCE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(normal, Duration::from_millis)
}

/// Testo per l'agente, e se è un errore.
type Outcome = (String, bool);

struct Job {
    id: Value,
    name: String,
    args: Value,
}

/// Legge i messaggi senza mai fermarsi: con una finestra aperta per un progetto gli altri vanno avanti.
/// Le richieste sullo stesso progetto restano in fila, nell'ordine in cui arrivano.
pub fn run() -> Result<()> {
    let mut lanes: HashMap<PathBuf, Sender<Job>> = HashMap::new();
    std::thread::scope(|s| {
        for line in std::io::stdin().lock().lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let Some(message) = answer(&line, lanes.is_empty()) else {
                continue;
            };
            let job = match message {
                Reply::Now(reply) => {
                    send(&reply);
                    continue;
                }
                Reply::Later(job) => job,
            };
            let Some(project) = Args(&job.args).maybe("project").map(PathBuf::from) else {
                s.spawn(move || deliver(&job.id, None, outcome(&job.name, &job.args)));
                continue;
            };
            let key = project.canonicalize().unwrap_or(project);
            let lane = lanes.entry(key.clone()).or_insert_with(|| {
                let (tx, rx) = channel();
                s.spawn(move || serve(&key, &rx));
                tx
            });
            let _ = lane.send(job);
        }
        lanes.clear(); // chi ha ancora un lavoro lo finisce, poi si esce
        Ok(())
    })
}

/// Un messaggio per riga, mai mescolati tra un thread e l'altro.
fn send(reply: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{reply}").and_then(|()| out.flush());
}

fn deliver(id: &Value, earlier: Option<Outcome>, (text, failed): Outcome) {
    let mut content = Vec::new();
    if let Some((text, failed)) = earlier {
        let how = if failed { "failed" } else { "finished" };
        let text = format!("The operation that was waiting has {how}: {text}");
        content.push(json!({ "type": "text", "text": text }));
    }
    content.push(json!({ "type": "text", "text": text }));
    send(
        &json!({ "jsonrpc": "2.0", "id": id, "result": { "content": content, "isError": failed } }),
    );
}

/// Un lavoro partito e non ancora finito.
struct Running {
    since: SystemTime,
    result: Receiver<Outcome>,
}

impl Running {
    /// Il risultato, se arriva in tempo.
    fn wait(&self, project: &Path, asked_again: bool) -> Option<Outcome> {
        let start = Instant::now();
        loop {
            match self.result.recv_timeout(Duration::from_millis(200)) {
                Ok(done) => return Some(done),
                Err(RecvTimeoutError::Disconnected) => {
                    return Some(("ghswitch stopped unexpectedly.".into(), true));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            let waited = start.elapsed();
            let window = !asked_again && waiting::open_window(project, self.since).is_some();
            if waited >= patience(PATIENCE) || (window && waited >= patience(WINDOW_PATIENCE)) {
                return None;
            }
        }
    }

    fn news(&self, project: &Path) -> String {
        if waiting::open_window(project, self.since).is_some() {
            format!(
                "Not finished: ghswitch opened a window on the user's screen and is waiting for them to approve or \
                 refuse. Tell the user now, and that only they can answer it. Then call {WAIT} with this project: it \
                 brings the window back to the front and gives you the result."
            )
        } else {
            format!("Still working. Call {WAIT} with this project to get the result.")
        }
    }
}

/// Le richieste su un progetto, una alla volta.
fn serve(project: &Path, jobs: &Receiver<Job>) {
    let mut running: Option<Running> = None;
    for Job { id, name, args } in jobs {
        let mut earlier = None;
        if let Some(r) = &running {
            if name == WAIT {
                if let Some(window) = waiting::open_window(project, r.since) {
                    waiting::bring_to_front(&window);
                }
                match r.wait(project, true) {
                    Some(done) => {
                        running = None;
                        deliver(&id, None, done);
                    }
                    None => deliver(&id, None, (r.news(project), false)),
                }
                continue;
            }
            match r.result.try_recv() {
                Ok(done) => {
                    running = None;
                    earlier = Some(done);
                }
                // Guardare si può sempre; cambiare, dopo.
                Err(_) if TOOLS.iter().any(|t| t.name == name && t.reach == Read) => {
                    deliver(&id, None, outcome(&name, &args));
                    continue;
                }
                Err(_) => {
                    let text = format!(
                        "Another operation on this project comes first. {}",
                        r.news(project)
                    );
                    deliver(&id, None, (text, true));
                    continue;
                }
            }
        } else if name == WAIT {
            deliver(
                &id,
                None,
                ("Nothing is running on this project.".into(), false),
            );
            continue;
        }
        let (tx, result) = channel();
        let since = SystemTime::now();
        std::thread::spawn(move || {
            let _ = tx.send(outcome(&name, &args));
        });
        let r = Running { since, result };
        match r.wait(project, false) {
            Some(done) => deliver(&id, earlier, done),
            None => {
                deliver(&id, earlier, (r.news(project), false));
                running = Some(r);
            }
        }
    }
    // L'agente ha chiuso: un lavoro a metà si finisce comunque.
    if let Some(r) = running {
        let _ = r.result.recv();
    }
}

fn outcome(name: &str, args: &Value) -> Outcome {
    let args = Args(args);
    actor::set_why(args.maybe("why"));
    let (text, failed) = match call(name, &args) {
        Ok(Value::String(text)) => (text, false),
        Ok(value) => (value.to_string(), false),
        Err(e) => (for_agent(&format!("{e:#}")), true),
    };
    note(name, &args, &text, failed);
    actor::set_why(None);
    (text, failed)
}

/// Nel registro quello che un agente ha cambiato. Commit e caricamenti li scrivono gli hook, il backup
/// lo scrive da sé.
fn note(name: &str, args: &Args, text: &str, failed: bool) {
    let changes = TOOLS.iter().any(|t| t.name == name && t.reach != Read);
    if !changes || ["commit", "push", "back_up"].contains(&name) {
        return;
    }
    let Ok(project) = args.project() else { return };
    let what = match (failed, text == SAID_NO) {
        (_, true) => "refused",
        (true, _) => "failed",
        _ => "ok",
    };
    let details = ["repo", "name", "account", "file", "keep", "pattern"];
    let about: Vec<&str> = details.iter().filter_map(|k| args.maybe(k)).collect();
    Entry::new(&Git::new(&project), name, what)
        .about(&about.join(", "))
        .save();
}

/// Un errore com'è utile a un agente: un no dell'utente è un no, e i modi per saltare il controllo
/// sono consigli per l'utente, non per lui.
fn for_agent(error: &str) -> String {
    let refused = [
        prompt::cancelled(),
        scan::actions::cancelled(),
        uploads::refused(),
    ];
    // Prima può esserci «Commit non fatto. Errore: ».
    let said_no = |l: &str| refused.iter().any(|r| l.trim().ends_with(r));
    if error.lines().any(said_no) || error == SAID_NO {
        return SAID_NO.into();
    }
    let kept: Vec<&str> = error
        .lines()
        .filter(|l| !l.contains("--no-verify") && !l.contains(scan::actions::SKIP_VAR))
        .collect();
    kept.join("\n").trim().to_string()
}

const SAID_NO: &str = "The user refused in the ghswitch window: nothing was done. Don't try again and don't work around \
it. Ask the user what they want to do.";

enum Reply {
    Now(Value),
    Later(Job),
}

/// Cosa fare di un messaggio; `None` per le notifiche. `alone`: non è ancora partito nessun lavoro.
fn answer(line: &str, alone: bool) -> Option<Reply> {
    let error = |id: Value, code: i32, message: &str| {
        Some(Reply::Now(
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
        ))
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
            if alone {
                remember_agent(&params["clientInfo"]);
            }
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
            return Some(Reply::Later(Job {
                id,
                name: name.into(),
                args: params["arguments"].clone(),
            }));
        }
        _ => return error(id, -32601, "Method not found"),
    };
    Some(Reply::Now(
        json!({ "jsonrpc": "2.0", "id": id, "result": result }),
    ))
}

/// Il nome dell'agente, da mostrare nelle domande. Lo dice lui: solo testo breve.
fn remember_agent(client: &Value) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let name = client["title"].as_str().or(client["name"].as_str());
    let name: String = name
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    let name = name.trim();
    if !name.is_empty() {
        // SAFETY: è il primo messaggio, i thread dei lavori non sono ancora partiti.
        ONCE.call_once(|| unsafe { std::env::set_var(actor::AGENT_VAR, name) });
    }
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

const WHY: (&str, &str, &str) = (
    "why",
    "string",
    "Why you are doing this, in one sentence the user will understand. Shown to them and kept in the activity log",
);

const TOOLS: [Tool; 27] = [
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
        about: "One project in full: problems found, changed files, branches, conflicts to resolve, and the files \
                that git ignores, which exist only on this computer.",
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
        name: "read_rules",
        title: "Read the rules",
        about: "What can go online from this project, for every AI: files that must never be published, files to ask \
                about, files that are fine, the user's notes, and what will happen on push (whether the repo is public \
                and whether the user must approve). With \"files\", says which rule applies to each one.",
        args: &[
            PROJECT,
            ("files?", "array", "Files to check, relative to the project"),
        ],
        reach: Read,
    },
    Tool {
        name: "activity",
        title: "Activity",
        about: "What was done before, most recent first: commits, uploads, the user's answers and other changes, by \
                every AI (\"agent\") and by the user (null), with the reason given. \"unchecked\" means the checks were \
                skipped, \"unconfirmed\" that the upload may not have arrived. Without a project, all of them.",
        args: &[("project?", "string", "Absolute path of the project folder")],
        reach: Read,
    },
    Tool {
        name: "suggest_rule",
        title: "Suggest a rule",
        about: "Proposes a rule for a project. The user decides in a window. Rules last and apply to every AI: use this \
                for things that will come up again, not for a single file.",
        args: &[
            PROJECT,
            (
                "list",
                "string",
                "\"never\" (never publish), \"ask\" (ask every time it changes) or \"fine\" (no need to ask)",
            ),
            (
                "pattern",
                "string",
                "Like a .gitignore line: *.psd, clients/, /notes.md",
            ),
            WHY,
        ],
        reach: Local,
    },
    Tool {
        name: "back_up",
        title: "Back up",
        about: "Copies the whole project, including files that are not on GitHub, to the place the user chose in the \
                app. Only what changed is copied. You can't choose the place or delete backups.",
        args: &[PROJECT],
        reach: Local,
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
        about: "The repos on GitHub that the accounts can see, and whether each one is already on this computer. \
                \"local\" is null if it isn't; otherwise it has the folder, what exists only there (changed_files, \
                commits_to_push) and how it was recognized: \"linked\" (the folder of this repo), \"same_history\" (the \
                same project, linked elsewhere: see linked_to; has_everything says if the folder already has the \
                latest commit) or \"same_name\" (only the name matches: ask the user). Don't clone a repo that is \
                already here.",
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
                the user is asked in a window.",
        args: &[
            PROJECT,
            ("message", "string", "What changed, in a few words"),
            (
                "files",
                "array",
                "Changed files to include, exactly as listed by project_details",
            ),
            WHY,
        ],
        reach: Local,
    },
    Tool {
        name: "push",
        title: "Push",
        about: "Uploads the commits of the current branch to GitHub with the right account. The user approves in a \
                window: always for a public repo, the first time for a private one, or as their rules say.",
        args: &[PROJECT, WHY],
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
        args: &[
            PROJECT,
            ("repo", "string", "owner/name of the new repo"),
            WHY,
        ],
        reach: Online,
    },
    Tool {
        name: "link_to_repo",
        title: "Link to an existing repo",
        about: "Links a project that has no GitHub repo to one that already exists, when they are the same project \
                (they share commits) or the repo is empty. Files and commits don't change.",
        args: &[
            PROJECT,
            ("repo", "string", "owner/name of the existing repo"),
        ],
        reach: Local,
    },
    Tool {
        name: WAIT,
        title: "Wait for the result",
        about: "Gives the result of an operation that was not finished, for example because it waits for the user in a \
                window. Brings that window back to the front.",
        args: &[PROJECT],
        reach: Read,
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
            let mut all = local::repos(&Settings::load().effective_roots())?;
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
        "activity" => {
            let project = match args.maybe("project") {
                Some(_) => Some(args.project()?),
                None => None,
            };
            return Ok(serde_json::to_value(activity::list(
                project.as_deref(),
                60,
            ))?);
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
            all["ignored"] = json!(ignored(&path));
            all["last_backup"] = json!(backup::Settings::load().done.get(&path));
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
        "read_rules" => return rules_for(&path, args),
        "suggest_rule" => {
            let (list, rule) = (args.text("list")?, args.text("pattern")?);
            if !["never", "ask", "fine"].contains(&list) {
                bail!("\"list\" must be never, ask or fine");
            }
            let why = args.text("why")?;
            let exe = std::env::current_exe()?;
            let rule = ["suggest-rule", list, "--why", why, "--", rule];
            if !commands::launch(&exe, &path, &rule)? {
                bail!(SAID_NO);
            }
            "The user accepted: the rule is in place for every AI.".into()
        }
        "back_up" => {
            let never = std::sync::atomic::AtomicBool::new(false);
            let r = backup::run(&path, &never, &|_, _| {})?;
            let mut text = format!(
                "Backed up: {} files checked, {} copied, to {}.",
                r.files,
                r.copied,
                r.folder.display()
            );
            if !r.failed.is_empty() {
                let some: Vec<&str> = r.failed.iter().take(20).map(String::as_str).collect();
                text.push_str(&format!(
                    " NOT complete, {} files could not be copied: {}",
                    r.failed.len(),
                    some.join("; ")
                ));
            }
            if !r.secrets_out.is_empty() {
                text.push_str(&format!(
                    " {} files with passwords or keys were left out because the place is off this computer: the user \
                     decides about them on the Backup page of the app.",
                    r.secrets_out.len()
                ));
            }
            text
        }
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
            if !uploads::allowed(&Git::new(&path))? {
                bail!(
                    "The rules of this project don't let AIs upload: the user does it in the app."
                );
            }
            let exe = std::env::current_exe()?;
            let target = args.text("repo")?;
            if !commands::launch(&exe, &path, &["owner", "--create", "--", target])? {
                bail!(SAID_NO);
            }
            "Private repo created and linked. Use push to upload the commits.".into()
        }
        "link_to_repo" => {
            if !Git::new(&path).remotes().is_empty() {
                bail!("The project is already linked to a repo.");
            }
            let target = args.text("repo")?;
            if !local::fits(&path, target)? {
                bail!(
                    "This project and {target} share no commits, so push and pull would not work. Ask the user whether \
                     they are really the same project."
                );
            }
            if !commands::launch(&std::env::current_exe()?, &path, &["owner", "--", target])? {
                bail!(SAID_NO);
            }
            "Linked. Use pull to get what is only on GitHub.".into()
        }
        "hide_project" => {
            Settings::load().hide(&path)?;
            "Removed from the list. The folder and the repo are untouched.".into()
        }
        _ => bail!("Unknown tool"),
    };
    Ok(done.trim().into())
}

/// Le regole come le legge un agente, e cosa succederà se carica.
fn rules_for(path: &Path, args: &Args) -> Result<Value> {
    let git = Git::new(path);
    let policy = Policy::load()?;
    let project = policy.of(&git);
    let uploads = match project.rules.uploads {
        Uploads::Auto => policy.everywhere.uploads,
        chosen => chosen,
    };
    let view = api::project(path)?;
    let private = uploads::visibility(&git);
    let known = view
        .repo
        .as_ref()
        .is_some_and(|r| project.open_repos.contains(&r.to_lowercase()));
    let next = match uploads {
        Uploads::Never => "AIs can't upload this project: the user does it.",
        Uploads::Free => {
            "Uploads go through without asking, unless the secrets check finds something."
        }
        Uploads::Ask => "The user approves every upload.",
        Uploads::Auto if private == Some(true) && known => {
            "Uploads to this private repo are already approved."
        }
        Uploads::Auto if private == Some(true) => {
            "The user approves the first upload to this private repo."
        }
        Uploads::Auto => {
            "The user approves every upload, because the repo is public or its visibility is unknown."
        }
    };
    let list =
        |r: &Rules| json!({ "never": r.never, "ask": r.ask, "fine": r.fine, "note": r.note });
    let mut out = json!({
        "repo": view.repo,
        "public": private.map(|p| !p),
        "on_push": next,
        "this_project": list(&project.rules),
        "every_project": list(&policy.everywhere),
        "always_checked": "Secrets, .env files and keys, documents, images and notes for AIs are always asked about, \
                           even without a rule. Changing or removing rules is up to the user, in the app.",
    });
    if let Some(files) = args.0["files"].as_array() {
        let judge = Judge::new(&policy, &git);
        let one = |f: &str| match judge.says(f) {
            Some(Say::Never) => "never",
            Some(Say::Ask) => "ask",
            Some(Say::Fine) => "fine",
            None if rules::classify_path(f, 0).is_some() => "ask",
            None => "no rule",
        };
        let all = files.iter().filter_map(Value::as_str);
        out["files"] = json!(all.map(|f| (f, one(f))).collect::<BTreeMap<_, _>>());
    }
    Ok(out)
}

/// Quello che git ignora, con le cartelle intere in una voce sola: su GitHub non c'è.
fn ignored(path: &Path) -> Vec<String> {
    const MOST: usize = 60;
    let args = ["ls-files", "-z", "-oi", "--exclude-standard", "--directory"];
    let out = Git::new(path).run(&args).unwrap_or_default();
    let mut all: Vec<String> = out
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(str::to_string)
        .collect();
    if all.len() > MOST {
        let more = all.len() - MOST;
        all.truncate(MOST);
        all.push(format!("(and {more} more)"));
    }
    all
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
