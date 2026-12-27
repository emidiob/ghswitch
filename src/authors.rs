//! Corregge nome ed email nei commit già fatti: di norma solo in quelli non ancora caricati, e in
//! quelli online soltanto se lo si chiede (`fix_online`).
//!
//! Cambiano soltanto l'autore e chi ha registrato il commit: file, messaggi, date e unioni restano
//! uguali. I vecchi commit restano nel reflog.

use crate::accounts::{Account, AccountStore};
use crate::git::Git;
use crate::hooks::same_email;
use crate::lang::{tr, ts};
use crate::remote::parse_github_url;
use crate::resolve::identity_for;
use crate::{signatures, work};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct OldEmail {
    pub email: String,
    /// Il nome scritto nel commit più recente con questa email.
    pub name: String,
    pub count: usize,
    /// È di un account di ghswitch, o un'altra forma dell'email privata di quest'account.
    pub mine: bool,
}

#[derive(Serialize, Debug, Default)]
pub struct OldEmails {
    /// L'email giusta per questo progetto.
    pub expected: String,
    /// Le altre email, nei commit che si possono ancora correggere.
    pub emails: Vec<OldEmail>,
    /// Commit con un'altra email che sono già su GitHub.
    pub published: usize,
    /// Commit firmati anche da un assistente AI, tra quelli che si possono ancora correggere.
    pub signed: usize,
    /// Commit firmati anche da un assistente AI che sono già su GitHub.
    pub published_signed: usize,
}

/// Cosa correggere.
#[derive(Default, Clone, Copy)]
pub struct Change<'a> {
    pub emails: &'a [String],
    /// Togliere le firme degli assistenti AI dai messaggi.
    pub signatures: bool,
}

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Fixed {
    pub commits: usize,
    /// Etichette che indicano ancora i commit di prima.
    pub tags: usize,
}

pub(crate) struct Raw {
    pub sha: String,
    pub body: Vec<u8>,
}

/// `(nome, email)` di una riga `author`/`committer`.
fn ident(line: &[u8]) -> Option<(String, String)> {
    let (open, close) = email_span(line)?;
    let start = line.iter().position(|b| *b == b' ')? + 1;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    Some((
        text(&line[start.min(open)..open]),
        text(&line[open + 1..close]),
    ))
}

fn email_span(line: &[u8]) -> Option<(usize, usize)> {
    let close = line.iter().rposition(|b| *b == b'>')?;
    let open = line[..close].iter().rposition(|b| *b == b'<')?;
    Some((open, close))
}

/// Le righe d'intestazione (ognuna con le sue continuazioni) e il resto, dalla riga vuota in poi.
pub(crate) fn split(body: &[u8]) -> (Vec<&[u8]>, &[u8]) {
    let mut headers: Vec<&[u8]> = Vec::new();
    let (mut start, mut pos) = (0, 0);
    while pos < body.len() {
        let end = body[pos..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(body.len(), |i| pos + i + 1);
        let line = &body[pos..end];
        if pos > start && !line.starts_with(b" ") {
            headers.push(&body[start..pos]);
            start = pos;
        }
        if line == b"\n" {
            return (headers, &body[pos..]);
        }
        pos = end;
    }
    if start < body.len() {
        headers.push(&body[start..]);
    }
    (headers, &[])
}

/// Il commit da cui parte una riga `parent`.
fn parent(header: &[u8]) -> Option<String> {
    header
        .strip_prefix(b"parent ")
        .map(|s| String::from_utf8_lossy(s).trim().to_string())
}

pub(crate) fn parents_of(headers: &[&[u8]]) -> Vec<String> {
    headers.iter().filter_map(|h| parent(h)).collect()
}

fn emails_of(raw: &Raw) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = split(&raw.body)
        .0
        .iter()
        .filter(|h| h.starts_with(b"author ") || h.starts_with(b"committer "))
        .filter_map(|h| ident(h))
        .collect();
    found.dedup_by(|a, b| same_email(&a.1, &b.1));
    found
}

fn shas(git: &Git, args: &[&str]) -> Result<Vec<String>> {
    Ok(git.run(args)?.lines().map(String::from).collect())
}

pub(crate) fn read_all(git: &Git, list: &[String]) -> Result<Vec<Raw>> {
    let input = list.iter().map(|s| format!("{s}\n")).collect::<String>();
    git.stream_bytes(&["cat-file", "--batch"], input.as_bytes(), |out| {
        let mut all = Vec::with_capacity(list.len());
        for sha in list {
            let mut head = String::new();
            out.read_line(&mut head)?;
            let size: usize = head
                .split_whitespace()
                .nth(2)
                .and_then(|n| n.parse().ok())
                .with_context(|| tr!("non riesco a leggere il commit {sha}"))?;
            let mut body = vec![0; size + 1];
            out.read_exact(&mut body)?;
            body.pop();
            all.push(Raw {
                sha: sha.clone(),
                body,
            });
        }
        Ok(all)
    })
}

/// Pronto a leggere la storia: su un ramo, senza unioni a metà, e sapendo cosa c'è già sul server.
fn open(path: &Path, store: &AccountStore) -> Result<Git> {
    let git = work::ready(path)?;
    if git.run(&["symbolic-ref", "-q", "HEAD"]).is_err() {
        bail!(
            "{}",
            tr!(
                "Il progetto non è su un ramo: aprilo e premi «Rami…» per crearne o sceglierne uno."
            )
        );
    }
    let others = others_history(&git, store);
    for (name, _) in git.remotes() {
        if others.contains(&format!("--remotes={name}/*")) {
            continue; // lì non si carica: basta ciò che si sa già
        }
        git.run(&["fetch", "-q", "--", &name]).map_err(|e| {
            anyhow::anyhow!(
                "{}",
                tr!(
                    "Prima devo sapere quali commit sono già su GitHub, e non ci riesco. {}",
                    work::explain(&e)
                )
            )
        })?;
    }
    Ok(git)
}

/// I remote GitHub di chi non è gestito da nessun account (es. il progetto da cui si è partiti): i
/// loro commit sono di altri e non si guardano né si correggono. In forma `--remotes=<nome>/*`.
pub(crate) fn others_history(git: &Git, store: &AccountStore) -> Vec<String> {
    git.remotes()
        .iter()
        .filter(|(name, url)| {
            name != "origin"
                && parse_github_url(url).is_some_and(|r| store.owner_of(&r.owner).is_none())
        })
        .map(|(name, _)| format!("--remotes={name}/*"))
        .collect()
}

/// I commit da guardare, dal più vecchio: quelli non caricati, o tutti (anche dei rami che stanno
/// solo sul server `online`).
fn commits(git: &Git, store: &AccountStore, online: Option<&str>) -> Result<Vec<String>> {
    let mut args: Vec<String> = [
        "rev-list",
        "--topo-order",
        "--reverse",
        "--branches",
        "HEAD",
    ]
    .map(String::from)
    .to_vec();
    match online {
        None => args.extend(["--not".into(), "--remotes".into()]),
        Some(remote) => {
            args.push(format!("--remotes={remote}/*"));
            args.push("--not".into());
            args.extend(others_history(git, store));
        }
    }
    shas(git, &args.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Il server su cui sta il progetto: quello del ramo attuale, altrimenti `origin`.
fn online_remote(git: &Git) -> Result<String> {
    if git
        .run(&["rev-parse", "--is-shallow-repository"])?
        .trim()
        .eq("true")
    {
        bail!(
            "{}",
            tr!(
                "Su questo computer c'è solo una parte della storia del progetto: non la posso rifare."
            )
        );
    }
    let remotes = git.remotes();
    git.config_get_local("remote.origin.url")
        .map(|_| "origin".to_string())
        .or_else(|| remotes.first().map(|(n, _)| n.clone()))
        .with_context(|| {
            tr!("Il progetto non è ancora collegato a GitHub: premi «Metti su GitHub».")
        })
}

/// `emi@…` e `123+emi@users.noreply.github.com` sono la stessa persona.
fn is_mine(store: &AccountStore, email: &str) -> bool {
    let private = email
        .to_ascii_lowercase()
        .strip_suffix("@users.noreply.github.com")
        .map(|user| user.rsplit('+').next().unwrap_or_default().to_string());
    store.accounts.iter().any(|a| {
        same_email(&a.commit_email, email) || private.as_deref() == Some(&a.login.to_lowercase())
    })
}

/// Le email da correggere: nei commit non caricati o, con `online`, anche in quelli già su GitHub.
pub fn list(
    path: &Path,
    store: &AccountStore,
    account: &Account,
    online: bool,
) -> Result<OldEmails> {
    let git = open(path, store)?;
    let remote = online.then(|| online_remote(&git)).transpose()?;
    let expected = account.commit_email.clone();
    let mut groups: BTreeMap<String, OldEmail> = BTreeMap::new();
    let mut signed = 0;
    for raw in read_all(&git, &commits(&git, store, remote.as_deref())?)? {
        signed += usize::from(is_signed(&raw));
        for (name, email) in emails_of(&raw) {
            // `noreply@github.com` è GitHub stesso, che registra le unioni fatte sul sito.
            if same_email(&email, &expected) || email == "noreply@github.com" {
                continue;
            }
            let entry = groups
                .entry(email.to_ascii_lowercase())
                .or_insert_with(|| OldEmail {
                    mine: is_mine(store, &email) || signatures::is_ai(&email),
                    email,
                    name: String::new(),
                    count: 0,
                });
            entry.name = name;
            entry.count += 1;
        }
    }
    let mut emails: Vec<OldEmail> = groups.into_values().collect();
    emails.sort_by_key(|e| (!e.mine, std::cmp::Reverse(e.count)));
    // Quelli già pubblicati: contati solo per dire perché restano così.
    let others = others_history(&git, store);
    let mut mine = vec!["log", "--format=%ae", "HEAD", "--not"];
    mine.extend(others.iter().map(String::as_str));
    let published = git
        .run(&mine)
        .unwrap_or_default()
        .lines()
        .filter(|e| !same_email(e, &expected))
        .count();
    let local = git
        .run(&["log", "--format=%ae", "HEAD", "--not", "--remotes"])
        .unwrap_or_default()
        .lines()
        .filter(|e| !same_email(e, &expected))
        .count();
    Ok(OldEmails {
        expected,
        emails,
        published: published - local,
        signed,
        published_signed: if online {
            0
        } else {
            published_signed(&git, &others)?
        },
    })
}

/// `message` è come lo dà `split`: comincia dalla riga vuota che chiude l'intestazione.
fn clean_body(message: &[u8]) -> Option<Vec<u8>> {
    let clean = signatures::strip(message.strip_prefix(b"\n")?)?;
    Some([b"\n".as_slice(), &clean].concat())
}

fn is_signed(raw: &Raw) -> bool {
    clean_body(split(&raw.body).1).is_some()
}

/// I commit del ramo attuale già su GitHub e firmati da un assistente AI.
fn published_signed(git: &Git, others: &[String]) -> Result<usize> {
    let count = |not: &[&str]| -> Result<usize> {
        let mut args = vec!["rev-list", "HEAD", "--not"];
        args.extend(not);
        let all = read_all(git, &shas(git, &args)?)?;
        Ok(all.iter().filter(|r| is_signed(r)).count())
    };
    let others: Vec<&str> = others.iter().map(String::as_str).collect();
    Ok(count(&others)? - count(&["--remotes"])?)
}

/// Riscrive i commit non caricati da correggere: le email scelte diventano quelle di `account`, e se
/// richiesto spariscono le firme AI.
pub fn fix(path: &Path, store: &AccountStore, account: &Account, change: Change) -> Result<Fixed> {
    let git = open(path, store)?;
    let list = commits(&git, store, None)?;
    let (renamed, commits) = rewrite(&git, &list, account, change)?;
    if renamed.is_empty() {
        return Ok(Fixed::default());
    }
    move_branches(&git, &renamed)?;
    Ok(Fixed {
        commits,
        tags: old_tags(&git, &renamed)?,
    })
}

/// Come `fix`, ma anche nei commit già caricati: sostituisce la storia su GitHub. Chi ha una copia del
/// progetto deve riscaricarla.
///
/// Prima cambia il server, in un colpo solo e soltanto se nessuno ha caricato altro nel frattempo;
/// se rifiuta, qui non è cambiato niente. I commit non ancora caricati si correggono ma restano da
/// caricare: è il push normale a controllarli.
pub fn fix_online(
    path: &Path,
    store: &AccountStore,
    account: &Account,
    change: Change,
) -> Result<Fixed> {
    let git = open(path, store)?;
    let remote = online_remote(&git)?;
    let list = commits(&git, store, Some(&remote))?;
    let (renamed, commits) = rewrite(&git, &list, account, change)?;
    if renamed.is_empty() {
        return Ok(Fixed::default());
    }
    let prefix = format!("refs/remotes/{remote}/");
    let refs = git.run(&["for-each-ref", "--format=%(objectname) %(refname)", &prefix])?;
    let (mut leases, mut specs) = (Vec::new(), Vec::new());
    for line in refs.lines() {
        if let Some((sha, name)) = line.split_once(' ')
            && let Some(branch) = name.strip_prefix(&prefix).filter(|b| *b != "HEAD")
            && let Some(new) = renamed.get(sha)
        {
            leases.push(format!("--force-with-lease=refs/heads/{branch}:{sha}"));
            specs.push(format!("{new}:refs/heads/{branch}"));
        }
    }
    if !specs.is_empty() {
        // Senza hook: i file sono gli stessi che il server ha già, non c'è niente di nuovo da controllare.
        let mut args = vec!["push", "-q", "--no-verify", "--atomic"];
        args.extend(leases.iter().map(String::as_str));
        args.extend(["--", &remote]);
        args.extend(specs.iter().map(String::as_str));
        git.run(&args).map_err(|e| {
            anyhow::anyhow!(
                "{}",
                tr!(
                    "GitHub non ha accettato la sostituzione e non è cambiato niente. {}",
                    work::explain(&e)
                )
            )
        })?;
    }
    for spec in &specs {
        let id = spec.split(':').next().unwrap_or_default();
        crate::activity::Entry::new(&git, "push", "ok")
            .commit(id)
            .save();
    }
    move_branches(&git, &renamed)?;
    Ok(Fixed {
        commits,
        tags: old_tags(&git, &renamed)?,
    })
}

/// Crea i commit corretti senza spostare niente: quelli cambiati e quanti avevano l'email sbagliata.
fn rewrite(
    git: &Git,
    list: &[String],
    account: &Account,
    change: Change,
) -> Result<(HashMap<String, String>, usize)> {
    let (name, email) = identity_for(account);
    if name.contains(['<', '>', '\n']) || email.contains(['<', '>', '\n']) {
        bail!(
            "{}",
            tr!(
                "Il nome o l'email dell'account contengono caratteri non validi: correggili in Account."
            )
        );
    }
    let old = |e: &str| !same_email(e, &email) && change.emails.iter().any(|x| same_email(x, e));
    let mut renamed: HashMap<String, String> = HashMap::new();
    let mut commits = 0;
    for raw in read_all(git, list)? {
        let wrong = emails_of(&raw).iter().any(|(_, e)| old(e));
        let (headers, message) = split(&raw.body);
        let clean = if change.signatures {
            clean_body(message)
        } else {
            None
        };
        let wrong = wrong || clean.is_some();
        let moved = parents_of(&headers).iter().any(|p| renamed.contains_key(p));
        if !wrong && !moved {
            continue;
        }
        let mut body = Vec::with_capacity(raw.body.len() + 64);
        for h in headers {
            if h.starts_with(b"gpgsig") {
                continue; // la firma digitale vale solo per il commit di prima
            }
            if let Some(p) = parent(h) {
                let p = renamed.get(&p).unwrap_or(&p);
                body.extend(format!("parent {p}\n").as_bytes());
                continue;
            }
            let role = ["author", "committer"]
                .into_iter()
                .find(|r| h.starts_with(format!("{r} ").as_bytes()));
            match (role, email_span(h), ident(h)) {
                (Some(role), Some((_, close)), Some((_, e))) if old(&e) => {
                    body.extend(format!("{role} {name} <{email}").as_bytes());
                    body.extend(&h[close..]);
                }
                _ => body.extend(h),
            }
        }
        body.extend(clean.as_deref().unwrap_or(message));
        let new = git.run_stdin(&["hash-object", "-t", "commit", "-w", "--stdin"], &body)?;
        renamed.insert(raw.sha, new.trim().to_string());
        commits += usize::from(wrong);
    }
    Ok((renamed, commits))
}

/// Tutti i rami insieme o nessuno, e solo se nel frattempo non sono cambiati.
fn move_branches(git: &Git, renamed: &HashMap<String, String>) -> Result<()> {
    let mut updates = String::new();
    let refs = git.run(&[
        "for-each-ref",
        "--format=%(objectname) %(refname)",
        "refs/heads",
    ])?;
    for line in refs.lines() {
        if let Some((sha, name)) = line.split_once(' ')
            && let Some(new) = renamed.get(sha)
        {
            updates.push_str(&format!("update {name} {new} {sha}\n"));
        }
    }
    git.run_stdin(
        &[
            "update-ref",
            "-m",
            ts!("ghswitch: email corretta nei commit"),
            "--stdin",
        ],
        updates.as_bytes(),
    )?;
    Ok(())
}

/// Quante etichette indicano ancora i commit di prima.
fn old_tags(git: &Git, renamed: &HashMap<String, String>) -> Result<usize> {
    Ok(git
        .run(&[
            "for-each-ref",
            "--format=%(objectname) %(*objectname)",
            "refs/tags",
        ])?
        .lines()
        .filter(|l| l.split(' ').any(|s| renamed.contains_key(s)))
        .count())
}
