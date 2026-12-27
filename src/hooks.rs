//! Hook globali: script di passaggio in `core.hooksPath` e `ghswitch hook <nome>`.
//!
//! Un `core.hooksPath` globale spegne tutti gli hook di `.git/hooks`. Per non rompere i repo, la
//! cartella di ghswitch ha uno script per **ogni** hook che git conosce:
//! - per gli hook che ghswitch non tratta lo script è solo `sh`: esegue l'hook del repo, se c'è;
//! - per quelli in `GHSWITCH_HOOKS` e `LFS_HOOKS` lancia `ghswitch hook <nome>`, che fa il lavoro
//!   di ghswitch, poi l'hook del repo, poi `git lfs <nome>` se il repo usa LFS.
//!
//! L'hook del repo si cerca in `$(git rev-parse --git-common-dir)/hooks/<nome>`: nei worktree
//! collegati `.git/hooks` è sbagliato, e `--git-path hooks` restituirebbe la cartella globale.

use crate::accounts::{Account, AccountStore};
use crate::activity::Entry;
use crate::git::Git;
use crate::lang::{self, tr, ts};
use crate::prompt::Prompter;
use crate::resolve::{
    Reason, Resolution, ask_account, repo_facts, resolve, set_repo_account, set_repo_identity,
};
use crate::scan::actions::{self, Outcome, Stage};
use crate::scan::source::parse_pre_push_stdin;
use crate::{actor, gitconfig, paths, signatures, uploads};
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Inizio del messaggio con cui il controllo prima del commit dice di aver corretto la firma: basta
/// ripetere il commit.
pub fn identity_fixed() -> &'static str {
    ts!("Identità corretta in")
}

/// Ogni hook che git conosce (`git help hooks`).
pub const ALL_HOOKS: &[&str] = &[
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "pre-push",
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "reference-transaction",
    "push-to-checkout",
    "pre-auto-gc",
    "post-rewrite",
    "sendemail-validate",
    "fsmonitor-watchman",
    "p4-changelist",
    "p4-prepare-changelist",
    "p4-post-changelist",
    "p4-pre-submit",
    "post-index-change",
];

/// Hook in cui ghswitch fa un lavoro suo. `pre-merge-commit`: un merge senza conflitti non passa dal
/// `pre-commit`, quindi anche lì si controlla l'identità. `commit-msg`: toglie le firme AI.
pub const GHSWITCH_HOOKS: &[&str] = &["pre-commit", "pre-merge-commit", "commit-msg", "pre-push"];

/// Hook che Git LFS installa (`git lfs install`).
pub const LFS_HOOKS: &[&str] = &["pre-push", "post-checkout", "post-commit", "post-merge"];

/// Hook a cui git scrive sullo stdin.
const STDIN_HOOKS: &[&str] = &[
    "pre-push",
    "pre-receive",
    "post-receive",
    "reference-transaction",
    "post-rewrite",
    "proc-receive",
];

/// La frase degli hook di Git LFS quando `git-lfs` manca.
const LFS_MISSING: &str =
    "This repository is configured for Git LFS but 'git-lfs' was not found on your path.";

/// Se git scrive sullo stdin dell'hook `name` (solo per questi `ghswitch hook` legge lo stdin).
pub fn receives_stdin(name: &str) -> bool {
    STDIN_HOOKS.contains(&name)
}

/// Se lo script di `name` lancia `ghswitch hook` (gli altri sono solo `sh`).
fn handled(name: &str) -> bool {
    GHSWITCH_HOOKS.contains(&name) || LFS_HOOKS.contains(&name)
}

/// `s` tra apici singoli per `sh` (`'` diventa `'\''`).
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Il percorso come lo vuole `sh` (Git for Windows accetta `C:/...`).
pub fn sh_path(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s
    }
}

/// Passaggio semplice: esegue l'hook del repo se c'è ed è eseguibile (e non è questo stesso script).
/// Per `push-to-checkout` l'assenza dell'hook non equivale a "ok": git farebbe l'aggiornamento del
/// working tree da sé, quindi lo script lo rifà come git (stessi controlli e `read-tree`).
fn passthrough(name: &str) -> String {
    let mut out = format!(
        "d=$(git rev-parse --git-common-dir 2>/dev/null) || exit 0\n\
         h=\"$d/hooks/{name}\"\n\
         if [ -f \"$h\" ] && [ -x \"$h\" ] && ! [ \"$h\" -ef \"$0\" ]; then\n\
         \texec \"$h\" \"$@\"\n\
         fi\n"
    );
    if name == "push-to-checkout" {
        out.push_str(
            "# Nessun hook nel repo: quello che git fa da sé con receive.denyCurrentBranch=updateInstead.\n\
             if git rev-parse -q --verify HEAD >/dev/null; then base=HEAD; else base=$(git hash-object -t tree /dev/null); fi\n\
             git update-index -q --ignore-submodules --refresh\n\
             if ! git diff-files --quiet --ignore-submodules --; then\n\
             \techo \"Working directory has unstaged changes\" >&2\n\
             \texit 1\n\
             fi\n\
             if ! git diff-index --quiet --cached --ignore-submodules \"$base\" --; then\n\
             \techo \"Working directory has staged changes\" >&2\n\
             \texit 1\n\
             fi\n\
             exec git read-tree -u -m \"$base\" \"$1\"\n",
        );
    } else {
        out.push_str("exit 0\n");
    }
    out
}

/// Lo script `#!/bin/sh` per l'hook `name` (lo esegue anche Git for Windows).
pub fn render_shim(name: &str, bin: &Path) -> String {
    let mut out = String::from("#!/bin/sh\n");
    out.push_str(&tr!(
        "# ghswitch: script di passaggio per l'hook \"{name}\". Lo riscrive `ghswitch setup`: non modificarlo.\n\
         # Esegue l'hook del repo ($(git rev-parse --git-common-dir)/hooks/{name}) con gli stessi argomenti.\n"
    ));
    if handled(name) {
        let bin = sh_quote(&sh_path(bin));
        out.push_str(&format!(
            "bin={bin}\n\
             if [ -f \"$bin\" ] && [ -x \"$bin\" ]; then\n\
             \texec \"$bin\" hook {name} \"$@\"\n\
             fi\n"
        ));
        let missing = ts!("ghswitch non trovato in $bin: controllo saltato");
        out.push_str(&format!("echo \"{missing}\" >&2\n"));
        if LFS_HOOKS.contains(&name) {
            out.push_str(&lfs_fallback(name));
            return out;
        }
    }
    out.push_str(&passthrough(name));
    out
}

/// Senza binario, per gli hook di LFS: hook del repo e poi `git lfs <nome>`, come farebbe
/// `ghswitch hook` (un push di file LFS senza i loro oggetti non deve passare in silenzio).
/// Per `pre-push` lo stdin si salva una volta e va a entrambi.
fn lfs_fallback(name: &str) -> String {
    let mut out = format!(
        "d=$(git rev-parse --git-common-dir 2>/dev/null) || exit 0\n\
         h=\"$d/hooks/{name}\"\n"
    );
    let redirect = if receives_stdin(name) {
        out.push_str(
            "in=$(mktemp \"${TMPDIR:-/tmp}/ghswitch.XXXXXX\") || exit 1\n\
             trap 'rm -f \"$in\"' EXIT\n\
             cat > \"$in\"\n",
        );
        " <\"$in\""
    } else {
        ""
    };
    let code = if name == "pre-push" { 2 } else { 0 };
    out.push_str(&format!(
        "if [ -f \"$h\" ] && [ -x \"$h\" ] && ! [ \"$h\" -ef \"$0\" ]; then\n\
         \t\"$h\" \"$@\"{redirect} || exit $?\n\
         fi\n\
         top=$(git rev-parse --show-toplevel 2>/dev/null)\n\
         attr=\n\
         if [ -n \"$top\" ] && grep -qs 'filter=lfs' \"$top/.gitattributes\"; then attr=1; fi\n\
         if [ -n \"$attr\" ] || [ -d \"$d/lfs\" ]; then\n\
         \tif command -v git-lfs >/dev/null 2>&1 || [ -x \"$(git --exec-path)/git-lfs\" ]; then\n\
         \t\tgit lfs {name} \"$@\"{redirect} || exit $?\n\
         \telif [ -n \"$attr\" ]; then\n\
         \t\tprintf '\\n%s\\n\\n' \"{LFS_MISSING}\" >&2\n\
         \t\texit {code}\n\
         \tfi\n\
         fi\n\
         exit 0\n"
    ));
    out
}

/// Scrive tutti gli script in `paths::hooks_dir()` (permessi 755 su Unix). Va chiamata prima di
/// scrivere `core.hooksPath`: una cartella vuota spegnerebbe gli hook di tutti i repo.
pub fn install_shims() -> Result<()> {
    let dir = paths::hooks_dir();
    std::fs::create_dir_all(&dir).with_context(|| tr!("Impossibile creare {}", dir.display()))?;
    let bin = gitconfig::bin_path();
    for name in ALL_HOOKS {
        let path = dir.join(name);
        let text = render_shim(name, &bin);
        // Uno script già giusto non si riscrive (es. dopo `git lfs install` invece sì).
        if std::fs::read_to_string(&path).is_ok_and(|t| t == text) && is_executable(&path) {
            continue;
        }
        let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
        let result = std::fs::write(&tmp, text)
            .and_then(|()| set_executable(&tmp))
            .and_then(|()| std::fs::rename(&tmp, &path));
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(e).with_context(|| tr!("Impossibile scrivere {}", path.display()));
        }
    }
    Ok(())
}

/// Gli script di `hooks_dir` che mancano, non sono eseguibili o sono diversi da `render_shim`
/// (di solito li ha sovrascritti `git lfs install`).
pub fn stale_shims() -> Vec<&'static str> {
    let dir = paths::hooks_dir();
    let bin = gitconfig::bin_path();
    ALL_HOOKS
        .iter()
        .copied()
        .filter(|name| {
            let path = dir.join(name);
            !(std::fs::read_to_string(&path)
                .is_ok_and(|t| lang::matching(|| render_shim(name, &bin), |s| s == t).is_some())
                && is_executable(&path))
        })
        .collect()
}

#[cfg(unix)]
fn set_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn set_executable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

// ---------------------------------------------------------------- ghswitch hook <nome>

/// Esito del lavoro di ghswitch in un hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Continue,
    /// L'hook esce con 1 (il messaggio è già su stderr).
    Block,
}

/// Quello che git ha passato all'hook.
pub struct HookCall<'a> {
    pub name: &'a str,
    pub args: &'a [String],
    /// Lo stdin dell'hook, letto per intero; vuoto per gli hook che non ricevono stdin.
    pub stdin: &'a [u8],
    /// La cartella in cui git ha lanciato l'hook.
    pub git: Git,
}

/// `ghswitch hook <name> [args…]`: lavoro di ghswitch, poi hook del repo, poi Git LFS. Restituisce
/// il codice d'uscita dell'hook. Per gli hook che non ricevono stdin, lo stdin del processo passa
/// così com'è agli hook lanciati (`stdin` va lasciato vuoto).
pub fn run_hook(
    name: &str,
    args: &[String],
    stdin: Vec<u8>,
    prompter: &dyn Prompter,
) -> Result<i32> {
    if !ALL_HOOKS.contains(&name) {
        bail!("{}", tr!("hook sconosciuto: {name}"));
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let call = HookCall {
        name,
        args,
        stdin: &stdin,
        git: Git::new(&cwd),
    };

    if ghswitch_work(&call, prompter)? == Verdict::Block {
        return Ok(1);
    }
    // Chiamato da un `core.hooksPath` locale (`ghswitch hooks install`): gli altri hook li esegue
    // già quella cartella, e quelli di `.git/hooks` git non li eseguirebbe.
    if git_uses_our_hooks(&call.git, &cwd) {
        let code = run_repo_hook(&call)?;
        if code != 0 {
            return Ok(code);
        }
    }
    if name == "pre-commit" {
        mark_checked(&call.git);
    }
    if !git_uses_our_hooks(&call.git, &cwd) {
        return Ok(0);
    }
    if LFS_HOOKS.contains(&name) {
        return run_lfs(&call);
    }
    Ok(0)
}

/// Il lavoro di ghswitch, un ramo per hook.
fn ghswitch_work(call: &HookCall, prompter: &dyn Prompter) -> Result<Verdict> {
    match call.name {
        "pre-commit" => pre_commit(call, prompter),
        "pre-merge-commit" => check_identity(&call.git, prompter),
        "commit-msg" => {
            clean_message(call);
            Ok(Verdict::Continue)
        }
        "pre-push" => pre_push(call, prompter),
        "post-commit" => {
            note_commit(&call.git);
            Ok(Verdict::Continue)
        }
        _ => Ok(Verdict::Continue),
    }
}

/// `commit-msg`: toglie dal messaggio le firme degli assistenti AI, se lo si è scelto. Se il file non
/// si legge o non si scrive il commit va avanti com'è: non è un motivo per fermarlo.
fn clean_message(call: &HookCall) {
    let Some(file) = call.args.first().filter(|_| signatures::removing()) else {
        return;
    };
    let result = std::fs::read(file).and_then(|text| match signatures::strip(&text) {
        Some(clean) => std::fs::write(file, clean),
        None => Ok(()),
    });
    if let Err(e) = result {
        eprintln!(
            "{}",
            tr!("ghswitch: non riesco a togliere le firme AI dal messaggio: {e}")
        );
    }
}

/// `pre-commit`: identità, poi controllo del contenuto staged.
fn pre_commit(call: &HookCall, prompter: &dyn Prompter) -> Result<Verdict> {
    if check_identity(&call.git, prompter)? == Verdict::Block {
        return Ok(Verdict::Block);
    }
    scan_staged(call, prompter)
}

/// Il segno lasciato da un `pre-commit` andato bene, hook del repo compreso: dentro c'è l'albero
/// controllato. `post-commit` gira sempre, anche con `--no-verify`.
fn checked_file(git: &Git) -> PathBuf {
    let id = crate::scan::rules::fingerprint(&crate::policy::home_of(git).to_string_lossy());
    paths::config_dir().join("checked").join(&id[..16])
}

fn mark_checked(git: &Git) {
    let Ok(tree) = git.run(&["write-tree"]) else {
        return;
    };
    let file = checked_file(git);
    let _ = std::fs::create_dir_all(paths::config_dir().join("checked"));
    let _ = std::fs::write(file, tree.trim());
}

/// `post-commit`: il commit nel registro. Non fallisce mai: il commit è già fatto.
fn note_commit(git: &Git) {
    let marked = std::fs::read_to_string(checked_file(git)).unwrap_or_default();
    let _ = std::fs::remove_file(checked_file(git));
    let tree = git.run(&["rev-parse", "HEAD^{tree}"]).unwrap_or_default();
    let checked = !marked.is_empty() && marked == tree.trim();
    // Rebase, cherry-pick e revert non passano dal `pre-commit`: non è un controllo saltato.
    let action = git
        .run(&["log", "-g", "-1", "--format=%gs"])
        .unwrap_or_default();
    let outcome = if checked || !action.starts_with("commit") {
        "ok"
    } else {
        "unchecked"
    };
    let args = [
        "diff-tree",
        "-r",
        "--root",
        "--no-commit-id",
        "--name-only",
        "-z",
        "HEAD",
    ];
    let files: Vec<String> = git
        .run(&args)
        .unwrap_or_default()
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(String::from)
        .collect();
    Entry::new(git, "commit", outcome)
        .about(&git.run(&["log", "-1", "--format=%s"]).unwrap_or_default())
        .files(&files)
        .commit(&git.run(&["rev-parse", "HEAD"]).unwrap_or_default())
        .save();
}

/// Controllo segreti sull'indice, con le domande (`scan::actions`).
fn scan_staged(call: &HookCall, prompter: &dyn Prompter) -> Result<Verdict> {
    verdict(actions::review(&call.git, Stage::Commit, prompter)?)
}

/// `pre-push`: controllo segreti dei commit da caricare (righe dello stdin).
fn pre_push(call: &HookCall, prompter: &dyn Prompter) -> Result<Verdict> {
    let stdin = String::from_utf8_lossy(call.stdin);
    let mut refs = parse_pre_push_stdin(&stdin);
    if actor::agent().is_some() {
        // Quello che sta su un altro remote non è già visibile su questo: si controlla e si mostra.
        let to = call.args.first().cloned().unwrap_or_default();
        let known = call.git.remotes().iter().any(|(name, _)| *name == to);
        for r in &mut refs {
            r.remote = Some(if known { to.clone() } else { String::new() });
        }
    }
    let nothing = stdin.trim().is_empty() || (refs.is_empty() && actor::agent().is_none());
    if nothing {
        return Ok(Verdict::Continue);
    }
    if !refs.is_empty() {
        let scan = verdict(actions::review(
            &call.git,
            Stage::Push(refs.clone()),
            prompter,
        )?)?;
        if scan == Verdict::Block {
            return Ok(scan);
        }
    }
    let url = call.args.get(1).map_or("", String::as_str);
    let approved = verdict(uploads::review(&call.git, url, &stdin, &refs, prompter)?)?;
    if approved == Verdict::Continue {
        uploads::note(&call.git, url, &refs);
    }
    Ok(approved)
}

fn verdict(outcome: Outcome) -> Result<Verdict> {
    match outcome {
        Outcome::Continue => Ok(Verdict::Continue),
        Outcome::Abort(message) | Outcome::Rerun(message) => {
            eprintln!("{message}");
            Ok(Verdict::Block)
        }
    }
}

// ---------------------------------------------------------------- identità

/// Email di una riga `Nome <email> data fuso` di `git var GIT_AUTHOR_IDENT`.
fn ident_email(ident: &str) -> Option<String> {
    let start = ident.rfind('<')? + 1;
    let end = start + ident[start..].find('>')?;
    Some(ident[start..end].to_string())
}

/// L'email d'autore che git ricava dalla sola config, ignorando `GIT_AUTHOR_*` e `git -c`.
pub(crate) fn config_author_email(git: &Git) -> Option<String> {
    let git = [
        "GIT_AUTHOR_NAME",
        "GIT_AUTHOR_EMAIL",
        "GIT_AUTHOR_DATE",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ]
    .into_iter()
    .fold(git.clone(), Git::without_env);
    git.run(&["var", "GIT_AUTHOR_IDENT"])
        .ok()
        .and_then(|out| ident_email(out.trim_end()))
}

pub(crate) fn same_email(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Repo senza remote GitHub con un'identità locale scelta apposta (es. GitLab di lavoro): resta sua,
/// l'identità non si controlla né si corregge (vale per il `pre-commit` e per `doctor`).
pub(crate) fn identity_left_alone(git: &Git, resolution: &Resolution) -> bool {
    matches!(resolution.reason, Reason::Default | Reason::NoDefault)
        && git
            .config_get_local("user.email")
            .is_some_and(|e| !e.trim().is_empty())
}

/// L'account la cui email deve essere quella dei commit del repo; `None` se non c'è un account o se
/// l'identità del repo si lascia com'è. Stessa regola del `pre-commit` (la usa anche `doctor`).
pub(crate) fn enforced_account<'a>(git: &Git, resolution: &'a Resolution) -> Option<&'a Account> {
    if identity_left_alone(git, resolution) {
        return None;
    }
    resolution.account.as_ref()
}

/// Garanzia d'identità (spec, «Coerenza tra commit e push»). Il `pre-commit` gira con l'autore già
/// fissato: correggere la config vale dal commit successivo,
/// quindi un'identità sbagliata ferma il commit dopo averla corretta.
fn check_identity(git: &Git, prompter: &dyn Prompter) -> Result<Verdict> {
    let store = AccountStore::load()?;
    if store.accounts.is_empty() {
        return Ok(Verdict::Continue);
    }
    let from_config = config_author_email(git);
    // Dentro il `pre-commit` git imposta sempre GIT_AUTHOR_EMAIL con l'autore deciso. Se è diverso
    // da quello della config, l'autore è stato scelto a mano (--author, GIT_AUTHOR_*, -c, --amend).
    let from_git = std::env::var("GIT_AUTHOR_EMAIL").ok();
    let resolution = resolve(&store, &repo_facts(git), None);
    // Una sola regola (la stessa di `status` e `doctor`): l'account da far rispettare, se c'è.
    let enforced = enforced_account(git, &resolution).cloned();
    if enforced.is_none() && identity_left_alone(git, &resolution) {
        return Ok(Verdict::Continue);
    }

    if let Some(author) = &from_git
        && !from_config
            .as_deref()
            .is_some_and(|c| same_email(c, author))
    {
        if let Some(a) = &enforced
            && !same_email(&a.commit_email, author)
        {
            eprintln!(
                "{}",
                tr!(
                    "ghswitch: l'autore di questo commit è <{author}>, scelto a mano: lo lascio così. \
                 L'account di questo progetto è {} ({}).",
                    a.name,
                    a.commit_email
                )
            );
        }
        return Ok(Verdict::Continue);
    }

    let (account, asked) = match (enforced, resolution.reason) {
        (Some(a), _) => (a, false),
        (None, Reason::UnknownOwner(owner)) => match ask_account(&store, &owner, prompter)? {
            Some(a) => (a, true),
            None => {
                eprintln!(
                    "{}",
                    tr!(
                        "Nessun account per {owner}: {}",
                        paths::advice(
                            ts!("apri ghswitch e assegnalo da Progetti"),
                            ts!("lancia `ghswitch use` in questo progetto")
                        )
                    )
                );
                return Ok(Verdict::Block);
            }
        },
        (None, _) => {
            eprintln!(
                "{}",
                tr!(
                    "Nessun account predefinito e nessun remote GitHub: {}, poi rilancia il commit.",
                    paths::advice(
                        ts!("apri ghswitch e scegli l'account da Progetti"),
                        ts!(
                            "scegli l'account con `ghswitch default <nome>` (o `ghswitch use` in questo progetto)"
                        )
                    )
                )
            );
            return Ok(Verdict::Block);
        }
    };
    let effective = from_git.or(from_config);
    // Solo una risposta dell'utente fissa l'account sul repo (`ghswitch.account`); una correzione
    // automatica scrive solo nome ed email, così la regola resta automatica (es. se cambia il remote).
    if asked {
        set_repo_account(git, &account)?;
    }
    if effective
        .as_deref()
        .is_some_and(|e| same_email(e, &account.commit_email))
    {
        return Ok(Verdict::Continue);
    }
    fix_identity(git, &account)
}

fn fix_identity(git: &Git, account: &Account) -> Result<Verdict> {
    set_repo_identity(git, account)?;
    eprintln!(
        "{}",
        tr!(
            "{} {} ({}): rilancia il commit.",
            identity_fixed(),
            account.name,
            account.commit_email
        )
    );
    Ok(Verdict::Block)
}

// ---------------------------------------------------------------- hook del repo e LFS

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Se git sta eseguendo gli hook dalla cartella di ghswitch (o nessun `core.hooksPath`, es. lancio a mano).
fn git_uses_our_hooks(git: &Git, cwd: &Path) -> bool {
    let Ok(out) = git.run(&["config", "--type=path", "--get", "core.hooksPath"]) else {
        return true;
    };
    let value = out.trim_end_matches(['\n', '\r']);
    if value.is_empty() {
        return true;
    }
    same_path(&cwd.join(value), &paths::hooks_dir())
}

/// Lancia `cmd` passando lo stdin dell'hook (o quello del processo, per gli hook senza stdin).
fn run_child(mut cmd: Command, call: &HookCall) -> std::io::Result<i32> {
    let feed = receives_stdin(call.name);
    cmd.stdin(if feed {
        Stdio::piped()
    } else {
        Stdio::inherit()
    });
    let mut child = cmd.spawn()?;
    let writer = child.stdin.take().map(|mut pipe| {
        let data = call.stdin.to_vec();
        // Un hook può non leggere lo stdin: la pipe chiusa non è un errore.
        std::thread::spawn(move || {
            let _ = pipe.write_all(&data);
        })
    });
    let status = child.wait()?;
    if let Some(w) = writer {
        let _ = w.join();
    }
    Ok(status.code().unwrap_or(1))
}

/// Esegue `<common-dir>/hooks/<nome>` se c'è ed è eseguibile; 0 altrimenti.
fn run_repo_hook(call: &HookCall) -> Result<i32> {
    let Ok(common) = call.git.common_dir() else {
        return Ok(0);
    };
    let hook = common.join("hooks").join(call.name);
    if !is_executable(&hook) || same_path(hook.parent().unwrap_or(&hook), &paths::hooks_dir()) {
        return Ok(0);
    }
    let via_sh = || {
        let mut c = Command::new(if cfg!(windows) { "sh" } else { "/bin/sh" });
        c.arg(&hook).args(call.args);
        c
    };
    let result = if cfg!(windows) {
        run_child(via_sh(), call)
    } else {
        let mut direct = Command::new(&hook);
        direct.args(call.args);
        match run_child(direct, call) {
            // Script senza `#!`: git lo esegue con sh, e così si fa qui.
            Err(e) if is_enoexec(&e) => run_child(via_sh(), call),
            other => other,
        }
    };
    result.with_context(|| tr!("Impossibile eseguire {}", hook.display()))
}

/// `ENOEXEC` (8 su Linux e macOS): il file non ha un formato eseguibile (es. manca lo shebang).
fn is_enoexec(e: &std::io::Error) -> bool {
    cfg!(unix) && e.raw_os_error() == Some(8)
}

/// Il `.gitattributes` della radice del repo usa il filtro `lfs`.
pub(crate) fn attributes_use_lfs(git: &Git) -> bool {
    git.toplevel()
        .ok()
        .and_then(|top| std::fs::read_to_string(top.join(".gitattributes")).ok())
        .is_some_and(|text| text.contains("filter=lfs"))
}

/// La cartella `lfs` nella git-dir comune (oggetti LFS già scaricati o da caricare).
fn lfs_dir_exists(git: &Git) -> bool {
    git.run(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .is_ok_and(|d| {
            Path::new(d.trim_end_matches(['\n', '\r']))
                .join("lfs")
                .is_dir()
        })
}

/// `git-lfs` nel PATH o nella exec-path di git.
pub(crate) fn git_lfs_available(git: &Git) -> bool {
    let exe = if cfg!(windows) {
        "git-lfs.exe"
    } else {
        "git-lfs"
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Ok(exec) = git.run(&["--exec-path"]) {
        dirs.push(PathBuf::from(exec.trim_end_matches(['\n', '\r'])));
    }
    dirs.iter().any(|d| is_executable(&d.join(exe)))
}

/// `git lfs <nome> args…`, come gli hook installati da Git LFS, se il repo usa LFS: `.gitattributes`
/// con `filter=lfs` oppure la cartella `<git-dir>/lfs`. Il filtro `filter.lfs.*` nella config globale
/// da solo non conta (`git lfs install` lo mette per tutti i repo). Stessa regola nel ripiego in sh.
fn run_lfs(call: &HookCall) -> Result<i32> {
    let by_attributes = attributes_use_lfs(&call.git);
    if !by_attributes && !lfs_dir_exists(&call.git) {
        return Ok(0);
    }
    if !git_lfs_available(&call.git) {
        // Solo la cartella `lfs` (es. LFS tolto dal repo, oggetti rimasti): non si blocca niente;
        // il push si ferma solo se `.gitattributes` dice che servono i file LFS.
        if !by_attributes {
            return Ok(0);
        }
        eprintln!("\n{LFS_MISSING}\n");
        return Ok(if call.name == "pre-push" { 2 } else { 0 });
    }
    let mut cmd = Command::new("git");
    cmd.arg("lfs").arg(call.name).args(call.args);
    run_child(cmd, call).with_context(|| tr!("Impossibile eseguire git lfs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_consistent() {
        for h in GHSWITCH_HOOKS.iter().chain(LFS_HOOKS).chain(STDIN_HOOKS) {
            assert!(ALL_HOOKS.contains(h), "{h}");
        }
        assert_eq!(ALL_HOOKS.len(), 28);
    }

    #[test]
    fn sh_quote_escapes_single_quotes() {
        assert_eq!(sh_quote("/a b/c"), "'/a b/c'");
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn unhandled_shim_never_calls_ghswitch() {
        let s = render_shim("post-rewrite", Path::new("/usr/local/bin/ghswitch"));
        assert!(s.starts_with("#!/bin/sh\n"));
        assert!(!s.contains("/usr/local/bin/ghswitch"));
        assert!(s.contains("d=$(git rev-parse --git-common-dir 2>/dev/null) || exit 0"));
        assert!(s.contains("exec \"$h\" \"$@\""));
        assert!(s.ends_with("exit 0\n"));
    }

    #[test]
    fn handled_shim_calls_ghswitch_then_falls_back() {
        let s = render_shim("pre-commit", Path::new("/opt/x y/ghswitch"));
        assert!(s.contains("bin='/opt/x y/ghswitch'\n"));
        assert!(s.contains("exec \"$bin\" hook pre-commit \"$@\""));
        assert!(s.contains("ghswitch non trovato in $bin: controllo saltato"));
        let fallback = s.find("exec \"$h\"").unwrap();
        assert!(fallback > s.find("exec \"$bin\"").unwrap());
        for name in LFS_HOOKS {
            assert!(render_shim(name, Path::new("/b")).contains(&format!("hook {name}")));
        }
    }

    #[test]
    fn push_to_checkout_shim_does_the_default_update() {
        let s = render_shim("push-to-checkout", Path::new("/b"));
        assert!(s.contains("exec git read-tree -u -m \"$base\" \"$1\""));
        assert!(!s.ends_with("exit 0\n"));
    }

    #[cfg(unix)]
    #[test]
    fn every_shim_is_valid_sh() {
        for name in ALL_HOOKS {
            let text = render_shim(name, Path::new("/x y/it's/ghswitch"));
            let out = Command::new("sh")
                .arg("-n")
                .arg("-c")
                .arg(&text)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name}: {}\n{text}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn lfs_hooks_fall_back_to_git_lfs_without_the_binary() {
        let s = render_shim("pre-push", Path::new("/b"));
        let fallback = &s[s.find("controllo saltato").unwrap()..];
        assert!(fallback.contains("cat > \"$in\""));
        assert!(fallback.contains("\"$h\" \"$@\" <\"$in\" || exit $?"));
        assert!(fallback.contains("git lfs pre-push \"$@\" <\"$in\" || exit $?"));
        assert!(fallback.contains("exit 2"));
        let s = render_shim("post-commit", Path::new("/b"));
        assert!(s.contains("git lfs post-commit \"$@\" || exit $?"));
        assert!(!s.contains("mktemp"));
        assert!(!render_shim("pre-commit", Path::new("/b")).contains("git lfs"));
    }

    #[test]
    fn stdin_hooks() {
        assert!(receives_stdin("pre-push"));
        assert!(receives_stdin("post-rewrite"));
        assert!(!receives_stdin("pre-commit"));
        assert!(!receives_stdin("post-checkout"));
    }

    #[test]
    fn ident_email_parses_git_var_output() {
        assert_eq!(
            ident_email("Nome Cognome <a@b.it> 1797879483 +0100").as_deref(),
            Some("a@b.it")
        );
        assert_eq!(ident_email("x <> 1 +0000").as_deref(), Some(""));
        assert_eq!(ident_email("nessuna email"), None);
    }
}
