//! Guardare le modifiche, scartarle, tornare indietro e scegliere cosa tenere nei conflitti.
mod common;

use common::TestEnv;
use ghswitch::branches::{create, merge, merge_into, switch};
use ghswitch::changes::{discard, history, look, look_commit, revert, undo_last};
use ghswitch::conflicts::{self, Answer, Part, Pick};
use ghswitch::work::{self, Conflict};
use std::path::{Path, PathBuf};

fn project(env: &TestEnv) -> PathBuf {
    let bare = env.home.join("server.git");
    let bare = bare.to_str().unwrap();
    env.git(&env.home, &["init", "-q", "--bare", "-b", "main", bare]);
    let dir = env.repo("p", Some(bare));
    for (k, v) in [
        ("core.hooksPath", "/dev/null"),
        ("user.name", "Elena"),
        ("user.email", "elena@example.com"),
        ("commit.gpgsign", "false"),
    ] {
        env.git(&dir, &["config", k, v]);
    }
    save(env, &dir, "a.txt", "uno\ndue\ntre\n");
    env.git(&dir, &["push", "-q", "-u", "origin", "main"]);
    dir
}

fn save(env: &TestEnv, dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    env.git(dir, &["add", "-f", file]);
    env.git(dir, &["commit", "-q", "-m", file]);
}

fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap()
}

fn lines(diff: &ghswitch::changes::Diff, file: &str) -> String {
    let f = diff.files.iter().find(|f| f.path == file).unwrap();
    f.lines
        .iter()
        .map(|l| format!("{}{}|", l.kind, l.text))
        .collect()
}

fn head(env: &TestEnv, dir: &Path) -> String {
    env.git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn looks_at_every_kind_of_change() {
    let env = TestEnv::new();
    let dir = project(&env);
    std::fs::write(dir.join("a.txt"), "uno\nDUE\ntre\n").unwrap();
    assert_eq!(
        lines(&look(&dir, "a.txt").unwrap(), "a.txt"),
        " uno|-due|+DUE| tre|"
    );
    std::fs::create_dir_all(dir.join("nuova/dentro")).unwrap();
    std::fs::write(dir.join("nuova/dentro/però \"x\".txt"), "ciao\n").unwrap();
    std::fs::write(dir.join("nuova/foto.png"), b"\0\x01").unwrap();
    let d = look(&dir, "nuova/").unwrap();
    assert_eq!(d.files.len(), 2);
    assert_eq!(lines(&d, "nuova/dentro/però \"x\".txt"), "+ciao|");
    assert!(
        d.files
            .iter()
            .any(|f| f.path == "nuova/foto.png" && f.binary)
    );
    // Già preparato con `git add`, e con un nome che per git sarebbe un modello.
    std::fs::write(dir.join("[a].txt"), "x\n").unwrap();
    env.git(&dir, &["add", "[[]a].txt"]);
    assert_eq!(lines(&look(&dir, "[a].txt").unwrap(), "[a].txt"), "+x|");
    std::fs::remove_file(dir.join("a.txt")).unwrap();
    assert_eq!(
        lines(&look(&dir, "a.txt").unwrap(), "a.txt"),
        "-uno|-due|-tre|"
    );
    // Un progetto senza ancora nessun commit.
    let empty = env.repo("vuoto", None);
    std::fs::write(empty.join("b"), "b\n").unwrap();
    env.git(&empty, &["add", "b"]);
    assert_eq!(lines(&look(&empty, "b").unwrap(), "b"), "+b|");
}

#[test]
fn discarded_files_are_kept_aside_and_the_others_stay() {
    let env = TestEnv::new();
    let dir = project(&env);
    save(&env, &dir, "b.txt", "b\n");
    save(&env, &dir, "c.txt", "c\n");
    let bin = env.home.join("cestino");
    std::fs::create_dir(&bin).unwrap();
    let keep = |p: &Path| -> anyhow::Result<()> {
        std::fs::rename(p, bin.join(p.file_name().unwrap()))?;
        Ok(())
    };
    std::fs::write(dir.join("a.txt"), "mio\n").unwrap();
    env.git(&dir, &["add", "a.txt"]);
    std::fs::remove_file(dir.join("b.txt")).unwrap();
    std::fs::write(dir.join("c.txt"), "resta\n").unwrap();
    std::fs::write(dir.join("n.txt"), "n\n").unwrap();
    std::fs::write(dir.join("m.txt"), "m\n").unwrap();
    env.git(&dir, &["add", "m.txt"]);
    env.git(&dir, &["rm", "-q", "--cached", "c.txt"]);

    let files = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    // Se un nome non torna non si tocca niente.
    assert!(discard(&dir, &files(&["a.txt", "zzz"]), keep).is_err());
    assert_eq!(read(&dir, "a.txt"), "mio\n");
    // Se non si riesce a metterlo al sicuro, il file resta.
    let no = |_: &Path| -> anyhow::Result<()> { anyhow::bail!("no") };
    assert!(discard(&dir, &files(&["a.txt"]), no).is_err());
    assert_eq!(read(&dir, "a.txt"), "mio\n");

    discard(
        &dir,
        &files(&["a.txt", "b.txt", "c.txt", "n.txt", "m.txt"]),
        keep,
    )
    .unwrap();
    assert_eq!(read(&dir, "a.txt"), "uno\ndue\ntre\n");
    assert_eq!(read(&dir, "b.txt"), "b\n");
    assert_eq!(read(&dir, "c.txt"), "resta\n");
    assert_eq!(env.git(&dir, &["status", "--porcelain"]), " M c.txt");
    assert_eq!(read(&bin, "a.txt"), "mio\n");
    assert!(bin.join("n.txt").exists() && bin.join("m.txt").exists());
}

#[test]
fn history_undo_and_revert() {
    let env = TestEnv::new();
    let dir = project(&env);
    save(&env, &dir, "b.txt", "b\n");
    let h = history(&dir).unwrap();
    let seen: Vec<_> = h.iter().map(|c| (c.title.as_str(), c.online)).collect();
    assert_eq!(seen, [("b.txt", false), ("a.txt", true)]);
    assert_eq!(lines(&look_commit(&dir, &h[0].id).unwrap(), "b.txt"), "+b|");
    assert_eq!(look_commit(&dir, &h[1].id).unwrap().files.len(), 1);
    assert!(look_commit(&dir, "--output=x").is_err());

    // L'ultimo, non caricato: il file resta, il messaggio torna.
    assert!(undo_last(&dir, &h[1].id).is_err());
    assert_eq!(undo_last(&dir, &h[0].id).unwrap(), "b.txt");
    assert_eq!(head(&env, &dir), h[1].id);
    assert_eq!(read(&dir, "b.txt"), "b\n");
    // Quello già sul server non si toglie.
    assert!(undo_last(&dir, &h[1].id).is_err());

    // Con modifiche in sospeso non si annulla; senza, nasce un commit contrario.
    assert!(revert(&dir, &h[1].id).is_err());
    env.git(&dir, &["commit", "-q", "-m", "b"]);
    revert(&dir, &h[1].id).unwrap();
    assert!(!dir.join("a.txt").exists() && dir.join("b.txt").exists());
    assert!(history(&dir).unwrap()[0].title.starts_with("Revert"));
    let before = head(&env, &dir);
    assert!(revert(&dir, &h[1].id).is_err()); // già annullato
    assert_eq!(head(&env, &dir), before);
    assert_eq!(env.git(&dir, &["status", "--porcelain"]), "");
    assert!(
        !work::status(&ghswitch::git::Git::new(&dir))
            .unwrap()
            .merging
    );

    // Il primo commit di un progetto.
    let new = env.repo("nuovo", None);
    save(&env, &new, "x", "x");
    undo_last(&new, &head(&env, &new)).unwrap();
    assert!(history(&new).unwrap().is_empty());
    assert_eq!(read(&new, "x"), "x");
}

#[test]
fn a_revert_that_conflicts_changes_nothing() {
    let env = TestEnv::new();
    let dir = project(&env);
    save(&env, &dir, "a.txt", "uno\nB\ntre\n");
    let id = head(&env, &dir);
    save(&env, &dir, "a.txt", "uno\nC\ntre\n");
    assert!(revert(&dir, &id).is_err());
    assert_eq!(read(&dir, "a.txt"), "uno\nC\ntre\n");
    assert_eq!(env.git(&dir, &["status", "--porcelain"]), "");
    assert!(work::pull(&dir, false).is_ok()); // niente resta a metà
}

#[test]
fn an_undone_merge_never_loses_commits() {
    let env = TestEnv::new();
    let dir = project(&env);
    create(&dir, "lavoro").unwrap();
    save(&env, &dir, "b.txt", "b\n");
    switch(&dir, "main").unwrap();
    save(&env, &dir, "c.txt", "c\n");
    let before = head(&env, &dir);
    merge(&dir, "lavoro", false).unwrap();
    undo_last(&dir, &head(&env, &dir)).unwrap();
    assert_eq!(head(&env, &dir), before);
    assert!(!dir.join("b.txt").exists());
    merge(&dir, "lavoro", false).unwrap();
    env.git(&dir, &["branch", "-D", "lavoro"]);
    assert!(undo_last(&dir, &head(&env, &dir)).is_err());
}

/// `main` e `lavoro` cambiano le stesse righe in due punti, un file eliminato e un'immagine.
fn clash(env: &TestEnv) -> PathBuf {
    let dir = project(env);
    let text = |a: &str, b: &str| format!("{a}\n1\n2\n3\n4\n5\n6\n7\n8\n{b}\n");
    save(env, &dir, "t.txt", &text("a", "b"));
    save(env, &dir, "via.txt", "via\n");
    save(env, &dir, "foto.png", "\0vecchia");
    env.git(&dir, &["push", "-q"]);
    create(&dir, "lavoro").unwrap();
    save(env, &dir, "t.txt", &text("loro-a", "loro-b"));
    save(env, &dir, "via.txt", "cambiato\n");
    save(env, &dir, "foto.png", "\0loro");
    switch(&dir, "main").unwrap();
    save(env, &dir, "t.txt", &text("mio-a", "mio-b"));
    env.git(&dir, &["rm", "-q", "via.txt"]);
    env.git(&dir, &["commit", "-q", "-m", "via"]);
    save(env, &dir, "foto.png", "\0mio");
    dir
}

#[test]
fn a_conflict_is_solved_piece_by_piece() {
    let env = TestEnv::new();
    let dir = clash(&env);
    let e = merge(&dir, "lavoro", false).unwrap_err();
    assert_eq!(e.downcast_ref::<Conflict>().unwrap().files, 3);
    assert!(conflicts::list(&dir).is_err()); // rimesso com'era
    merge(&dir, "lavoro", true).unwrap_err();
    assert!(merge(&dir, "lavoro", true).is_err()); // una alla volta

    let all = conflicts::list(&dir).unwrap();
    let names: Vec<_> = all.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(names, ["foto.png", "t.txt", "via.txt"]);
    assert!(all[0].parts.is_none());
    assert!(all[2].mine_gone && !all[2].theirs_gone);
    let parts = all[1].parts.clone().unwrap();
    assert_eq!(
        parts[0],
        Part::Choice {
            mine: "mio-a\n".into(),
            theirs: "loro-a\n".into()
        }
    );
    assert!(!all[1].edited);

    let pick = |p: &[Pick]| conflicts::resolve(&dir, "t.txt", &Answer::Parts(p.to_vec()));
    assert!(pick(&[Pick::Mine]).is_err());
    assert!(conflicts::finish(&dir).is_err());
    pick(&[Pick::Both, Pick::Theirs]).unwrap();
    assert_eq!(
        read(&dir, "t.txt"),
        "mio-a\nloro-a\n1\n2\n3\n4\n5\n6\n7\n8\nloro-b\n"
    );
    conflicts::resolve(&dir, "foto.png", &Answer::Theirs).unwrap();
    assert_eq!(read(&dir, "foto.png"), "\0loro");
    conflicts::resolve(&dir, "via.txt", &Answer::Mine).unwrap();
    assert!(!dir.join("via.txt").exists());
    assert!(conflicts::list(&dir).unwrap().is_empty());
    conflicts::finish(&dir).unwrap();
    assert_eq!(env.git(&dir, &["status", "--porcelain"]), "");
    let message = env.git(&dir, &["log", "-1", "--format=%B"]);
    assert_eq!(message, "Merge branch 'lavoro' into main");
    assert!(history(&dir).unwrap()[0].merge);
}

#[test]
fn a_conflict_can_be_abandoned_or_fixed_in_an_editor() {
    let env = TestEnv::new();
    let dir = clash(&env);
    let before = head(&env, &dir);
    merge(&dir, "lavoro", true).unwrap_err();
    conflicts::resolve(&dir, "foto.png", &Answer::Mine).unwrap();
    conflicts::abort(&dir).unwrap();
    assert_eq!(head(&env, &dir), before);
    assert_eq!(env.git(&dir, &["status", "--porcelain"]), "");
    assert_eq!(read(&dir, "foto.png"), "\0mio");

    // Da `lavoro` verso `main`: senza `keep` si torna al ramo di prima, con `keep` si resta lì.
    switch(&dir, "lavoro").unwrap();
    let on = || env.git(&dir, &["branch", "--show-current"]);
    merge_into(&dir, "main", false).unwrap_err();
    assert_eq!(on(), "lavoro");
    merge_into(&dir, "main", true).unwrap_err();
    assert_eq!(on(), "main");
    std::fs::write(dir.join("t.txt"), "a mano\n").unwrap();
    assert!(conflicts::list(&dir).unwrap()[1].edited);
    conflicts::resolve(&dir, "t.txt", &Answer::Disk).unwrap();
    conflicts::resolve(&dir, "foto.png", &Answer::Mine).unwrap();
    conflicts::resolve(&dir, "via.txt", &Answer::Theirs).unwrap();
    conflicts::finish(&dir).unwrap();
    assert_eq!(read(&dir, "t.txt"), "a mano\n");
    assert_eq!(read(&dir, "via.txt"), "cambiato\n");
}
