//! Cosa scansionare: indice (staged), commit da caricare, file tracciati, commit non caricati.
//!
//! Tutto passa da output `-z` di git e da blob letti come byte grezzi: nomi con spazi, accenti o
//! caratteri speciali arrivano intatti. I contenuti si leggono per hash (`git cat-file`), mai dal
//! working tree: si controlla ciò che verrebbe pubblicato.

use super::{Finding, Kind, MAX_SCAN_BYTES, classify_path, scan_content};
use crate::actor;
use crate::git::Git;
use crate::lang::tr;
use crate::policy::{Judge, Policy, Say};
use anyhow::{Context, Result, bail};
use std::collections::{HashMap, HashSet};
use std::io::BufRead;

/// Modalità di git per un sottomodulo: non è un blob, non si legge.
const GITLINK_MODE: &str = "160000";

/// Cosa scansionare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Il contenuto dell'indice (modifiche preparate per il commit).
    Staged,
    /// I commit che un `git push` sta per caricare.
    Push(Vec<PushRef>),
    /// Tutti i file tracciati.
    All,
    /// I commit locali non ancora caricati.
    Unpushed,
}

/// Una riga dello stdin di `pre-push`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushRef {
    pub local_sha: String,
    pub remote_sha: String,
    pub remote_ref: String,
    /// Il remote a cui si carica, per contare come già online solo quello che c'è lì (vuoto: non ha
    /// un nome). `None`: basta che sia su un remote qualsiasi.
    pub remote: Option<String>,
}

pub(crate) fn is_zero(sha: &str) -> bool {
    !sha.is_empty() && sha.bytes().all(|b| b == b'0')
}

/// Righe dello stdin di `pre-push` (`<ref locale> <sha locale> <ref remoto> <sha remoto>`).
/// Le cancellazioni (sha locale a zero) e le righe malformate si saltano. Il ref locale può avere
/// spazi (`HEAD^{/due parole}`): si legge da destra.
pub fn parse_pre_push_stdin(s: &str) -> Vec<PushRef> {
    s.lines()
        .filter_map(|line| {
            let mut parts = line.trim().rsplitn(4, ' ');
            let remote_sha = parts.next()?;
            let remote_ref = parts.next()?;
            let local_sha = parts.next()?;
            let _local_ref = parts.next()?;
            let hex = |s: &str| s.len() >= 40 && s.bytes().all(|b| b.is_ascii_hexdigit());
            if !hex(local_sha) || !hex(remote_sha) || is_zero(local_sha) {
                return None;
            }
            Some(PushRef {
                local_sha: local_sha.to_string(),
                remote_sha: remote_sha.to_string(),
                remote_ref: remote_ref.to_string(),
                remote: None,
            })
        })
        .collect()
}

// ------------------------------------------------------------------ elenco

/// (percorso, sha del blob, aggiunto) prima di leggere i contenuti. `before`: i blob che questo
/// sostituisce; vuoto se il contenuto è tutto nuovo.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    path: String,
    sha: String,
    added: bool,
    before: Vec<String>,
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Output `--raw -z` di diff/diff-tree: `:<modo> <modo> <sha> <sha> <stato>\0<percorso>\0`
/// (con due percorsi per rinomina/copia: conta il nuovo). Un'unione ha un `:`, un modo, uno sha e una
/// lettera di stato in più per ogni genitore, e un percorso solo.
fn parse_raw_z(out: &[u8]) -> Vec<Entry> {
    let mut tokens = out.split(|&b| b == 0).filter(|t| !t.is_empty());
    let mut entries = Vec::new();
    while let Some(head) = tokens.next() {
        let head = lossy(head);
        let parents = head.bytes().take_while(|&b| b == b':').count();
        let fields: Vec<&str> = head[parents..].split(' ').collect();
        if parents == 0 || fields.len() != 2 * parents + 3 {
            continue;
        }
        let (new_mode, old) = (fields[parents], &fields[parents + 1..2 * parents + 1]);
        let (new_sha, status) = (fields[2 * parents + 1], fields[2 * parents + 2]);
        let two = parents == 1 && status.starts_with(['R', 'C']);
        let path_count = if two { 2 } else { 1 };
        let mut path = None;
        for _ in 0..path_count {
            path = tokens.next();
        }
        let Some(path) = path else { break };
        if new_mode == GITLINK_MODE || is_zero(new_sha) {
            continue;
        }
        entries.push(Entry {
            path: lossy(path),
            sha: new_sha.to_string(),
            added: status.bytes().all(|b| b == b'A'),
            before: old
                .iter()
                .filter(|s| !is_zero(s))
                .map(|s| s.to_string())
                .collect(),
        });
    }
    entries
}

/// Output `ls-files -s -z`: `<modo> <sha> <fase>\t<percorso>\0`.
fn parse_ls_files_z(out: &[u8]) -> Vec<Entry> {
    out.split(|&b| b == 0)
        .filter(|t| !t.is_empty())
        .filter_map(|record| {
            let tab = record.iter().position(|&b| b == b'\t')?;
            let meta = lossy(&record[..tab]);
            let mut fields = meta.split(' ');
            let (mode, sha) = (fields.next()?, fields.next()?);
            if mode == GITLINK_MODE {
                return None;
            }
            Some(Entry {
                path: lossy(&record[tab + 1..]),
                sha: sha.to_string(),
                added: true,
                before: Vec::new(),
            })
        })
        .collect()
}

fn staged_entries(git: &Git) -> Result<Vec<Entry>> {
    let out = git.run_bytes(
        &[
            "diff",
            "--cached",
            "--raw",
            "--no-abbrev",
            "-z",
            "-M",
            "--diff-filter=ACMRT",
        ],
        b"",
    )?;
    Ok(parse_raw_z(&out))
}

fn all_entries(git: &Git) -> Result<Vec<Entry>> {
    // `:/` = tutto il repo, anche se si lancia da una sottocartella; `--full-name` = percorsi dalla radice.
    let out = git.run_bytes(&["ls-files", "-s", "-z", "--full-name", "--", ":/"], b"")?;
    Ok(parse_ls_files_z(&out))
}

/// `rev` esiste in questo repo ed è (o punta a) un commit.
pub(crate) fn commit_exists(git: &Git, rev: &str) -> bool {
    git.run(&["cat-file", "-e", &format!("{rev}^{{commit}}")])
        .is_ok()
}

/// Commit raggiungibili da `tip` e non da `exclude`. Se `exclude` manca o non è un commit di questo
/// repo (remote nuovo, o storia che qui non c'è) si escludono i commit di `remote`, o di qualsiasi
/// remote se è `None` (vedi `PushRef::remote`).
fn commits_not_in(
    git: &Git,
    tip: &str,
    exclude: Option<&str>,
    remote: Option<&str>,
) -> Result<Vec<String>> {
    let there = remote.map(|r| format!("--remotes={r}"));
    let out = match (exclude.filter(|rev| commit_exists(git, rev)), &there) {
        (Some(rev), _) => git.run(&["rev-list", tip, "--not", rev, "--"])?,
        (None, None) => git.run(&["rev-list", tip, "--not", "--remotes", "--"])?,
        (None, Some(_)) if remote == Some("") => git.run(&["rev-list", tip, "--"])?,
        (None, Some(there)) => git.run(&["rev-list", tip, "--not", there, "--"])?,
    };
    Ok(out.lines().map(str::to_string).collect())
}

fn push_commits(git: &Git, refs: &[PushRef]) -> Result<Vec<String>> {
    let mut commits = Vec::new();
    for r in refs {
        // Un tag può puntare a un albero o a un blob: non ci sono commit, vedi `loose_entries`.
        let peeled = format!("{}^{{commit}}", r.local_sha);
        let Ok(tip) = git.run(&["rev-parse", "--verify", "--quiet", &peeled]) else {
            continue;
        };
        let exclude = (!is_zero(&r.remote_sha)).then_some(r.remote_sha.as_str());
        commits.extend(commits_not_in(
            git,
            tip.trim(),
            exclude,
            r.remote.as_deref(),
        )?);
    }
    Ok(commits)
}

/// I file di un ref che non porta a un commit: un blob o un albero, caricato da solo.
fn loose_entries(git: &Git, r: &PushRef) -> Result<Vec<Entry>> {
    if is_zero(&r.local_sha) || commit_exists(git, &r.local_sha) {
        return Ok(Vec::new());
    }
    let new = |path: String, sha: &str| Entry {
        path,
        sha: sha.to_string(),
        added: true,
        before: Vec::new(),
    };
    let tree = format!("{}^{{tree}}", r.local_sha);
    if let Ok(out) = git.run_bytes(&["ls-tree", "-r", "-z", &tree], b"") {
        // `<modo> <tipo> <sha>\t<percorso>`
        let lines = out.split(|&b| b == 0).map(lossy);
        let files = lines.filter_map(|l| {
            let (meta, path) = l.split_once('\t')?;
            let mut meta = meta.split(' ').skip(1);
            (meta.next()? == "blob").then_some(())?;
            Some(new(path.to_string(), meta.next()?))
        });
        return Ok(files.collect());
    }
    let blob = git.run(&[
        "rev-parse",
        "--verify",
        &format!("{}^{{blob}}", r.local_sha),
    ])?;
    Ok(vec![new(r.remote_ref.clone(), blob.trim())])
}

fn unpushed_commits(git: &Git) -> Result<Vec<String>> {
    let out = git.run(&[
        "for-each-ref",
        "--format=%(refname)%00%(upstream)",
        "refs/heads",
    ])?;
    let mut commits = Vec::new();
    for line in out.lines() {
        let (branch, upstream) = line.split_once('\0').unwrap_or((line, ""));
        let exclude = (!upstream.is_empty()).then_some(upstream);
        commits.extend(commits_not_in(git, branch, exclude, None)?);
    }
    Ok(commits)
}

/// File toccati dai commit (una sola chiamata a git: gli id arrivano dallo stdin). Di un'unione (`-c`)
/// contano solo i file diversi da tutti i suoi genitori: gli altri sono già nei commit che unisce.
fn commit_entries(git: &Git, commits: &[String]) -> Result<Vec<Entry>> {
    let mut seen = HashSet::new();
    let unique: Vec<&str> = commits
        .iter()
        .map(String::as_str)
        .filter(|c| seen.insert(*c))
        .collect();
    if unique.is_empty() {
        return Ok(Vec::new());
    }
    let input = unique.join("\n") + "\n";
    let out = git.run_bytes(
        &[
            "diff-tree",
            "--stdin",
            "-r",
            "-c",
            "--raw",
            "--no-abbrev",
            "-z",
            "-M",
            "--root",
            "--no-commit-id",
            "--diff-filter=ACMRT",
        ],
        input.as_bytes(),
    )?;
    Ok(parse_raw_z(&out))
}

fn entries_for(git: &Git, target: &Target) -> Result<Vec<Entry>> {
    match target {
        Target::Staged => staged_entries(git),
        Target::All => all_entries(git),
        Target::Push(refs) => {
            let mut all = commit_entries(git, &push_commits(git, refs)?)?;
            for r in refs {
                all.extend(loose_entries(git, r)?);
            }
            Ok(all)
        }
        Target::Unpushed => commit_entries(git, &unpushed_commits(git)?),
    }
}

// ------------------------------------------------------------------ lettura

/// Dimensioni dei blob (`None` = oggetto mancante o non un blob).
fn blob_sizes(git: &Git, shas: &[&str]) -> Result<HashMap<String, Option<u64>>> {
    let input = shas.join("\n") + "\n";
    let out = git.run_stdin(&["cat-file", "--batch-check"], input.as_bytes())?;
    let mut sizes = HashMap::new();
    for line in out.lines() {
        let parts: Vec<&str> = line.split(' ').collect();
        match parts[..] {
            [sha, "blob", size] => {
                sizes.insert(sha.to_string(), size.parse().ok());
            }
            [sha, ..] => {
                sizes.insert(sha.to_string(), None);
            }
            [] => {}
        }
    }
    Ok(sizes)
}

/// Legge l'output di `cat-file --batch` un blob alla volta: intestazione, poi esattamente N byte e
/// un a-capo. In memoria c'è un solo blob; `each` lo riceve per riferimento. Oggetti mancanti saltati.
fn for_each_blob(reader: &mut dyn BufRead, mut each: impl FnMut(&str, &[u8])) -> Result<()> {
    let mut header = String::new();
    let mut body: Vec<u8> = Vec::new();
    loop {
        header.clear();
        if reader
            .read_line(&mut header)
            .with_context(|| tr!("lettura da `git cat-file --batch`"))?
            == 0
        {
            return Ok(());
        }
        let parts: Vec<&str> = header.trim_end_matches('\n').split(' ').collect();
        let [sha, _kind, size] = parts[..] else {
            if parts.len() == 2 && parts[1] == "missing" {
                continue;
            }
            bail!(
                "{}",
                tr!(
                    "intestazione inattesa da `git cat-file --batch`: {}",
                    header.trim_end()
                )
            );
        };
        let size: usize = size
            .parse()
            .with_context(|| tr!("dimensione di blob non valida"))?;
        body.resize(size, 0);
        reader
            .read_exact(&mut body)
            .with_context(|| tr!("output di `git cat-file --batch` troncato"))?;
        let mut newline = [0u8; 1];
        reader
            .read_exact(&mut newline)
            .with_context(|| tr!("output di `git cat-file --batch` troncato"))?;
        each(sha, &body);
    }
}

/// Tiene ogni file una volta sola, per (percorso, blob): se lo stesso contenuto compare in più
/// commit con stati diversi, basta che in uno sia `A` perché il file conti come aggiunto.
fn dedupe(entries: Vec<Entry>) -> Vec<Entry> {
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    let mut out: Vec<Entry> = Vec::new();
    for e in entries {
        match index.get(&(e.path.clone(), e.sha.clone())) {
            Some(&i) => {
                out[i].added |= e.added;
                // Tutto nuovo in uno dei commit: conta come nuovo.
                if e.before.is_empty() || out[i].before.is_empty() {
                    out[i].before.clear();
                } else {
                    out[i].before.extend(e.before);
                }
            }
            None => {
                index.insert((e.path.clone(), e.sha.clone()), out.len());
                out.push(e);
            }
        }
    }
    out
}

// ------------------------------------------------------------------ scansione

fn is_skipped(kind: Kind) -> bool {
    matches!(kind, Kind::SkippedBinary | Kind::SkippedLarge)
}

/// Risultati per un file: classificazione per nome più contenuto. `ReviewFile`, `AiFile` e i file non
/// scansionati (binari, enormi) si segnalano solo se il file è appena aggiunto: un file già nel
/// repo e solo modificato non va ripresentato a ogni commit. Se `size` supera `MAX_SCAN_BYTES`
/// `bytes` può essere vuoto: il contenuto non si guarda.
fn findings_for(path: &str, bytes: &[u8], size: u64, added: bool) -> Vec<Finding> {
    let mut out = Vec::new();
    if let Some(kind) = classify_path(path, size)
        && (added || !matches!(kind, Kind::ReviewFile | Kind::AiFile))
    {
        out.push(Finding::for_path(path, kind));
    }
    let content = if size > MAX_SCAN_BYTES as u64 {
        vec![Finding::for_path(path, Kind::SkippedLarge)]
    } else {
        scan_content(path, bytes)
    };
    out.extend(content.into_iter().filter(|f| !is_skipped(f.kind) || added));
    out
}

/// Scansione di più bersagli insieme (i file ripetuti si controllano una volta): contenuti e
/// nomi, poi via ciò che l'utente ha già approvato e dentro ciò che chiedono le sue regole (`policy`).
/// Per un'AI contano anche i documenti solo modificati. I blob arrivano da git uno alla volta e si scansionano subito: in memoria c'è un blob solo, più i risultati.
pub fn scan_targets(git: &Git, targets: &[Target]) -> Result<Vec<Finding>> {
    let mut entries = Vec::new();
    for t in targets {
        entries.extend(entries_for(git, t)?);
    }
    let entries = dedupe(entries);
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let judge = Judge::new(&Policy::load()?, git);
    let strict = actor::agent().is_some();

    let mut unique: Vec<&str> = Vec::new();
    let mut by_sha: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        let users = by_sha.entry(e.sha.as_str()).or_default();
        if users.is_empty() {
            unique.push(e.sha.as_str());
        }
        users.push(i);
    }
    let sizes = blob_sizes(git, &unique)?;

    // Risultati per voce, poi appiattiti nell'ordine dell'elenco.
    let mut results: Vec<Vec<Finding>> = vec![Vec::new(); entries.len()];
    let mut to_read: Vec<&str> = Vec::new();
    for sha in &unique {
        // Oggetto mancante (clone parziale…): non c'è nulla da leggere.
        let Some(size) = sizes.get(*sha).copied().flatten() else {
            continue;
        };
        if size > MAX_SCAN_BYTES as u64 {
            for &i in &by_sha[sha] {
                let e = &entries[i];
                results[i] = findings_for(&e.path, &[], size, e.added || strict);
            }
        } else {
            to_read.push(sha);
        }
    }
    if !to_read.is_empty() {
        let input = to_read.join("\n") + "\n";
        git.stream_bytes(&["cat-file", "--batch"], input.as_bytes(), |reader| {
            for_each_blob(reader, |sha, body| {
                let Some(users) = by_sha.get(sha) else { return };
                for &i in users {
                    let e = &entries[i];
                    results[i] = findings_for(&e.path, body, body.len() as u64, e.added || strict);
                }
            })
        })?;
    }
    drop_old_secrets(git, &entries, &mut results)?;
    for (e, found) in entries.iter().zip(&mut results) {
        apply_rules(&judge, e, found);
    }
    Ok(results.into_iter().flatten().collect())
}

/// Le regole e i «sì» dell'utente sui risultati di un file.
fn apply_rules(judge: &Judge, e: &Entry, found: &mut Vec<Finding>) {
    let is_secret = |f: &Finding| matches!(f.kind, Kind::Secret(_));
    match judge.says(&e.path) {
        Some(Say::Never) => {
            *found = vec![Finding::for_path(&e.path, Kind::RuleNever)];
            return;
        }
        Some(Say::Ask) => found.push(Finding::for_path(&e.path, Kind::RuleAsk)),
        // Un file che va bene può sempre contenere un segreto.
        Some(Say::Fine) => found.retain(is_secret),
        None => {}
    }
    let known = judge.knows_file(&e.path, &e.sha);
    found.retain(|f| match &f.fingerprint {
        Some(secret) => !judge.knows_secret(secret),
        None => !known,
    });
    for f in found {
        f.version = Some(e.sha.clone());
    }
}

/// Commit, e file con lo stato di git (`A`, `M`, `D`…).
type Pushed = (Vec<String>, Vec<(char, String)>);

/// I commit che un push caricherebbe e i file che cambiano.
pub(crate) fn pushed(git: &Git, refs: &[PushRef]) -> Result<Pushed> {
    let mut commits = push_commits(git, refs)?;
    let mut once = HashSet::new();
    commits.retain(|c| once.insert(c.clone()));
    let mut files = std::collections::BTreeMap::new();
    for r in refs {
        files.extend(loose_entries(git, r)?.into_iter().map(|e| (e.path, 'A')));
    }
    if commits.is_empty() {
        return Ok((commits, files.into_iter().map(|(p, s)| (s, p)).collect()));
    }
    let args = [
        "diff-tree",
        "--stdin",
        "-r",
        "-c",
        "--root",
        "--no-commit-id",
        "--name-status",
        "-z",
    ];
    let out = git.run_bytes(&args, (commits.join("\n") + "\n").as_bytes())?;
    let mut parts = out.split(|&b| b == 0).filter(|p| !p.is_empty()).map(lossy);
    while let (Some(status), Some(path)) = (parts.next(), parts.next()) {
        // Il primo è il commit più recente: è lo stato con cui il file arriva.
        files
            .entry(path)
            .or_insert(status.chars().next().unwrap_or('M'));
    }
    Ok((commits, files.into_iter().map(|(p, s)| (s, p)).collect()))
}

/// Toglie i segreti che c'erano già nella versione di prima del file: chi cambia una riga non deve
/// rispondere ogni volta per le altre. Se quella versione non è ancora stata caricata, al push è tra i
/// commit da controllare e il segreto si trova lì.
fn drop_old_secrets(git: &Git, entries: &[Entry], results: &mut [Vec<Finding>]) -> Result<()> {
    let is_secret = |f: &Finding| matches!(f.kind, Kind::Secret(_));
    let shas: HashSet<&str> = entries
        .iter()
        .zip(results.iter())
        .filter(|(_, found)| found.iter().any(is_secret))
        .flat_map(|(e, _)| e.before.iter().map(String::as_str))
        .collect();
    if shas.is_empty() {
        return Ok(());
    }
    let shas: Vec<&str> = shas.into_iter().collect();
    let sizes = blob_sizes(git, &shas)?;
    let readable: Vec<&str> = shas
        .into_iter()
        .filter(|s| matches!(sizes.get(*s), Some(Some(n)) if *n <= MAX_SCAN_BYTES as u64))
        .collect();
    let mut known: HashMap<String, HashSet<String>> = HashMap::new();
    if !readable.is_empty() {
        let input = readable.join("\n") + "\n";
        git.stream_bytes(&["cat-file", "--batch"], input.as_bytes(), |reader| {
            for_each_blob(reader, |sha, body| {
                let prints = scan_content("", body)
                    .into_iter()
                    .filter_map(|f| f.fingerprint);
                known.insert(sha.to_string(), prints.collect());
            })
        })?;
    }
    for (e, found) in entries.iter().zip(results.iter_mut()) {
        if e.before.is_empty() {
            continue;
        }
        found.retain(|f| {
            let old = |print: &String| {
                e.before
                    .iter()
                    .all(|sha| known.get(sha).is_some_and(|k| k.contains(print)))
            };
            !(is_secret(f) && f.fingerprint.as_ref().is_some_and(old))
        });
    }
    Ok(())
}

pub fn scan(git: &Git, target: &Target) -> Result<Vec<Finding>> {
    scan_targets(git, std::slice::from_ref(target))
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z: &str = "0000000000000000000000000000000000000000";

    #[test]
    fn pre_push_stdin_new_branch_and_deletion() {
        let a = "a".repeat(40);
        let input = format!(
            "refs/heads/nuovo {a} refs/heads/nuovo {Z}\nrefs/heads/vecchio {Z} refs/heads/vecchio {a}\n\nrotta riga\n"
        );
        let refs = parse_pre_push_stdin(&input);
        assert_eq!(
            refs,
            vec![PushRef {
                local_sha: a.clone(),
                remote_sha: Z.to_string(),
                remote_ref: "refs/heads/nuovo".to_string(),
                remote: None,
            }]
        );
        assert!(parse_pre_push_stdin("").is_empty());
    }

    #[test]
    fn raw_z_handles_renames_modes_and_odd_paths() {
        let sha_a = "1".repeat(40);
        let sha_b = "2".repeat(40);
        let sha_c = "3".repeat(40);
        let mut raw = Vec::new();
        for rec in [
            format!(":000000 100644 {Z} {sha_a} A\0a b/è.txt\0"),
            format!(":100644 100644 {sha_b} {sha_b} R100\0vecchio.pdf\0nuovo.pdf\0"),
            format!(":100644 100644 {sha_a} {sha_c} M\0m.txt\0"),
            format!(":000000 160000 {Z} {sha_a} A\0sub\0"),
        ] {
            raw.extend_from_slice(rec.as_bytes());
        }
        let entries = parse_raw_z(&raw);
        assert_eq!(
            entries,
            vec![
                Entry {
                    path: "a b/è.txt".into(),
                    sha: sha_a.clone(),
                    added: true,
                    before: vec![]
                },
                Entry {
                    path: "nuovo.pdf".into(),
                    sha: sha_b.clone(),
                    added: false,
                    before: vec![sha_b]
                },
                Entry {
                    path: "m.txt".into(),
                    sha: sha_c,
                    added: false,
                    before: vec![sha_a]
                },
            ]
        );
    }

    #[test]
    fn ls_files_z_skips_gitlinks() {
        let s = "4".repeat(40);
        let raw = format!("100644 {s} 0\tcartella/file con spazio\0160000 {s} 0\tsub\0");
        let entries = parse_ls_files_z(raw.as_bytes());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "cartella/file con spazio");
    }

    #[test]
    fn blobs_are_read_one_at_a_time_with_exact_lengths() {
        // Il corpo può contenere a-capo e byte NUL; "missing" si salta.
        let mut stream = Vec::new();
        stream.extend_from_slice(b"aaa blob 4\nx\n\0y\n");
        stream.extend_from_slice(b"bbb missing\n");
        stream.extend_from_slice(b"ccc blob 0\n\n");
        let mut seen: Vec<(String, Vec<u8>)> = Vec::new();
        for_each_blob(&mut &stream[..], |sha, body| {
            seen.push((sha.to_string(), body.to_vec()))
        })
        .unwrap();
        assert_eq!(
            seen,
            vec![
                ("aaa".to_string(), b"x\n\0y".to_vec()),
                ("ccc".to_string(), Vec::new())
            ]
        );
        // flusso troncato → errore
        assert!(for_each_blob(&mut &b"aaa blob 9\nabc"[..], |_, _| {}).is_err());
    }

    #[test]
    fn dedupe_merges_added_flag() {
        let e = |added| Entry {
            path: "a.pdf".into(),
            sha: "s".into(),
            added,
            before: if added { vec![] } else { vec!["v".into()] },
        };
        let out = dedupe(vec![
            e(false),
            e(true),
            Entry {
                path: "a.pdf".into(),
                sha: "t".into(),
                added: false,
                before: vec!["s".into()],
            },
        ]);
        assert_eq!(out.len(), 2);
        assert!(out[0].added);
        assert!(!out[1].added);
        assert!(out[0].before.is_empty() && out[1].before == ["s"]);
    }

    #[test]
    fn review_files_and_skips_only_when_added() {
        assert_eq!(findings_for("doc.pdf", b"%PDF", 4, true).len(), 1);
        assert!(findings_for("doc.pdf", b"%PDF", 4, false).is_empty());
        assert_eq!(
            findings_for("dati.bin", &[0, 1, 2], 3, true)[0].kind,
            Kind::SkippedBinary
        );
        assert!(findings_for("dati.bin", &[0, 1, 2], 3, false).is_empty());
        let big = findings_for("enorme.txt", &[], MAX_SCAN_BYTES as u64 + 1, true);
        assert_eq!(big[0].kind, Kind::SkippedLarge);
    }
}
