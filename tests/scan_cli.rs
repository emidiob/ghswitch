//! `ghswitch scan` (solo rapporto) e le sorgenti di scansione, su repo veri in un ambiente isolato.
mod common;

use common::TestEnv;
use ghswitch::scan::Kind;
use ghswitch::scan::source::{PushRef, Target, parse_pre_push_stdin, scan};
use predicates::prelude::*;
use std::path::{Path, PathBuf};

const ZERO: &str = "0000000000000000000000000000000000000000";

/// Valori finti costruiti a runtime: il sorgente non contiene segreti dall'aspetto vero.
fn fake_secret() -> String {
    format!("{}{}", "ghp_", &"A1b2C3d4E5".repeat(4)[..36])
}

fn secret_file() -> String {
    format!("{{\"token\": \"{}\"}}\n", fake_secret())
}

fn write(dir: &Path, rel: &str, content: impl AsRef<[u8]>) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

fn commit(env: &TestEnv, dir: &Path, msg: &str) {
    env.git(
        dir,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-q",
            "-m",
            msg,
        ],
    );
}

/// Repo con un commit iniziale pulito.
fn clean_repo(env: &TestEnv, name: &str) -> PathBuf {
    let dir = env.repo(name, None);
    write(&dir, "README.txt", "ciao\n");
    env.git(&dir, &["add", "."]);
    commit(env, &dir, "iniziale");
    dir
}

/// Repo con upstream verso un bare `file://`, già pubblicato (`main` allineato).
fn repo_with_upstream(env: &TestEnv, name: &str) -> PathBuf {
    let bare = env.work.join(format!("{name}.git"));
    std::fs::create_dir_all(&bare).unwrap();
    env.git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    let dir = clean_repo(env, name);
    env.git(
        &dir,
        &[
            "remote",
            "add",
            "origin",
            &format!("file://{}", bare.display()),
        ],
    );
    env.git(&dir, &["push", "-q", "-u", "origin", "main"]);
    dir
}

#[test]
fn staged_file_with_a_space_is_reported_with_masked_value() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(&dir, "config/my settings.json", secret_file());
    env.git(&dir, &["add", "."]);

    let out = env.cmd().current_dir(&dir).arg("scan").assert().code(1);
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(
        text.contains("config/my settings.json\n  riga 1 · token GitHub · ghp_"),
        "{text}"
    );
    assert!(text.contains("Trovato 1 problema in 1 file."), "{text}");
    assert!(
        !text.contains(&fake_secret()),
        "il valore non va mai stampato intero: {text}"
    );
}

#[test]
fn modified_but_not_staged_file_is_not_reported() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(&dir, "a.txt", "pulito\n");
    env.git(&dir, &["add", "."]);
    // Il working tree ha un segreto, l'indice no: conta l'indice.
    write(&dir, "a.txt", secret_file());
    write(&dir, "untracked.txt", secret_file());

    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .code(0)
        .stdout("Nessun problema trovato.\n");
}

#[test]
fn staged_content_is_what_the_index_holds() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(&dir, "a.txt", secret_file());
    env.git(&dir, &["add", "."]);
    // Dopo `add` il file viene ripulito, ma nell'indice il segreto c'è ancora.
    write(&dir, "a.txt", "pulito\n");

    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .code(1)
        .stdout(predicate::str::contains("a.txt"));
}

#[test]
fn accented_and_odd_paths_round_trip() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(&dir, "Perché così/.env", secret_file());
    write(&dir, "\"virgolette\" e #.txt", secret_file());
    env.git(&dir, &["add", "."]);

    let out = env.cmd().current_dir(&dir).arg("scan").assert().code(1);
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(
        text.contains("\nPerché così/.env\n") || text.starts_with("Perché così/.env\n"),
        "{text}"
    );
    assert!(text.contains("\"virgolette\" e #.txt\n"), "{text}");
    // `.env` per nome + segreto nel contenuto
    assert!(text.contains("file sospetto per nome"), "{text}");
}

#[test]
fn all_finds_an_already_committed_secret_from_a_subdirectory() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(
        &dir,
        "src/vecchio.js",
        format!("const k = '{}';\n", fake_secret()),
    );
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "segreto");

    // Da una sottocartella i percorsi restano quelli dalla radice del repo.
    env.cmd()
        .current_dir(dir.join("src"))
        .args(["scan", "--all"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains(
            "src/vecchio.js\n  riga 1 · token GitHub",
        ));
}

#[test]
fn unpushed_commit_on_a_branch_with_upstream_is_found_and_pushed_one_is_not() {
    let env = TestEnv::new();
    let dir = repo_with_upstream(&env, "p");
    // Già pubblicato: un segreto nel primo commit non deve comparire.
    env.cmd().current_dir(&dir).arg("scan").assert().code(0);

    write(&dir, "nuovo.txt", secret_file());
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "non caricato");
    // Ripulito nel commit successivo: la storia lo contiene ancora.
    env.git(&dir, &["rm", "-q", "nuovo.txt"]);
    commit(&env, &dir, "tolto");

    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .code(1)
        .stdout(predicate::str::contains(
            "nuovo.txt\n  riga 1 · token GitHub",
        ));

    env.git(&dir, &["push", "-q"]);
    env.cmd().current_dir(&dir).arg("scan").assert().code(0);
}

#[test]
fn unpushed_branch_without_upstream_is_scanned() {
    let env = TestEnv::new();
    let dir = repo_with_upstream(&env, "p");
    env.git(&dir, &["switch", "-q", "-c", "feature"]);
    write(&dir, "f.txt", secret_file());
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "f");
    env.git(&dir, &["switch", "-q", "main"]);

    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .code(1)
        .stdout(predicate::str::contains("f.txt"));
}

#[test]
fn review_file_only_when_added() {
    let env = TestEnv::new();
    let dir = repo_with_upstream(&env, "p");
    write(&dir, "docs/manuale.pdf", "%PDF-1.4 finto\n");
    env.git(&dir, &["add", "."]);

    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .code(1)
        .stdout(predicate::str::contains(
            "docs/manuale.pdf\n  file da controllare",
        ));

    commit(&env, &dir, "pdf");
    env.git(&dir, &["push", "-q"]);
    // Modificato e preparato: non è più "aggiunto".
    write(&dir, "docs/manuale.pdf", "%PDF-1.4 finto, rivisto\n");
    env.git(&dir, &["add", "."]);
    env.cmd().current_dir(&dir).arg("scan").assert().code(0);
}

#[test]
fn ai_files_and_hint_for_gitignore() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(&dir, "CLAUDE.md", "note\n");
    env.git(&dir, &["add", "."]);

    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .code(1)
        .stdout(predicate::str::contains("CLAUDE.md\n  file per le AI"))
        .stdout(predicate::str::contains(
            "aggiungi a .gitignore:\n  CLAUDE.md\n",
        ));
}

#[test]
fn binary_files_are_reported_by_name_only_when_added() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(&dir, "dati.bin", [0u8, 1, 2, 255, 0]);
    env.git(&dir, &["add", "."]);

    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains("dati.bin\n  file binario"));
}

#[test]
fn large_files_are_reported_by_name_and_non_utf8_content_is_still_scanned() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(&dir, "grande.txt", vec![b'a'; 1024 * 1024 + 1]);
    // Latin-1 (non UTF-8) con un segreto: i byte arrivano grezzi, la riga si legge comunque.
    let mut latin1 = b"caff\xe8 ".to_vec();
    latin1.extend_from_slice(secret_file().as_bytes());
    write(&dir, "vecchio.txt", latin1);
    env.git(&dir, &["add", "."]);

    let out = env.cmd().current_dir(&dir).arg("scan").assert().code(1);
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(text.contains("grande.txt\n  file molto grande"), "{text}");
    assert!(
        text.contains("vecchio.txt\n  riga 1 · token GitHub"),
        "{text}"
    );
}

#[test]
fn approved_fingerprint_and_path_disappear() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(&dir, "a.txt", format!("x = '{}'\n", fake_secret()));
    write(&dir, "CLAUDE.md", "note\n");
    env.git(&dir, &["add", "."]);

    let first = env
        .cmd()
        .current_dir(&dir)
        .arg("scan")
        .env("GHSWITCH_TEST_ANSWERS", "0;0")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&first.stdout).contains("CLAUDE.md"));

    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .code(0)
        .stdout("Nessun problema trovato.\n");
}

#[test]
fn clean_repo_exits_zero_and_non_repo_exits_one() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .code(0)
        .stdout("Nessun problema trovato.\n");

    env.cmd()
        .current_dir(&env.work)
        .arg("scan")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("Non sei in un progetto git"));
}

#[test]
fn repo_without_commits_scans_the_index() {
    let env = TestEnv::new();
    let dir = env.repo("vuoto", None);
    env.cmd().current_dir(&dir).arg("scan").assert().code(0);
    write(&dir, "k.txt", secret_file());
    env.git(&dir, &["add", "."]);
    env.cmd()
        .current_dir(&dir)
        .arg("scan")
        .assert()
        .code(1)
        .stdout(predicate::str::contains("k.txt"));
    env.cmd()
        .current_dir(&dir)
        .args(["scan", "--all"])
        .assert()
        .code(1);
}

#[test]
fn git_index_file_is_respected() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    write(&dir, "alt.txt", secret_file());
    let alt_index = env.work.join("indice-alternativo");
    let mut add = std::process::Command::new("git");
    add.arg("-C")
        .arg(&dir)
        .args(["add", "alt.txt"])
        .env("GIT_INDEX_FILE", &alt_index);
    let status = add
        .env("HOME", &env.home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", &env.gitconfig)
        .status()
        .unwrap();
    assert!(status.success());

    // Indice normale: niente. Indice alternativo: il segreto.
    env.cmd().current_dir(&dir).arg("scan").assert().code(0);
    env.cmd()
        .current_dir(&dir)
        .env("GIT_INDEX_FILE", &alt_index)
        .arg("scan")
        .assert()
        .code(1)
        .stdout(predicate::str::contains("alt.txt"));
}

// ------------------------------------------------------------ sorgenti (libreria)

fn push_ref(env: &TestEnv, dir: &Path, remote_sha: &str) -> PushRef {
    PushRef {
        local_sha: env.git(dir, &["rev-parse", "HEAD"]),
        remote_sha: remote_sha.to_string(),
        remote_ref: "refs/heads/main".to_string(),
        remote: None,
    }
}

#[test]
fn push_target_new_branch_scans_commits_not_on_any_remote() {
    let env = TestEnv::new();
    let dir = repo_with_upstream(&env, "p");
    let pushed = env.git(&dir, &["rev-parse", "HEAD"]);
    write(&dir, "x.txt", secret_file());
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "con segreto");

    let git = env.git_at(&dir);
    // branch nuovo (remote a zero): tutto ciò che nessun remote ha
    let found = scan(&git, &Target::Push(vec![push_ref(&env, &dir, ZERO)])).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, "x.txt");
    assert!(matches!(found[0].kind, Kind::Secret("github")));
    // branch esistente: solo il range remote..locale
    let found = scan(&git, &Target::Push(vec![push_ref(&env, &dir, &pushed)])).unwrap();
    assert_eq!(found.len(), 1);
    // un remote_sha sconosciuto a questo repo (force push): ricade su "nessun remote"
    let found = scan(
        &git,
        &Target::Push(vec![push_ref(&env, &dir, &"9".repeat(40))]),
    )
    .unwrap();
    assert_eq!(found.len(), 1);
}

#[test]
fn push_target_dedupes_same_blob_across_commits_and_scans_root_commit() {
    let env = TestEnv::new();
    let dir = env.repo("p", None);
    write(&dir, "a.txt", secret_file());
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "radice");
    write(&dir, "b.txt", "altro\n");
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "due");
    // lo stesso percorso e contenuto riappare dopo una modifica e un ritorno indietro
    write(&dir, "a.txt", "diverso\n");
    env.git(&dir, &["commit", "-qam", "x", "--author=T <t@e.it>"]);
    write(&dir, "a.txt", secret_file());
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "ritorno");

    let git = env.git_at(&dir);
    let found = scan(&git, &Target::Push(vec![push_ref(&env, &dir, ZERO)])).unwrap();
    let secrets: Vec<_> = found
        .iter()
        .filter(|f| matches!(f.kind, Kind::Secret(_)))
        .collect();
    assert_eq!(secrets.len(), 1, "{found:?}");
}

#[test]
fn pre_push_stdin_new_branch_and_deletion() {
    let a = "a".repeat(40);
    let input = format!(
        "refs/heads/nuovo {a} refs/heads/nuovo {ZERO}\n(delete) {ZERO} refs/heads/vecchio {a}\n"
    );
    let refs = parse_pre_push_stdin(&input);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].remote_sha, ZERO);
    assert_eq!(refs[0].remote_ref, "refs/heads/nuovo");
}

#[test]
fn force_push_with_a_remote_sha_that_is_not_an_ancestor_scans_only_the_new_commits() {
    let env = TestEnv::new();
    let dir = repo_with_upstream(&env, "p");
    let base = env.git(&dir, &["rev-parse", "HEAD"]);
    // Il remote ha un commit (con un segreto) che qui esiste ma non è un antenato del nuovo.
    write(&dir, "remoto.txt", secret_file());
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "sul remote");
    let remote_tip = env.git(&dir, &["rev-parse", "HEAD"]);
    env.git(&dir, &["reset", "-q", "--hard", &base]);
    write(&dir, "nuovo.txt", secret_file());
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "riscritto");

    let git = env.git_at(&dir);
    let found = scan(&git, &Target::Push(vec![push_ref(&env, &dir, &remote_tip)])).unwrap();
    let paths: Vec<&str> = found.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, vec!["nuovo.txt"], "{found:?}");
}

#[test]
fn push_deletions_and_non_commit_tags_yield_nothing_and_do_not_fail() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    let git = env.git_at(&dir);
    let head = env.git(&dir, &["rev-parse", "HEAD"]);

    // Cancellazione dallo stdin di pre-push: saltata dal parser.
    let refs = parse_pre_push_stdin(&format!("(delete) {ZERO} refs/heads/x {head}\n"));
    assert!(scan(&git, &Target::Push(refs)).unwrap().is_empty());
    // Anche costruita a mano.
    let deletion = PushRef {
        local_sha: ZERO.into(),
        remote_sha: head.clone(),
        remote_ref: "refs/heads/x".into(),
        remote: None,
    };
    assert!(
        scan(&git, &Target::Push(vec![deletion]))
            .unwrap()
            .is_empty()
    );

    // Tag annotato su un albero e su un blob: niente commit, nessun errore.
    for obj in ["HEAD^{tree}", "HEAD:README.txt"] {
        env.git(
            &dir,
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@e.it",
                "tag",
                "-a",
                "-m",
                "m",
                "-f",
                "strano",
                obj,
            ],
        );
        let tag_sha = env.git(&dir, &["rev-parse", "strano"]);
        let r = PushRef {
            local_sha: tag_sha,
            remote_sha: ZERO.into(),
            remote_ref: "refs/tags/strano".into(),
            remote: None,
        };
        assert!(scan(&git, &Target::Push(vec![r])).unwrap().is_empty());
    }
    // Un tag annotato su un commit invece si segue.
    write(&dir, "t.txt", secret_file());
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "t");
    env.git(
        &dir,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@e.it",
            "tag",
            "-a",
            "-m",
            "m",
            "v1",
        ],
    );
    let r = PushRef {
        local_sha: env.git(&dir, &["rev-parse", "v1"]),
        remote_sha: ZERO.into(),
        remote_ref: "refs/tags/v1".into(),
        remote: None,
    };
    assert_eq!(scan(&git, &Target::Push(vec![r])).unwrap().len(), 1);
}

#[test]
fn type_changes_are_scanned_and_newline_in_a_filename_is_escaped() {
    let env = TestEnv::new();
    let dir = clean_repo(&env, "p");
    // File → symlink con un segreto come destinazione (modifica di tipo, `T`).
    write(&dir, "link", "normale\n");
    env.git(&dir, &["add", "."]);
    commit(&env, &dir, "file");
    std::fs::remove_file(dir.join("link")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(format!("../{}", fake_secret()), dir.join("link")).unwrap();
    write(&dir, "a\nb.txt", secret_file());
    env.git(&dir, &["add", "-A"]);

    let out = env.cmd().current_dir(&dir).arg("scan").assert().code(1);
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(
        text.contains("a\\nb.txt\n  riga 1 · token GitHub"),
        "{text}"
    );
    #[cfg(unix)]
    assert!(text.contains("link\n  riga 1 · token GitHub"), "{text}");
}
