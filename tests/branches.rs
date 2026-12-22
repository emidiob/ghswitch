//! I rami dall'app: crearli, passarci, unirli, eliminarli, senza mai perdere niente di nascosto.
mod common;

use common::TestEnv;
use ghswitch::branches::{Branch, create, delete, list, merge, merge_into, switch};
use std::path::{Path, PathBuf};

/// Un progetto già caricato, con `a.txt` in `main`.
fn project(env: &TestEnv) -> (PathBuf, PathBuf) {
    let bare = env.home.join("server.git");
    env.git(
        &env.home,
        &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    let dir = env.repo("p", Some(bare.to_str().unwrap()));
    // Le funzioni girano nel processo del test: niente hook né identità del computer vero.
    for (k, v) in [
        ("core.hooksPath", "/dev/null"),
        ("user.name", "Elena"),
        ("user.email", "elena@example.com"),
        ("commit.gpgsign", "false"),
    ] {
        env.git(&dir, &["config", k, v]);
    }
    save(env, &dir, "a.txt", "uno\n");
    env.git(&dir, &["push", "-q", "-u", "origin", "main"]);
    (dir, bare)
}

fn save(env: &TestEnv, dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    env.git(dir, &["add", "-f", file]);
    env.git(dir, &["commit", "-q", "-m", file]);
}

fn on(env: &TestEnv, dir: &Path) -> String {
    env.git(dir, &["branch", "--show-current"])
}

fn find(dir: &Path, name: &str) -> Branch {
    let all = list(dir).unwrap().branches;
    all.into_iter().find(|b| b.name == name).unwrap()
}

#[test]
fn create_work_merge_into_main_and_delete() {
    let env = TestEnv::new();
    let (dir, bare) = project(&env);
    std::fs::write(dir.join("bozza.txt"), "resta").unwrap();
    create(&dir, "lavoro").unwrap();
    assert_eq!(on(&env, &dir), "lavoro");
    assert!(create(&dir, "LAVORO").is_err());
    assert!(create(&dir, "due parole").is_err());
    assert!(create(&dir, "-D").is_err());
    save(&env, &dir, "b.txt", "due\n");
    env.git(&dir, &["push", "-q", "-u", "origin", "lavoro"]);

    let l = list(&dir).unwrap();
    assert_eq!(
        (l.current.as_deref(), l.main.as_deref()),
        (Some("lavoro"), Some("main"))
    );
    assert!(!l.offline);
    assert!(delete(&dir, "lavoro", false, true).is_err()); // è quello attuale
    assert_eq!(merge_into(&dir, "main", false).unwrap(), 1);
    assert_eq!(on(&env, &dir), "main");
    assert!(dir.join("b.txt").exists() && dir.join("bozza.txt").exists());

    let b = find(&dir, "lavoro");
    assert_eq!((b.ahead, b.unique, b.online), (0, 0, true));
    delete(&dir, "lavoro", true, false).unwrap();
    assert_eq!(
        env.git(&bare, &["branch", "--format=%(refname:short)"]),
        "main"
    );
    assert_eq!(list(&dir).unwrap().branches.len(), 1);
}

#[test]
fn a_conflict_puts_everything_back() {
    let env = TestEnv::new();
    let (dir, _) = project(&env);
    create(&dir, "lavoro").unwrap();
    save(&env, &dir, "a.txt", "di lavoro\n");
    switch(&dir, "main").unwrap();
    save(&env, &dir, "a.txt", "di main\n");
    let main = env.git(&dir, &["rev-parse", "main"]);
    assert!(
        merge(&dir, "lavoro", false)
            .unwrap_err()
            .to_string()
            .contains("stesse righe")
    );
    assert_eq!(on(&env, &dir), "main");
    switch(&dir, "lavoro").unwrap();
    assert!(merge_into(&dir, "main", false).is_err());
    assert_eq!(on(&env, &dir), "lavoro");
    assert_eq!(env.git(&dir, &["rev-parse", "main"]), main);
    assert_eq!(env.git(&dir, &["status", "--porcelain"]), "");
}

#[test]
fn a_true_merge_keeps_both_sides() {
    let env = TestEnv::new();
    let (dir, _) = project(&env);
    create(&dir, "lavoro").unwrap();
    save(&env, &dir, "b.txt", "b");
    switch(&dir, "main").unwrap();
    save(&env, &dir, "c.txt", "c");
    assert_eq!(merge(&dir, "lavoro", false).unwrap(), 1);
    assert!(dir.join("b.txt").exists() && dir.join("c.txt").exists());
    assert_eq!(
        env.git(&dir, &["log", "-1", "--format=%s"]),
        "Merge branch 'lavoro' into main"
    );
    assert_eq!(merge(&dir, "lavoro", false).unwrap(), 0);
}

#[test]
fn unsaved_and_ignored_files_are_never_overwritten() {
    let env = TestEnv::new();
    let (dir, _) = project(&env);
    create(&dir, "lavoro").unwrap();
    save(&env, &dir, "a.txt", "altro\n");
    save(&env, &dir, ".env", "del ramo");
    switch(&dir, "main").unwrap();
    std::fs::write(dir.join(".git/info/exclude"), ".env\n").unwrap();
    std::fs::write(dir.join(".env"), "mio").unwrap();
    assert!(
        switch(&dir, "lavoro")
            .unwrap_err()
            .to_string()
            .contains(".env")
    );
    assert!(
        merge(&dir, "lavoro", false)
            .unwrap_err()
            .to_string()
            .contains(".env")
    );
    assert_eq!(std::fs::read_to_string(dir.join(".env")).unwrap(), "mio");
    std::fs::remove_file(dir.join(".env")).unwrap();
    std::fs::write(dir.join("a.txt"), "in corso\n").unwrap();
    for e in [
        switch(&dir, "lavoro").unwrap_err(),
        merge(&dir, "lavoro", false).unwrap_err(),
    ] {
        assert!(e.to_string().contains("fai prima il commit"), "{e}");
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("a.txt")).unwrap(),
        "in corso\n"
    );
}

#[test]
fn commits_that_exist_nowhere_else_need_a_yes() {
    let env = TestEnv::new();
    let (dir, _) = project(&env);
    create(&dir, "lavoro").unwrap();
    save(&env, &dir, "b.txt", "b");
    env.git(&dir, &["push", "-q", "-u", "origin", "lavoro"]);
    switch(&dir, "main").unwrap();
    assert_eq!(find(&dir, "lavoro").unique, 1);
    // Anche dal server si perderebbe; solo da qui no: resta online.
    assert!(delete(&dir, "lavoro", true, false).is_err());
    delete(&dir, "lavoro", false, false).unwrap();
    let b = find(&dir, "lavoro");
    assert!(!b.local && b.online && b.ahead == 1);
    switch(&dir, "lavoro").unwrap(); // torna dal server
    assert_eq!(
        env.git(&dir, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/lavoro"
    );
}

#[test]
fn a_downloaded_version_gets_a_branch_with_its_changes() {
    let env = TestEnv::new();
    let (dir, _) = project(&env);
    env.git(&dir, &["tag", "v1"]);
    env.git(&dir, &["checkout", "-q", "v1"]);
    std::fs::write(dir.join("a.txt"), "mia modifica\n").unwrap();
    assert_eq!(list(&dir).unwrap().current, None);
    assert!(merge(&dir, "main", false).is_err());
    save(&env, &dir, "b.txt", "b");
    assert!(
        switch(&dir, "main")
            .unwrap_err()
            .to_string()
            .contains("andrebbero persi")
    );
    create(&dir, "mio").unwrap();
    assert_eq!(on(&env, &dir), "mio");
    assert_eq!(
        std::fs::read_to_string(dir.join("a.txt")).unwrap(),
        "mia modifica\n"
    );
}
