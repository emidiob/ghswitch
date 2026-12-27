//! Copia completa di un progetto in una cartella scelta dall'utente: un disco, un server collegato,
//! iCloud, o la cartella di Google Drive, Dropbox e simili. Ci va tutto, anche quello che non è su
//! GitHub e la cronologia; restano fuori solo le cartelle che si ricreano da sole.
//!
//! `<destinazione>/Backup ghswitch/<progetto>/files` è il progetto com'è adesso: si apre e si copia
//! indietro a mano, senza ghswitch. Quello che cambia o sparisce passa in `versions/<data>`, dove resta
//! 30 giorni. Dal progetto si legge soltanto.

use crate::activity::{Entry, now};
use crate::git::Git;
use crate::lang::tr;
use crate::paths;
use crate::scan::{Kind, classify_path};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

/// La cartella che ghswitch crea nella destinazione: se manca, il disco non è collegato.
pub const FOLDER: &str = "Backup ghswitch";
const KEEP: Duration = Duration::from_secs(30 * 24 * 3600);
const OWNER: &str = "ghswitch-backup.json";
const PARTIAL: &str = ".ghswitch-tmp";

// ------------------------------------------------------------- impostazioni

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub dest: Option<PathBuf>,
    /// I file con password e chiavi vanno in una destinazione fuori dal computer? `None`: da chiedere.
    pub secrets: Option<bool>,
    /// Le cartelle ricreabili da copiare lo stesso, per progetto.
    extra: BTreeMap<PathBuf, BTreeSet<String>>,
    pub done: BTreeMap<PathBuf, Done>,
}

/// L'ultimo backup di un progetto.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Done {
    pub when: u64,
    /// Quanti file non si sono potuti copiare.
    pub failed: usize,
    /// Quanti file con password e chiavi sono rimasti fuori.
    pub secrets_out: usize,
}

fn file() -> PathBuf {
    paths::config_dir().join("full-backup.json")
}

impl Settings {
    pub fn load() -> Self {
        fs::read(file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn change(f: impl FnOnce(&mut Self)) -> Result<()> {
        let failed = || tr!("Non riesco a salvare le impostazioni");
        fs::create_dir_all(paths::config_dir()).with_context(failed)?;
        let mut all = Self::load();
        f(&mut all);
        let tmp = file().with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&all)?).with_context(failed)?;
        fs::rename(&tmp, file()).with_context(failed)
    }

    /// Dove stanno le copie, se la destinazione adesso c'è.
    fn root(&self) -> Result<PathBuf> {
        let dest = self
            .dest
            .as_ref()
            .with_context(|| tr!("Scegli prima dove salvare i backup, nella pagina Backup."))?;
        let root = dest.join(FOLDER);
        if !root.is_dir() {
            bail!(
                "{}",
                tr!(
                    "Non trovo {}: collega il disco o il server e riprova.",
                    root.display()
                )
            );
        }
        Ok(root)
    }
}

pub fn choose(dest: &Path) -> Result<()> {
    let root = dest.join(FOLDER);
    fs::create_dir_all(&root)
        .with_context(|| tr!("Non riesco a scrivere in {}", dest.display()))?;
    Settings::change(|s| {
        if s.dest.as_deref() != Some(dest) {
            // La scelta sulle password e le date valevano per l'altro posto.
            s.secrets = None;
            s.done.clear();
        }
        s.dest = Some(dest.to_path_buf());
    })
}

pub fn set_secrets(include: bool) -> Result<()> {
    Settings::change(|s| s.secrets = Some(include))
}

/// Copia (o no) una cartella ricreabile di un progetto.
pub fn include(project: &Path, folder: &str, on: bool) -> Result<()> {
    Settings::change(|s| {
        let set = s.extra.entry(project.to_path_buf()).or_default();
        if on {
            set.insert(folder.to_string());
        } else {
            set.remove(folder);
        }
    })
}

/// La destinazione vista dall'interfaccia.
#[derive(Serialize, Default, Debug)]
pub struct Place {
    pub dest: Option<PathBuf>,
    pub available: bool,
    /// Esce dal computer: un cloud o un server.
    pub away: bool,
    /// Sullo stesso disco dei progetti: non salva da un guasto.
    pub same_disk: bool,
    pub secrets: Option<bool>,
}

pub fn place() -> Place {
    let s = Settings::load();
    let Some(dest) = s.dest.clone() else {
        return Place::default();
    };
    let away = is_away(&dest);
    Place {
        available: s.root().is_ok(),
        same_disk: !away && dirs::home_dir().is_some_and(|h| one_disk(&h, &dest)),
        away,
        secrets: s.secrets,
        dest: Some(dest),
    }
}

#[cfg(unix)]
fn one_disk(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    matches!((a.metadata(), b.metadata()), (Ok(a), Ok(b)) if a.dev() == b.dev())
}
#[cfg(not(unix))]
fn one_disk(a: &Path, b: &Path) -> bool {
    a.components().next() == b.components().next()
}

/// Un cloud si riconosce dalla cartella, un server da come è collegato.
fn is_away(dest: &Path) -> bool {
    let real = dest.canonicalize().unwrap_or_else(|_| dest.to_path_buf());
    let text = real.to_string_lossy().replace('\\', "/").to_lowercase();
    let clouds = [
        "/library/mobile documents",
        "/library/cloudstorage",
        "dropbox",
        "google drive",
        "googledrive",
        "onedrive",
        "nextcloud",
    ];
    if clouds.iter().any(|c| text.contains(c)) || text.starts_with("//") {
        return true;
    }
    if !cfg!(target_os = "macos") {
        return false;
    }
    let out = std::process::Command::new("/sbin/mount").output();
    let table = out.map_or_else(
        |_| String::new(),
        |o| String::from_utf8_lossy(&o.stdout).into(),
    );
    on_server(&table, &real)
}

/// Le righe di `mount` sono `cosa on dove (tipo, …)`.
fn on_server(table: &str, dest: &Path) -> bool {
    const REMOTE: [&str; 5] = ["smbfs", "nfs", "afpfs", "webdav", "ftp"];
    table.lines().any(|l| {
        l.rsplit_once(" (").is_some_and(|(head, kind)| {
            REMOTE.iter().any(|r| kind.starts_with(r))
                && head
                    .split_once(" on ")
                    .is_some_and(|(_, at)| dest.starts_with(at))
        })
    })
}

// ------------------------------------------------------------- cosa copiare

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Rebuildable {
    pub path: String,
    pub bytes: u64,
    pub included: bool,
}

/// Cosa comprende il backup di un progetto.
#[derive(Serialize, Debug, Default)]
pub struct Plan {
    pub files: usize,
    pub bytes: u64,
    pub rebuildable: Vec<Rebuildable>,
    pub secrets: Vec<String>,
}

struct Item {
    /// Relativo al progetto, con `/`.
    path: String,
    size: u64,
    modified: SystemTime,
    link: bool,
}

#[derive(Default)]
struct Tree {
    items: Vec<Item>,
    folders: Vec<String>,
    rebuildable: Vec<String>,
    /// Cartelle e file che non si sono potuti leggere.
    failed: Vec<String>,
    /// Cartelle sparite mentre si guardava.
    vanished: Vec<String>,
}

/// Una cartella che si ricrea con un comando, riconosciuta da cosa c'è dentro o accanto. Nel dubbio
/// (`build`, `dist`…) si copia: può essere un lavoro consegnato.
fn is_rebuildable(dir: &Path, name: &str) -> bool {
    let beside = |f: &str| dir.with_file_name(f).exists();
    match name {
        "node_modules" | "__pycache__" | ".next" | ".turbo" | ".parcel-cache" | "DerivedData" => {
            true
        }
        "target" => beside("Cargo.toml") || dir.join("CACHEDIR.TAG").exists(),
        ".build" => beside("Package.swift"),
        "Pods" => beside("Podfile"),
        ".gradle" => beside("build.gradle") || beside("build.gradle.kts") || beside("gradlew"),
        _ => dir.join("pyvenv.cfg").is_file(),
    }
}

/// File che il sistema semina in giro: non sono di nessuno.
fn is_noise(name: &str) -> bool {
    name == ".DS_Store" || name.starts_with("._") || name.ends_with(PARTIAL)
}

struct Walk<'a> {
    top: &'a Path,
    /// Le cartelle con dentro file seguiti da git: non sono mai ricreabili.
    tracked: HashSet<String>,
    extra: BTreeSet<String>,
}

impl Walk<'_> {
    fn go(&self, rel: &str, out: &mut Tree) {
        let list = match fs::read_dir(self.top.join(rel)) {
            Ok(l) => l,
            Err(e) => {
                let gone = e.kind() == ErrorKind::NotFound;
                let list = if gone {
                    &mut out.vanished
                } else {
                    &mut out.failed
                };
                list.push(rel.to_string());
                return;
            }
        };
        for item in list {
            let Ok(item) = item else {
                out.failed.push(rel.to_string());
                continue;
            };
            let name = item.file_name().to_string_lossy().into_owned();
            let path = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if is_noise(&name) {
                continue;
            }
            // Un nome che non è testo non si può scrivere uguale altrove.
            let Ok(meta) = item.metadata().and_then(|m| {
                item.file_name()
                    .to_str()
                    .map(|_| m)
                    .ok_or(ErrorKind::InvalidData.into())
            }) else {
                out.failed.push(path);
                continue;
            };
            if meta.is_dir() {
                // Gli oggetti di git si leggono per ultimi, vedi `run`.
                if path == ".git/objects" {
                    continue;
                }
                let git = path == ".git" || path.starts_with(".git/");
                // Scelta una cartella, si copia tutta.
                let chosen = |e: &String| path.starts_with(&format!("{e}/"));
                if !git
                    && !self.tracked.contains(&path)
                    && !self.extra.iter().any(chosen)
                    && is_rebuildable(&item.path(), &name)
                {
                    out.rebuildable.push(path.clone());
                    if !self.extra.contains(&path) {
                        continue;
                    }
                }
                out.folders.push(path.clone());
                self.go(&path, out);
            } else if (meta.is_file() || meta.is_symlink())
                && !(path.starts_with(".git/") && name.ends_with(".lock"))
            {
                out.items.push(Item {
                    path,
                    size: meta.len(),
                    modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    link: meta.is_symlink(),
                });
            }
        }
    }
}

fn walk<'a>(project: &'a Path, s: &Settings) -> Walk<'a> {
    let out = Git::new(project)
        .run(&["ls-files", "-z"])
        .unwrap_or_default();
    let mut tracked = HashSet::new();
    for f in out.split('\0') {
        let mut at = f;
        while let Some((dir, _)) = at.rsplit_once('/') {
            if !tracked.insert(dir.to_string()) {
                break;
            }
            at = dir;
        }
    }
    Walk {
        top: project,
        tracked,
        extra: s.extra.get(project).cloned().unwrap_or_default(),
    }
}

fn is_secret(path: &str) -> bool {
    !path.starts_with(".git/") && classify_path(path, 0) == Some(Kind::SuspiciousFile)
}

fn weigh(dir: &Path) -> u64 {
    let mut sum = 0;
    for item in fs::read_dir(dir).into_iter().flatten().flatten() {
        if let Ok(m) = item.metadata() {
            sum += if m.is_dir() {
                weigh(&item.path())
            } else {
                m.len()
            };
        }
    }
    sum
}

/// `sizes`: anche quanto pesano le cartelle ricreabili, che può essere lungo.
pub fn plan(project: &Path, sizes: bool) -> Result<Plan> {
    let s = Settings::load();
    let w = walk(project, &s);
    let mut tree = Tree::default();
    w.go("", &mut tree);
    if project.join(".git/objects").is_dir() {
        w.go(".git/objects", &mut tree);
    }
    Ok(Plan {
        files: tree.items.len(),
        bytes: tree.items.iter().map(|i| i.size).sum(),
        secrets: tree
            .items
            .iter()
            .filter(|i| is_secret(&i.path))
            .map(|i| i.path.clone())
            .collect(),
        rebuildable: tree
            .rebuildable
            .into_iter()
            .map(|path| Rebuildable {
                bytes: if sizes {
                    weigh(&project.join(&path))
                } else {
                    0
                },
                included: w.extra.contains(&path),
                path,
            })
            .collect(),
    })
}

// ------------------------------------------------------------- la copia

#[derive(Serialize, Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub copied: usize,
    pub bytes: u64,
    pub files: usize,
    /// File che non si sono potuti copiare, con il motivo.
    pub failed: Vec<String>,
    pub secrets_out: Vec<String>,
    pub folder: PathBuf,
}

/// A che punto è: file guardati, file in tutto.
pub type Progress<'a> = &'a dyn Fn(usize, usize);

#[derive(Serialize, Deserialize)]
struct Owner {
    project: PathBuf,
}

/// La cartella del progetto nel backup; con due progetti dallo stesso nome la seconda prende un numero.
fn folder_for(root: &Path, project: &Path) -> Result<PathBuf> {
    let name = project.file_name().map_or_else(
        || "progetto".into(),
        |n| n.to_string_lossy().trim().to_string(),
    );
    for n in 1.. {
        let dir = root.join(if n == 1 {
            name.clone()
        } else {
            format!("{name} {n}")
        });
        let note = dir.join(OWNER);
        let owner = fs::read(&note)
            .ok()
            .and_then(|b| serde_json::from_slice::<Owner>(&b).ok());
        match owner {
            Some(o) if o.project == project => return Ok(dir),
            None if !dir.exists() => {
                fs::create_dir_all(dir.join("files"))
                    .with_context(|| tr!("Non riesco a scrivere in {}", root.display()))?;
                let owner = Owner {
                    project: project.to_path_buf(),
                };
                fs::write(note, serde_json::to_vec_pretty(&owner)?)?;
                return Ok(dir);
            }
            _ => {}
        }
    }
    unreachable!("i numeri non finiscono")
}

/// Uguale a com'è nel backup, per misura e ora. Un disco che arrotonda l'ora si riconosce: lì ballano
/// fino a due secondi.
fn same(item: &Item, there: &fs::Metadata) -> bool {
    let Ok(at) = there.modified() else {
        return false;
    };
    let gap = at
        .duration_since(item.modified)
        .unwrap_or_else(|e| e.duration());
    let whole = at
        .duration_since(SystemTime::UNIX_EPOCH)
        .is_ok_and(|d| d.subsec_nanos() == 0);
    let slack = Duration::from_millis(if whole { 2000 } else { 20 });
    there.is_file() && there.len() == item.size && gap <= slack
}

/// I rami di git sono file di misura sempre uguale, che possono cambiare due volte in un secondo: di
/// quelli si guarda il contenuto.
fn is_ref(path: &str) -> bool {
    path.starts_with(".git/") && !path.starts_with(".git/objects/")
}

/// Per accorgersi che la cartella non è più quella: un disco staccato, un'altra al suo posto.
fn identity(dir: &Path) -> Option<(u64, u64)> {
    let m = dir.metadata().ok().filter(|m| m.is_dir())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some((m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        Some((0, 0))
    }
}

/// La cronologia di un progetto che la tiene altrove (un worktree, un sottomodulo, un clone che usa gli
/// oggetti di un altro): va in un file da cui si può clonare.
fn save_history(project: &Path, folder: &Path) -> Result<()> {
    let elsewhere =
        project.join(".git").is_file() || project.join(".git/objects/info/alternates").is_file();
    let git = Git::new(project);
    if !elsewhere || git.run(&["rev-parse", "--verify", "HEAD"]).is_err() {
        return Ok(());
    }
    let tmp = folder.join(format!("history.bundle{PARTIAL}"));
    let done = git
        .run(&[
            "bundle",
            "create",
            "--quiet",
            &tmp.to_string_lossy(),
            "--all",
            "HEAD",
        ])
        .map(|_| ())
        .and_then(|()| Ok(fs::rename(&tmp, folder.join("history.bundle"))?));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

struct Copy<'a> {
    from: &'a Path,
    to: PathBuf,
    /// Dove passano le versioni di prima, creata solo se serve.
    old: PathBuf,
    stop: &'a AtomicBool,
}

impl Copy<'_> {
    fn set_aside(&self, path: &str) -> std::io::Result<()> {
        let to = self.old.join(path);
        if let Some(up) = to.parent() {
            fs::create_dir_all(up)?;
        }
        fs::rename(self.to.join(path), to)
    }

    /// `true` se c'era qualcosa da copiare. Il file nuovo prende il posto del vecchio solo se è intero.
    fn one(&self, item: &Item) -> std::io::Result<bool> {
        let (from, to) = (self.from.join(&item.path), self.to.join(&item.path));
        let there = fs::symlink_metadata(&to).ok();
        if item.link {
            return self.link(&from, &to, there, &item.path);
        }
        if there.as_ref().is_some_and(|t| same(item, t))
            && !(is_ref(&item.path) && fs::read(&from)? != fs::read(&to)?)
        {
            return Ok(false);
        }
        let mut name = to.file_name().unwrap_or_default().to_os_string();
        name.push(PARTIAL);
        let tmp = to.with_file_name(name);
        let done = self.pour(&from, &tmp, item);
        if done.is_err() {
            let _ = fs::remove_file(&tmp);
            return done.map(|()| true);
        }
        if there.is_some() {
            self.set_aside(&item.path)?;
        }
        fs::rename(&tmp, &to)?;
        Ok(true)
    }

    fn pour(&self, from: &Path, tmp: &Path, item: &Item) -> std::io::Result<()> {
        let mut input = File::open(from)?;
        let _ = fs::remove_file(tmp);
        let mut output = File::create(tmp)?;
        let mut buffer = vec![0; 1024 * 1024];
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(ErrorKind::Interrupted.into());
            }
            match input.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => output.write_all(&buffer[..n])?,
                // Segnale di sistema: si riprova. Lo stop dell'utente si guarda sopra.
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        output.flush()?;
        // Un disco che non tiene l'ora ricopierà il file la prossima volta: non è un errore.
        let _ = output.set_modified(item.modified);
        drop(output);
        #[cfg(unix)]
        if let Ok(m) = input.metadata() {
            let _ = fs::set_permissions(tmp, m.permissions());
        }
        Ok(())
    }

    #[cfg(unix)]
    fn link(
        &self,
        from: &Path,
        to: &Path,
        there: Option<fs::Metadata>,
        path: &str,
    ) -> std::io::Result<bool> {
        let target = fs::read_link(from)?;
        if let Some(t) = there {
            if t.is_symlink() && fs::read_link(to)? == target {
                return Ok(false);
            }
            self.set_aside(path)?;
        }
        std::os::unix::fs::symlink(target, to)?;
        Ok(true)
    }

    /// Su Windows i collegamenti chiedono permessi speciali: si segnalano tra i non copiati.
    #[cfg(not(unix))]
    fn link(&self, _: &Path, _: &Path, _: Option<fs::Metadata>, _: &str) -> std::io::Result<bool> {
        Err(ErrorKind::Unsupported.into())
    }
}

fn interrupted() -> String {
    tr!("Backup interrotto: quello già copiato resta, la prossima volta riparte da lì.")
}

/// Copia il progetto. Un file che non si legge non ferma gli altri; un disco pieno sì.
pub fn run(project: &Path, stop: &AtomicBool, progress: Progress) -> Result<Report> {
    let s = Settings::load();
    let root = s.root()?;
    let (here, there) = (project.canonicalize()?, root.canonicalize()?);
    if there.starts_with(&here) || here.starts_with(&there) {
        bail!(
            "{}",
            tr!(
                "La cartella dei backup e il progetto sono una dentro l'altra: scegli un altro posto."
            )
        );
    }
    let lock = File::create(paths::config_dir().join("backup.lock"))?;
    if lock.try_lock().is_err() {
        bail!(
            "{}",
            tr!("C'è già un backup in corso: aspetta che finisca.")
        );
    }
    let folder = folder_for(&root, project)?;
    let copy = Copy {
        from: project,
        to: folder.join("files"),
        old: folder.join("versions").join(now().to_string()),
        stop,
    };
    let leave_secrets = is_away(&root) && s.secrets != Some(true);
    let start = identity(project);

    let w = walk(project, &s);
    let mut report = Report {
        folder: folder.clone(),
        ..Report::default()
    };
    // Se intanto qualcosa si sposta (o git riordina i suoi oggetti) si riguarda tutto: quello già copiato
    // non si ricopia.
    for last in [false, false, true] {
        let mut pass = Pass::default();
        copy_all(
            &copy,
            &w,
            &root,
            leave_secrets,
            &mut report,
            &mut pass,
            progress,
        )?;
        // Un progetto sparito non è un progetto vuoto.
        if start.is_none() || identity(project) != start {
            bail!(
                "{}",
                tr!("Il progetto non si trova più: il backup di prima resta com'era.")
            );
        }
        if !last && (!pass.vanished.is_empty() || !w.all_in(&pass.seen)) {
            continue;
        }
        report.failed.extend(pass.unread.iter().map(|f| {
            let name = if f.is_empty() { "." } else { f.as_str() };
            tr!("{name}: non si legge")
        }));
        if pass.vanished.is_empty() {
            put_away(&copy, &pass, leave_secrets);
        } else {
            let gone = pass.vanished.iter();
            report
                .failed
                .extend(gone.map(|path| tr!("{path}: spostato mentre copiavo")));
        }
        break;
    }
    if let Err(e) = save_history(project, &folder) {
        report.failed.push(tr!("cronologia: {e:#}"));
    }
    prune(&folder.join("versions"), leave_secrets);

    let done = Done {
        when: now(),
        failed: report.failed.len(),
        secrets_out: report.secrets_out.len(),
    };
    Settings::change(|s| {
        s.done.insert(project.to_path_buf(), done);
    })?;
    let outcome = if report.failed.is_empty() {
        "ok"
    } else {
        "failed"
    };
    Entry::new(&Git::new(project), "back_up", outcome)
        .about(&tr!("{} file copiati", report.copied))
        .save();
    Ok(report)
}

/// Cosa si è visto in un giro.
#[derive(Default)]
struct Pass {
    /// Tutti i file trovati, e quelli che nel backup devono esserci.
    seen: HashSet<String>,
    kept: HashSet<String>,
    unread: Vec<String>,
    vanished: Vec<String>,
    /// Le cartelle ricreabili rimaste fuori.
    left_out: Vec<String>,
}

fn copy_all(
    copy: &Copy,
    w: &Walk,
    root: &Path,
    leave_secrets: bool,
    report: &mut Report,
    pass: &mut Pass,
    progress: Progress,
) -> Result<()> {
    let stopped = || copy.stop.load(Ordering::Relaxed);
    (report.files, report.failed, report.secrets_out) = Default::default();
    // Prima i rami e il resto, poi gli oggetti di git, letti adesso: un commit fatto durante la copia ha
    // tutto quello che serve.
    for part in ["", ".git/objects"] {
        let mut tree = Tree::default();
        if !part.is_empty() {
            if !copy.from.join(part).is_dir() {
                break;
            }
            tree.folders.push(part.into());
        }
        w.go(part, &mut tree);
        for f in &tree.folders {
            // Dove adesso c'è una cartella prima c'era un file.
            if fs::symlink_metadata(copy.to.join(f)).is_ok_and(|m| !m.is_dir()) {
                let _ = copy.set_aside(f);
            }
            fs::create_dir_all(copy.to.join(f))
                .with_context(|| tr!("Non riesco a scrivere in {}", copy.to.display()))?;
        }
        let total = report.files + tree.items.len();
        for item in &tree.items {
            if stopped() {
                bail!("{}", interrupted());
            }
            report.files += 1;
            progress(report.files, total);
            pass.seen.insert(item.path.clone());
            if leave_secrets && is_secret(&item.path) {
                report.secrets_out.push(item.path.clone());
                continue;
            }
            pass.kept.insert(item.path.clone());
            match copy.one(item) {
                Ok(true) => {
                    report.copied += 1;
                    report.bytes += item.size;
                }
                Ok(false) => {}
                Err(_) if stopped() => bail!("{}", interrupted()),
                Err(e)
                    if e.kind() == ErrorKind::NotFound
                        && copy.from.join(&item.path).symlink_metadata().is_err() =>
                {
                    pass.vanished.push(item.path.clone());
                }
                Err(e) if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) => {
                    bail!("{}", tr!("Non c'è più spazio in {}", root.display()));
                }
                Err(e) => {
                    if !root.is_dir() {
                        bail!(
                            "{}",
                            tr!(
                                "La cartella dei backup non risponde più: {}",
                                root.display()
                            )
                        );
                    }
                    report.failed.push(format!("{}: {e}", item.path));
                }
            }
        }
        pass.unread.append(&mut tree.failed);
        pass.vanished.append(&mut tree.vanished);
        let out = tree.rebuildable.into_iter();
        pass.left_out.extend(out.filter(|r| !w.extra.contains(r)));
    }
    Ok(())
}

/// Quello che nel progetto non c'è più passa tra le versioni di prima. Una cartella che non si è potuta
/// leggere non è vuota: lì non si tocca niente.
fn put_away(copy: &Copy, pass: &Pass, drop_secrets: bool) {
    let all = Walk {
        top: &copy.to,
        tracked: HashSet::new(),
        extra: BTreeSet::new(),
    };
    let mut there = Tree::default();
    all.everything("", &mut there);
    for item in &there.items {
        let under = |list: &[String]| {
            list.iter()
                .any(|u| u.is_empty() || item.path == *u || item.path.starts_with(&format!("{u}/")))
        };
        if pass.kept.contains(&item.path) || under(&pass.unread) {
            continue;
        }
        let path = copy.to.join(&item.path);
        let secret = drop_secrets && is_secret(&item.path);
        // C'è ancora, ma quel disco ne scrive il nome in un altro modo (maiuscole, accenti).
        let still = copy.from.join(&item.path).symlink_metadata().is_ok();
        if still && !secret && !under(&pass.left_out) && !item.path.ends_with(PARTIAL) {
            continue;
        }
        // Una password che non deve stare lì si toglie davvero: nel progetto c'è ancora.
        let gone = item.path.ends_with(PARTIAL) || secret;
        let _ = if gone {
            fs::remove_file(path)
        } else {
            copy.set_aside(&item.path)
        };
    }
    // Dalla più interna: se ne vanno solo quelle vuote che il progetto non ha.
    for dir in there.folders.iter().rev() {
        if !copy.from.join(dir).is_dir() {
            let _ = fs::remove_dir(copy.to.join(dir));
        }
    }
}

impl Walk<'_> {
    /// Riguarda il progetto: non è comparso niente che non fosse in `seen`.
    fn all_in(&self, seen: &HashSet<String>) -> bool {
        let mut now = Tree::default();
        self.go("", &mut now);
        if self.top.join(".git/objects").is_dir() {
            self.go(".git/objects", &mut now);
        }
        now.items.iter().all(|i| seen.contains(&i.path))
    }

    /// Tutto quello che c'è, senza saltare niente.
    fn everything(&self, rel: &str, out: &mut Tree) {
        for item in fs::read_dir(self.top.join(rel))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = item.file_name().to_string_lossy().into_owned();
            if is_noise(&name) && !name.ends_with(PARTIAL) {
                continue;
            }
            let path = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let Ok(meta) = item.metadata() else { continue };
            if meta.is_dir() {
                out.folders.push(path.clone());
                self.everything(&path, out);
            } else {
                out.items.push(Item {
                    path,
                    size: meta.len(),
                    modified: SystemTime::UNIX_EPOCH,
                    link: meta.is_symlink(),
                });
            }
        }
    }
}

/// Via le versioni di oltre 30 giorni fa. La data è nel nome della cartella: si tocca solo quello che
/// ha scritto ghswitch.
fn prune(versions: &Path, drop_secrets: bool) {
    let limit = now().saturating_sub(KEEP.as_secs());
    for item in fs::read_dir(versions).into_iter().flatten().flatten() {
        let Some(when) = item
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u64>().ok())
        else {
            continue;
        };
        if when < limit {
            let _ = fs::remove_dir_all(item.path());
        } else if drop_secrets {
            let mut tree = Tree::default();
            let top = item.path();
            let w = Walk {
                top: &top,
                tracked: HashSet::new(),
                extra: BTreeSet::new(),
            };
            w.everything("", &mut tree);
            for i in tree.items.iter().filter(|i| is_secret(&i.path)) {
                let _ = fs::remove_file(top.join(&i.path));
            }
        }
    }
}

/// Un progetto ha cambiato nome: la sua copia resta la sua.
pub fn moved(from: &Path, to: &Path) {
    if let Some(dir) = folder(from)
        && let Ok(note) = serde_json::to_vec_pretty(&Owner {
            project: to.to_path_buf(),
        })
    {
        let _ = fs::write(dir.join(OWNER), note);
    }
    if file().exists() {
        let _ = Settings::change(|s| {
            if let Some(d) = s.done.remove(from) {
                s.done.insert(to.to_path_buf(), d);
            }
            if let Some(e) = s.extra.remove(from) {
                s.extra.insert(to.to_path_buf(), e);
            }
        });
    }
}

/// La cartella del backup di un progetto, se c'è.
pub fn folder(project: &Path) -> Option<PathBuf> {
    let root = Settings::load().root().ok()?;
    fs::read_dir(&root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|dir| {
            fs::read(dir.join(OWNER))
                .ok()
                .and_then(|b| serde_json::from_slice::<Owner>(&b).ok())
                .is_some_and(|o| o.project == project)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_recognized_from_the_mount_table() {
        let table = "/dev/disk3s1 on / (apfs, local)\n//elena@nas/dati on /Volumes/dati (smbfs, nodev)\n\
                     /dev/disk5s1 on /Volumes/Disco (exfat, local)\n";
        assert!(on_server(table, Path::new("/Volumes/dati/copie")));
        assert!(!on_server(table, Path::new("/Volumes/Disco")));
        assert!(is_away(Path::new(
            "/Users/x/Library/CloudStorage/GoogleDrive-a/Il mio Drive"
        )));
    }
}
