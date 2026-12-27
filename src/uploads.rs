//! L'approvazione di quello che un'AI carica: l'utente vede dove va e cosa contiene, e decide. Una
//! persona carica come sempre.

use crate::accounts::AccountStore;
use crate::activity::Entry;
use crate::commands::owner::client_for;
use crate::git::Git;
use crate::lang::{tr, ts};
use crate::policy::{Policy, Uploads};
use crate::prompt::Prompter;
use crate::remote::parse_github_url;
use crate::resolve::{repo_facts, resolve};
use crate::scan::actions::Outcome;
use crate::scan::escape;
use crate::scan::source::{PushRef, commit_exists, is_zero, pushed};
use crate::{actor, work};
use anyhow::Result;

const LISTED: usize = 30;

pub(crate) fn refused() -> &'static str {
    ts!("Caricamento rifiutato: non è partito niente.")
}

/// Chi vede il repo, se GitHub risponde: `Some(true)` privato.
fn is_private(git: &Git, owner: &str, repo: &str) -> Option<bool> {
    let store = AccountStore::load().ok()?;
    let account = match store.owner_of(owner) {
        Some(a) => a.clone(),
        None => resolve(&store, &repo_facts(git), None).account?,
    };
    let info = client_for(&account).ok()?.repo(owner, repo).ok()?;
    Some(info.private)
}

/// I rami che il push elimina (righe dello stdin di `pre-push` con il commit locale a zero).
fn deleted(stdin: &str) -> Vec<String> {
    stdin
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.trim().rsplitn(4, ' ').collect();
            (f.len() == 4 && is_zero(f[2])).then(|| short(f[1]))
        })
        .collect()
}

fn short(name: &str) -> String {
    let name = name.strip_prefix("refs/heads/").unwrap_or(name);
    name.strip_prefix("refs/").unwrap_or(name).to_string()
}

/// Il ramo online ha commit che dopo il push non ci sarebbero più.
fn rewrites(git: &Git, r: &PushRef) -> bool {
    !is_zero(&r.remote_sha)
        && (!commit_exists(git, &r.remote_sha)
            || git
                .run(&["merge-base", "--is-ancestor", &r.remote_sha, &r.local_sha])
                .is_err())
}

/// Il controllo di un push: passa se è di una persona, se le regole lo lasciano andare o se l'utente
/// approva. `stdin` sono le righe di `pre-push`, `refs` quelle che caricano qualcosa.
pub fn review(
    git: &Git,
    url: &str,
    stdin: &str,
    refs: &[PushRef],
    prompter: &dyn Prompter,
) -> Result<Outcome> {
    let Some(agent) = actor::agent() else {
        return Ok(Outcome::Continue);
    };
    let policy = Policy::load()?;
    let project = policy.of(git);
    let uploads = match project.rules.uploads {
        Uploads::Auto => policy.everywhere.uploads,
        chosen => chosen,
    };
    let slug = parse_github_url(url).map(|r| (r.owner, r.repo));
    let place = slug.as_ref().map_or_else(
        || crate::scan::escape(url),
        |(owner, repo)| format!("{owner}/{repo}"),
    );
    if uploads == Uploads::Never {
        let text =
            tr!("Le regole di questo progetto non lasciano caricare le AI: lo fai tu dall'app.");
        Entry::new(git, "answer", "refused").about(&place).save();
        return Ok(Outcome::Abort(text));
    }
    let gone = deleted(stdin);
    let replaced: Vec<String> = refs
        .iter()
        .filter(|r| rewrites(git, r))
        .map(|r| short(&r.remote_ref))
        .collect();
    let private = match (&slug, uploads) {
        (Some((owner, repo)), Uploads::Auto | Uploads::Ask) => is_private(git, owner, repo),
        _ => None,
    };
    let key = place.to_lowercase();
    // Righe che non si capiscono, o qualcosa che non è un commit: si chiede sempre.
    let lines = stdin.lines().filter(|l| !l.trim().is_empty()).count();
    let plain =
        lines == refs.len() + gone.len() && refs.iter().all(|r| commit_exists(git, &r.local_sha));
    let calm = plain && gone.is_empty() && replaced.is_empty();
    let free = match uploads {
        Uploads::Free => true,
        Uploads::Auto => private == Some(true) && project.open_repos.contains(&key),
        _ => false,
    };
    if calm && free {
        return Ok(Outcome::Continue);
    }

    let (commits, files) = pushed(git, refs)?;
    let mut lines = vec![
        ts!("ghswitch · caricamento").to_string(),
        match (commits.len(), files.len()) {
            (0, _) if !gone.is_empty() => tr!("{agent} vuole eliminare un ramo da {place}"),
            (_, 1) => tr!("{agent} vuole caricare 1 file su {place}"),
            (_, n) => tr!("{agent} vuole caricare {n} file su {place}"),
        },
        match private {
            Some(true) => ts!("Il repo è privato.").to_string(),
            Some(false) => ts!("Il repo è pubblico: lo vedono tutti.").to_string(),
            None => ts!("Non so se il repo è pubblico: trattalo come se lo fosse.").to_string(),
        },
    ];
    if let Some(why) = actor::why() {
        lines.push(tr!("Motivo: {}", escape(&why)));
    }
    for b in &gone {
        lines.push(tr!("Elimina il ramo {}", escape(b)));
    }
    for b in &replaced {
        lines.push(tr!(
            "Attenzione: sul ramo {} cancella commit che sono già online",
            escape(b)
        ));
    }
    for c in commits.iter().take(5) {
        let subject = git
            .run(&["log", "-1", "--format=%s", c])
            .unwrap_or_default();
        lines.push(tr!("Commit: {}", escape(subject.trim())));
    }
    if commits.len() > 5 {
        lines.push(tr!("e altri {} commit", commits.len() - 5));
    }
    for (status, path) in files.iter().take(LISTED) {
        let path = escape(path);
        lines.push(match status {
            'A' => tr!("  {path}, nuovo"),
            'D' => tr!("  {path}, eliminato"),
            _ => format!("  {path}"),
        });
    }
    if files.len() > LISTED {
        lines.push(tr!("  e altri {}", files.len() - LISTED));
    }

    let remember = calm && uploads == Uploads::Auto && private == Some(true);
    let mut items = Vec::new();
    if remember {
        items.push(ts!("Carica, e per questo repo non chiedere più").to_string());
        items.push(ts!("Carica solo questa volta").to_string());
    } else if commits.is_empty() && !gone.is_empty() {
        items.push(ts!("Elimina il ramo").to_string());
    } else {
        items.push(ts!("Carica").to_string());
    }
    items.push(ts!("Annulla, non caricare").to_string());

    let names: Vec<String> = files.into_iter().map(|(_, p)| p).collect();
    let note = |outcome: &str| {
        Entry::new(git, "answer", outcome)
            .about(&place)
            .files(&names)
            .save();
    };
    let last = items.len() - 1;
    match prompter.choose(&lines.join("\n"), &items)? {
        None if !prompter.can_ask() => {
            note("no_answer");
            Ok(Outcome::Abort(tr!(
                "ghswitch: un'AI può caricare su {place} solo se approvi tu, e non c'è stata risposta."
            )))
        }
        Some(i) if i < last => {
            note("ok");
            if remember && i == 0 {
                Policy::change(|all| {
                    all.of_mut(git)?.open_repos.insert(key);
                    Ok(())
                })?;
            }
            Ok(Outcome::Continue)
        }
        _ => {
            note("refused");
            Ok(Outcome::Abort(refused().to_string()))
        }
    }
}

/// Nel registro: un caricamento che sta per partire.
pub fn note(git: &Git, url: &str, refs: &[PushRef]) {
    let place =
        parse_github_url(url).map_or_else(|| escape(url), |r| format!("{}/{}", r.owner, r.repo));
    let files = pushed(git, refs).map(|(_, f)| f).unwrap_or_default();
    let mut names: Vec<String> = files.into_iter().map(|(_, p)| p).collect();
    for r in refs {
        Entry::new(git, "push", "ok")
            .about(&place)
            .files(&std::mem::take(&mut names))
            .commit(&r.local_sha)
            .save();
    }
}

/// Un'AI può creare un repo per questo progetto?
pub fn allowed(git: &Git) -> Result<bool> {
    let policy = Policy::load()?;
    let own = policy.of(git).rules.uploads;
    let uploads = if own == Uploads::Auto {
        policy.everywhere.uploads
    } else {
        own
    };
    Ok(uploads != Uploads::Never)
}

/// Il repo a cui è collegato un progetto, per dire a un'AI cosa succederà.
pub fn visibility(git: &Git) -> Option<bool> {
    let name = work::main_remote(git)?;
    let (_, url) = git.remotes().into_iter().find(|(n, _)| *n == name)?;
    let r = parse_github_url(&url)?;
    is_private(git, &r.owner, &r.repo)
}
