//! Decisioni interattive del controllo segreti al commit, al push e con `ghswitch scan`
//! (risposte con `GHSWITCH_TEST_ANSWERS`), su repo veri in un ambiente isolato.
mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use std::path::{Path, PathBuf};
use std::process::Output;

/// Valori finti costruiti a runtime: il sorgente non contiene segreti dall'aspetto vero.
fn fake_secret() -> String {
    format!("{}{}", "ghp_", &"A1b2C3d4E5".repeat(4)[..36])
}

fn secret_line() -> String {
    format!("TOKEN={}\n", fake_secret())
}

fn write(dir: &Path, rel: &str, content: impl AsRef<[u8]>) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

/// Un account predefinito e `setup --yes`: gli hook di ghswitch sono attivi.
fn installed() -> TestEnv {
    let env = TestEnv::new();
    env.seed_accounts(
        &[Account {
            name: "personale".into(),
            login: "elenab".into(),
            commit_name: "Test".into(),
            commit_email: "test@example.com".into(),
            owners: vec!["elenab".into()],
        }],
        Some("personale"),
    );
    env.cmd().args(["setup", "--yes"]).assert().success();
    env
}

/// Repo con identità locale già giusta e un primo commit pulito.
fn repo(env: &TestEnv, name: &str) -> PathBuf {
    let dir = env.repo(name, None);
    env.git(&dir, &["config", "user.name", "Test"]);
    env.git(&dir, &["config", "user.email", "test@example.com"]);
    write(&dir, "README.txt", "ciao\n");
    env.git(&dir, &["add", "."]);
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "iniziale"]);
    dir
}

/// Come `repo`, con `origin` verso un bare `file://` già allineato.
fn repo_with_remote(env: &TestEnv, name: &str) -> (PathBuf, PathBuf) {
    let bare = env.work.join(format!("{name}.git"));
    std::fs::create_dir_all(&bare).unwrap();
    env.git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    let dir = repo(env, name);
    env.git(
        &dir,
        &[
            "remote",
            "add",
            "origin",
            &format!("file://{}", bare.display()),
        ],
    );
    env.git(&dir, &["push", "-q", "--no-verify", "-u", "origin", "main"]);
    (dir, bare)
}

fn run(env: &TestEnv, dir: &Path, args: &[&str], answers: &str) -> Output {
    env.git_stdin_env(dir, args, "", &[("GHSWITCH_TEST_ANSWERS", answers)])
}

fn commit(env: &TestEnv, dir: &Path, answers: &str) -> Output {
    run(env, dir, &["commit", "-q", "-m", "prova"], answers)
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn assert_ok(o: &Output) {
    assert!(o.status.success(), "fallito: {}", stderr(o));
    assert!(!stderr(o).contains("panicked"), "{}", stderr(o));
}

fn assert_failed(o: &Output) {
    assert!(!o.status.success(), "doveva fallire");
    assert!(!stderr(o).contains("panicked"), "{}", stderr(o));
}

/// File nell'albero di `rev`, separati con `-z` (nomi intatti).
fn tree(env: &TestEnv, dir: &Path, rev: &str) -> Vec<String> {
    z_list(&env.git(dir, &["ls-tree", "-r", "-z", "--name-only", rev]))
}

fn index(env: &TestEnv, dir: &Path) -> Vec<String> {
    z_list(&env.git(dir, &["ls-files", "-z"]))
}

/// File non tracciati e non ignorati.
fn untracked(env: &TestEnv, dir: &Path) -> Vec<String> {
    z_list(&env.git(dir, &["ls-files", "-z", "--others", "--exclude-standard"]))
}

fn z_list(s: &str) -> Vec<String> {
    s.split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

fn gitignore(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(".gitignore")).unwrap_or_default()
}

// ---------------------------------------------------------------- commit

#[test]
fn commit_untrack_env_file() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, ".env", secret_line());
    write(&dir, "a.txt", "pulito\n");
    env.git(&dir, &["add", ".env", "a.txt"]);

    let o = commit(&env, &dir, "1");
    assert_ok(&o);
    let head = tree(&env, &dir, "HEAD");
    assert!(head.contains(&"a.txt".to_string()), "{head:?}");
    assert!(!head.contains(&".env".to_string()), "{head:?}");
    assert!(!index(&env, &dir).contains(&".env".to_string()));
    assert!(dir.join(".env").is_file(), "il file resta sul disco");
    assert!(
        gitignore(&dir).lines().any(|l| l == "/.env"),
        "{}",
        gitignore(&dir)
    );
    // .gitignore è solo nel working tree: non fa parte del commit, e l'utente lo sa.
    assert!(!head.contains(&".gitignore".to_string()));
    assert_eq!(untracked(&env, &dir), vec![".gitignore".to_string()]);
    assert!(stderr(&o).contains(".gitignore"), "{}", stderr(&o));
}

#[test]
fn commit_untrack_with_only_paths_also_leaves_the_real_index() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, ".env", secret_line());
    env.git(&dir, &["add", ".env"]);
    write(&dir, "README.txt", "ciao di nuovo\n");

    // `git commit <percorsi>`: git usa un indice temporaneo (next-index-*.lock).
    let o = run(
        &env,
        &dir,
        &["commit", "-q", "-m", "solo percorsi", "README.txt", ".env"],
        "1",
    );
    assert_ok(&o);
    assert!(!tree(&env, &dir, "HEAD").contains(&".env".to_string()));
    assert!(
        !index(&env, &dir).contains(&".env".to_string()),
        "il file non deve restare nell'indice vero"
    );
    assert!(dir.join(".env").is_file());
    // Il commit successivo non lo ripropone.
    write(&dir, "b.txt", "b\n");
    env.git(&dir, &["add", "b.txt"]);
    assert_ok(&commit(&env, &dir, ""));
    assert!(!tree(&env, &dir, "HEAD").contains(&".env".to_string()));
}

#[test]
fn commit_untrack_with_all_flag() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "config.js", "x = 1\n");
    env.git(&dir, &["add", "config.js"]);
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "config"]);
    write(&dir, "config.js", secret_line());

    assert_ok(&run(
        &env,
        &dir,
        &["commit", "-q", "-a", "-m", "tutto"],
        "1",
    ));
    assert!(!tree(&env, &dir, "HEAD").contains(&"config.js".to_string()));
    assert!(!index(&env, &dir).contains(&"config.js".to_string()));
    assert_eq!(
        std::fs::read_to_string(dir.join("config.js")).unwrap(),
        secret_line()
    );
}

#[test]
fn commit_publish_remembers() {
    let env = installed();
    let dir = repo(&env, "p");
    write(
        &dir,
        "config.js",
        format!("const t = \"{}\";\n", fake_secret()),
    );
    env.git(&dir, &["add", "config.js"]);
    let o = commit(&env, &dir, "0");
    assert_ok(&o);
    assert!(tree(&env, &dir, "HEAD").contains(&"config.js".to_string()));
    let rules = std::fs::read_to_string(env.config_dir.join("rules.json")).unwrap();
    assert!(!rules.contains(&fake_secret()), "mai il valore in chiaro");
    assert!(untracked(&env, &dir).is_empty(), "niente nel progetto");

    // Stesso valore, file cambiato: nessuna domanda.
    write(
        &dir,
        "config.js",
        format!("// altro\nconst t = \"{}\";\n", fake_secret()),
    );
    env.git(&dir, &["add", "config.js"]);
    assert_ok(&commit(&env, &dir, ""));
}

#[test]
fn commit_cancel_blocks() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "config.js", secret_line());
    env.git(&dir, &["add", "config.js"]);
    let head = env.git(&dir, &["rev-parse", "HEAD"]);

    let o = commit(&env, &dir, "2");
    assert_failed(&o);
    assert!(
        stderr(&o).contains("Operazione annullata"),
        "{}",
        stderr(&o)
    );
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        env.git(&dir, &["diff", "--cached", "--name-only"]),
        "config.js"
    );
    assert!(!dir.join(".gitignore").exists());
    assert!(!env.config_dir.join("rules.json").exists());
}

#[test]
fn commit_recheck_after_fix() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "config.js", secret_line());
    env.git(&dir, &["add", "config.js"]);
    // L'utente corregge il file mentre la domanda è aperta (qui: prima).
    write(&dir, "config.js", "TOKEN=da_variabile_d_ambiente\n");

    assert_ok(&commit(&env, &dir, "3;y"));
    assert_eq!(
        env.git(&dir, &["show", "HEAD:config.js"]),
        "TOKEN=da_variabile_d_ambiente"
    );
}

#[test]
fn commit_recheck_without_fix_asks_again() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "config.js", secret_line());
    env.git(&dir, &["add", "config.js"]);
    // Ricontrolla, non ri-aggiungere, poi la stessa domanda: annulla.
    let o = commit(&env, &dir, "3;n;2");
    assert_failed(&o);
    assert!(
        stderr(&o).contains("Operazione annullata"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn no_prompt_blocks() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "dati/my settings.env", secret_line());
    env.git(&dir, &["add", "."]);
    let o = commit(&env, &dir, "");
    assert_failed(&o);
    let err = stderr(&o);
    assert!(err.contains("dati/my settings.env"), "{err}");
    assert!(err.contains("ghswitch scan"), "{err}");
    assert!(err.contains("GHSWITCH_SKIP_SCAN=1"), "{err}");
    assert!(!err.contains(&fake_secret()), "{err}");
    assert!(
        env.git(&dir, &["diff", "--cached", "--name-only"])
            .contains("my settings.env")
    );
}

#[test]
fn skip_env_var() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, ".env", secret_line());
    env.git(&dir, &["add", ".env"]);
    let o = env.git_stdin_env(
        &dir,
        &["commit", "-q", "-m", "salta"],
        "",
        &[("GHSWITCH_TEST_ANSWERS", ""), ("GHSWITCH_SKIP_SCAN", "1")],
    );
    assert_ok(&o);
    assert!(
        stderr(&o).contains("GHSWITCH_SKIP_SCAN"),
        "un avviso: {}",
        stderr(&o)
    );
    assert!(tree(&env, &dir, "HEAD").contains(&".env".to_string()));
}

#[test]
fn ai_file_asked_only_when_changed() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "CLAUDE.md", "# note\n");
    env.git(&dir, &["add", "CLAUDE.md"]);
    assert_failed(&commit(&env, &dir, "")); // viene chiesto
    assert_ok(&commit(&env, &dir, "0"));
    write(&dir, "altro.txt", "x\n");
    env.git(&dir, &["add", "altro.txt"]);
    assert_ok(&commit(&env, &dir, ""));
}

#[test]
fn file_with_spaces_and_accents_untracked() {
    let env = installed();
    let dir = repo(&env, "p");
    let name = "note é.env";
    write(&dir, name, secret_line());
    env.git(&dir, &["add", "--", name]);
    stage_other(&env, &dir);
    assert_ok(&commit(&env, &dir, "1"));
    assert!(!tree(&env, &dir, "HEAD").contains(&name.to_string()));
    assert!(!index(&env, &dir).contains(&name.to_string()));
    assert!(dir.join(name).is_file());
    assert!(
        gitignore(&dir).lines().any(|l| l == "/note é.env"),
        "{}",
        gitignore(&dir)
    );
    assert_eq!(untracked(&env, &dir), vec![".gitignore".to_string()]);
}

/// Un file pulito in più nel commit, così togliere quelli segnalati non lo lascia vuoto.
fn stage_other(env: &TestEnv, dir: &Path) {
    write(dir, "altro.txt", "pulito\n");
    env.git(dir, &["add", "altro.txt"]);
}

#[test]
fn commit_with_nothing_left_after_untrack_is_stopped() {
    let env = installed();
    let dir = repo(&env, "p");
    let head = env.git(&dir, &["rev-parse", "HEAD"]);
    write(&dir, ".env", secret_line());
    env.git(&dir, &["add", ".env"]);
    let o = commit(&env, &dir, "1");
    assert_failed(&o);
    assert!(
        stderr(&o).contains("Non resta niente da committare"),
        "{}",
        stderr(&o)
    );
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), head);
    assert!(!index(&env, &dir).contains(&".env".to_string()));
    assert!(dir.join(".env").is_file());
}

#[test]
fn gitignore_entries_match_only_the_exact_file() {
    let env = installed();
    let dir = repo(&env, "p");
    // Già tracciato e pulito: `git rm --cached a*b.env` senza pathspec letterali lo prenderebbe.
    write(&dir, "a1b.env", "pulito\n");
    env.git(&dir, &["add", "a1b.env"]);
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "pulito"]);
    let names = ["!y.env", "#x.env", "a*b.env", "q?[1].env"];
    for n in names {
        write(&dir, n, secret_line());
        env.git(&dir, &["add", "--", n]);
    }
    std::fs::write(dir.join(".gitignore"), "node_modules/").unwrap(); // senza a-capo finale
    stage_other(&env, &dir);
    assert_ok(&commit(&env, &dir, "1;1;1;1"));
    let head = tree(&env, &dir, "HEAD");
    for n in names {
        assert!(!head.contains(&n.to_string()), "{n} in {head:?}");
        assert!(dir.join(n).is_file());
    }
    assert!(head.contains(&"a1b.env".to_string()), "{head:?}");
    assert!(index(&env, &dir).contains(&"a1b.env".to_string()));
    let text = gitignore(&dir);
    assert!(text.starts_with("node_modules/\n"), "{text}");
    // Altri file con nomi che un pattern non protetto prenderebbe restano visibili.
    write(&dir, "aZb.env", "x\n");
    write(&dir, "qz1.env", "x\n");
    write(&dir, "x.env", "x\n");
    let mut seen = untracked(&env, &dir);
    seen.sort();
    assert_eq!(
        seen,
        vec![".gitignore", "aZb.env", "qz1.env", "x.env"],
        "{text}"
    );
}

/// Un nome che inizia con `:` sarebbe una pathspec "magica" (`:z.txt` = `z.txt`): va passato letterale.
#[cfg(unix)]
#[test]
fn untrack_name_with_pathspec_magic_touches_only_that_file() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "z.txt", "pulito\n");
    env.git(&dir, &["add", "z.txt"]);
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "pulito"]);
    write(&dir, ":z.txt", secret_line());
    env.git(&dir, &["--literal-pathspecs", "add", "--", ":z.txt"]);
    stage_other(&env, &dir);
    assert_ok(&commit(&env, &dir, "1"));
    let head = tree(&env, &dir, "HEAD");
    assert!(head.contains(&"z.txt".to_string()), "{head:?}");
    assert!(!head.contains(&":z.txt".to_string()), "{head:?}");
    assert!(index(&env, &dir).contains(&"z.txt".to_string()));
}

#[test]
fn new_pdf_asked_modified_pdf_not() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "docs/Brief.pdf", "%PDF-1.4 prova\n");
    env.git(&dir, &["add", "."]);
    // Voci: Apri, Pubblica comunque, …
    assert_ok(&commit(&env, &dir, "1"));
    write(&dir, "docs/Brief.pdf", "%PDF-1.4 prova modificata\n");
    env.git(&dir, &["add", "."]);
    assert_ok(&commit(&env, &dir, ""));
}

#[test]
fn one_answer_for_all_documents() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "foto/a.jpg", "jpg finto a\n");
    write(&dir, "foto/b.jpg", "jpg finto b\n");
    env.git(&dir, &["add", "."]);
    stage_other(&env, &dir);
    // Una sola domanda, che non riguarda le icone: "togli tutti".
    write(&dir, "icona.ico", "\0\u{1}");
    env.git(&dir, &["add", "icona.ico"]);
    assert_ok(&commit(&env, &dir, "1"));
    let head = tree(&env, &dir, "HEAD");
    assert!(!head.iter().any(|p| p.starts_with("foto/")), "{head:?}");
    assert!(head.contains(&"icona.ico".to_string()));
    let text = gitignore(&dir);
    assert!(
        text.lines().any(|l| l == "/foto/a.jpg") && text.lines().any(|l| l == "/foto/b.jpg"),
        "{text}"
    );
}

#[test]
fn one_by_one_asks_each_file() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "foto/a.jpg", "jpg finto a\n");
    write(&dir, "foto/b.jpg", "jpg finto b\n");
    env.git(&dir, &["add", "."]);
    // Uno per uno (voce 2), poi con Apri come voce 0: a.jpg pubblicato, b.jpg tolto.
    assert_ok(&commit(&env, &dir, "2;1;2"));
    let head = tree(&env, &dir, "HEAD");
    assert!(head.contains(&"foto/a.jpg".to_string()));
    assert!(!head.contains(&"foto/b.jpg".to_string()));
}

#[test]
fn secrets_and_documents_are_two_questions_at_most() {
    let env = installed();
    let dir = repo(&env, "p");
    for f in ["CLAUDE.md", "a.pdf", "b.pdf", "x.pem", "y.pem"] {
        write(&dir, f, "contenuto finto\n");
    }
    env.git(&dir, &["add", "."]);
    // Segreti: togli tutti; documenti: pubblica tutti.
    assert_ok(&commit(&env, &dir, "1;0"));
    let head = tree(&env, &dir, "HEAD");
    assert!(!head.iter().any(|p| p.ends_with(".pem")), "{head:?}");
    for f in ["CLAUDE.md", "a.pdf", "b.pdf"] {
        assert!(head.contains(&f.to_string()), "{head:?}");
    }
    // Ricordati: cambiarli non fa più domande.
    write(&dir, "CLAUDE.md", "cambiato\n");
    env.git(&dir, &["add", "CLAUDE.md"]);
    assert_ok(&commit(&env, &dir, ""));
}

#[test]
fn what_was_already_in_the_file_is_not_asked_again() {
    let env = installed();
    let dir = repo(&env, "p");
    let old = format!("const t = \"{}\";\n", fake_secret());
    write(&dir, "config.js", &old);
    write(&dir, "AGENTS.md", "note\n");
    env.git(&dir, &["add", "."]);
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "di prima"]);
    // Si cambia altro negli stessi file: nessuna domanda (senza risposte pronte fallirebbe).
    write(&dir, "config.js", format!("// titolo\n{old}"));
    write(&dir, "AGENTS.md", "note nuove\n");
    env.git(&dir, &["add", "."]);
    assert_ok(&commit(&env, &dir, ""));
    // Un segreto nuovo accanto a quello vecchio invece si chiede.
    let new = fake_secret().replace("ghp_", "ghp_Z").replacen('1', "", 1);
    write(&dir, "config.js", format!("{old}const n = \"{new}\";\n"));
    env.git(&dir, &["add", "."]);
    assert_failed(&commit(&env, &dir, ""));
}

// ---------------------------------------------------------------- push

fn local_commit(env: &TestEnv, dir: &Path, rel: &str, content: &str, msg: &str) {
    write(dir, rel, content);
    env.git(dir, &["add", "--", rel]);
    env.git(dir, &["commit", "-q", "--no-verify", "-m", msg]);
}

fn push(env: &TestEnv, dir: &Path, answers: &str) -> Output {
    run(env, dir, &["push", "-q", "origin", "main"], answers)
}

#[test]
fn push_untrack_rewrites_local_commits_only() {
    let env = installed();
    let (dir, bare) = repo_with_remote(&env, "p");
    let pushed = env.git(&dir, &["rev-parse", "HEAD"]);
    local_commit(&env, &dir, "a.txt", "a\n", "primo locale");
    local_commit(&env, &dir, "secret.pem", "chiave finta\n", "secondo locale");
    let old_head = env.git(&dir, &["rev-parse", "HEAD"]);

    let o = push(&env, &dir, "1;y");
    assert_failed(&o);
    let err = stderr(&o);
    assert!(err.contains("rilancia il push"), "{err}");
    assert!(
        err.contains(&old_head),
        "lo sha vecchio per tornare indietro: {err}"
    );
    assert_eq!(
        env.git(&bare, &["rev-parse", "main"]),
        pushed,
        "il remote non cambia"
    );

    assert_eq!(
        env.git(&dir, &["rev-parse", "HEAD~1"]),
        pushed,
        "un solo commit nuovo sopra quello pubblicato"
    );
    let head = tree(&env, &dir, "HEAD");
    assert!(head.contains(&"a.txt".to_string()));
    assert!(head.contains(&".gitignore".to_string()));
    assert!(!head.contains(&"secret.pem".to_string()));
    assert!(dir.join("secret.pem").is_file());
    let msg = env.git(&dir, &["log", "-1", "--format=%B"]);
    assert!(
        msg.contains("primo locale") && msg.contains("secondo locale"),
        "{msg}"
    );
    assert!(env.git(&dir, &["status", "--porcelain"]).is_empty());

    assert_ok(&push(&env, &dir, ""));
    assert_eq!(
        env.git(&bare, &["rev-parse", "main"]),
        env.git(&dir, &["rev-parse", "HEAD"])
    );
}

#[test]
fn push_untrack_single_commit_keeps_message_and_author() {
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    write(&dir, "secret.pem", "chiave finta\n");
    write(&dir, "b.txt", "b\n");
    env.git(&dir, &["add", "."]);
    env.git(
        &dir,
        &[
            "commit",
            "-q",
            "--no-verify",
            "--author=Altra Persona <altra@example.com>",
            "--date=2020-01-02T03:04:05+0100",
            "-m",
            "# titolo con cancelletto\n\ncorpo",
        ],
    );
    let before = env.git(
        &dir,
        &["log", "-1", "--format=%an <%ae> %ad%n%B", "--date=raw"],
    );
    // Gli hook del repo non girano per il commit interno.
    let marker = env.work.join("hook-ran");
    for hook in ["prepare-commit-msg", "post-commit"] {
        let path = dir.join(".git/hooks").join(hook);
        std::fs::write(&path, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        make_executable(&path);
    }

    let o = push(&env, &dir, "1"); // un solo commit: nessuna conferma
    assert_failed(&o);
    assert!(stderr(&o).contains("rilancia il push"), "{}", stderr(&o));
    let after = env.git(
        &dir,
        &["log", "-1", "--format=%an <%ae> %ad%n%B", "--date=raw"],
    );
    assert_eq!(after, before);
    assert!(
        !marker.exists(),
        "un hook del repo è partito durante il commit interno"
    );
    assert!(!tree(&env, &dir, "HEAD").contains(&"secret.pem".to_string()));
}

#[test]
fn push_squash_refused_changes_nothing() {
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    local_commit(&env, &dir, "a.txt", "a\n", "uno");
    local_commit(&env, &dir, "secret.pem", "x\n", "due");
    let head = env.git(&dir, &["rev-parse", "HEAD"]);
    let o = push(&env, &dir, "1;n");
    assert_failed(&o);
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), head);
    assert!(env.git(&dir, &["status", "--porcelain"]).is_empty());
}

/// `main` con un'unione da caricare: `lato` porta `secret.pem` (in un commit con altro) e `foto.pem`
/// (da solo nel suo commit), `main` ha un commit suo.
fn repo_with_merge(env: &TestEnv) -> (PathBuf, PathBuf) {
    let (dir, bare) = repo_with_remote(env, "p");
    env.git(&dir, &["checkout", "-q", "-b", "lato"]);
    write(&dir, "l.txt", "l\n");
    local_commit(env, &dir, "secret.pem", "x\n", "lato");
    env.git(&dir, &["add", "l.txt"]);
    env.git(
        &dir,
        &["commit", "-q", "--no-verify", "--amend", "--no-edit"],
    );
    local_commit(env, &dir, "foto.pem", "y\n", "solo foto");
    env.git(&dir, &["checkout", "-q", "main"]);
    local_commit(env, &dir, "m.txt", "m\n", "principale");
    env.git(
        &dir,
        &[
            "merge",
            "-q",
            "--no-verify",
            "--no-ff",
            "-m",
            "unione",
            "lato",
        ],
    );
    (dir, bare)
}

#[test]
fn push_with_merge_rewrites_each_commit_and_keeps_the_merge() {
    let env = installed();
    let (dir, bare) = repo_with_merge(&env);
    let pushed = env.git(&bare, &["rev-parse", "main"]);
    let old = env.git(&dir, &["rev-parse", "HEAD"]);
    let principale = env.git(&dir, &["rev-parse", "HEAD^1"]);
    let dates = |rev: &str| env.git(&dir, &["log", "-1", "--format=%an %ae %ad %cd %B", rev]);
    let before = (dates("HEAD"), dates("HEAD^2~1"));

    let o = push(&env, &dir, "1"); // nessuna altra domanda: non si riunisce niente
    assert_failed(&o);
    let err = stderr(&o);
    assert!(
        err.contains("rilancia il push") && err.contains(&old),
        "{err}"
    );
    assert_eq!(env.git(&bare, &["rev-parse", "main"]), pushed);

    // L'unione c'è ancora, il commit con la sola foto no, quello pulito non è cambiato.
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD^1"]), principale);
    assert_eq!(
        env.git(
            &dir,
            &["log", "--format=%s", "HEAD^2", "--not", "--remotes"]
        ),
        "lato"
    );
    assert_eq!((dates("HEAD"), dates("HEAD^2")), before);
    assert_eq!(
        env.git(&dir, &["rev-parse", "lato"]),
        env.git(&dir, &["rev-parse", "HEAD^2"]),
        "anche il ramo unito passa ai commit nuovi"
    );
    let everywhere = env.git(
        &dir,
        &["log", "--format=", "--name-only", "-m", "HEAD", "lato"],
    );
    assert!(!everywhere.contains(".pem"), "{everywhere}");
    let head = tree(&env, &dir, "HEAD");
    for f in ["l.txt", "m.txt", ".gitignore"] {
        assert!(head.contains(&f.to_string()), "{f}: {head:?}");
    }
    assert!(dir.join("secret.pem").is_file() && dir.join("foto.pem").is_file());
    assert!(env.git(&dir, &["status", "--porcelain"]).is_empty());
    env.git(&dir, &["fsck", "--strict"]);
    assert!(
        !walk(&dir.join(".git"))
            .iter()
            .any(|p| p.to_string_lossy().contains("ghswitch-")),
    );

    assert_ok(&push(&env, &dir, ""));
    assert_eq!(
        env.git(&bare, &["rev-parse", "main"]),
        env.git(&dir, &["rev-parse", "HEAD"])
    );
}

/// Il primo push di un repo nuovo: anche il primo commit si può rifare.
#[test]
fn push_of_a_whole_new_repo_can_drop_files_from_the_first_commit() {
    let env = installed();
    let bare = env.work.join("nuovo.git");
    env.git(&env.work, &["init", "-q", "--bare", bare.to_str().unwrap()]);
    let dir = env.repo("nuovo", Some(bare.to_str().unwrap()));
    env.git(&dir, &["config", "user.name", "Test"]);
    env.git(&dir, &["config", "user.email", "test@example.com"]);
    write(&dir, "a.txt", "a\n");
    local_commit(&env, &dir, "secret.pem", "x\n", "uno");
    local_commit(&env, &dir, "a.txt", "a\n", "due");

    assert_failed(&push(&env, &dir, "1"));
    assert_eq!(env.git(&dir, &["log", "--format=%s"]), "due\nuno");
    assert!(!tree(&env, &dir, "HEAD~1").contains(&"secret.pem".to_string()));
    assert_ok(&push(&env, &dir, ""));
}

/// Con un'unione, un file che sta già su GitHub in un altro ramo non si toglie da qui.
#[test]
fn push_with_merge_of_a_published_file_changes_nothing() {
    let env = installed();
    let (dir, _bare) = repo_with_merge(&env);
    env.git(&dir, &["push", "-q", "--no-verify", "origin", "lato"]);
    let head = env.git(&dir, &["rev-parse", "HEAD"]);
    let o = push(&env, &dir, "1");
    assert_failed(&o);
    assert!(stderr(&o).contains("già pubblicati"), "{}", stderr(&o));
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), head);
    assert!(env.git(&dir, &["status", "--porcelain"]).is_empty());
}

#[test]
fn push_with_staged_changes_aborts_without_rewrite() {
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    local_commit(&env, &dir, "secret.pem", "x\n", "uno");
    write(&dir, "README.txt", "in corso\n");
    env.git(&dir, &["add", "README.txt"]);
    let head = env.git(&dir, &["rev-parse", "HEAD"]);

    let o = push(&env, &dir, "1");
    assert_failed(&o);
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        env.git(&dir, &["diff", "--cached", "--name-only"]),
        "README.txt"
    );
    assert!(!dir.join(".gitignore").exists());
}

#[test]
fn push_publish_passes_and_cancel_blocks() {
    let env = installed();
    let (dir, bare) = repo_with_remote(&env, "p");
    local_commit(&env, &dir, "CLAUDE.md", "# note\n", "note");
    assert_failed(&push(&env, &dir, "2"));
    assert_ok(&push(&env, &dir, "0"));
    assert_eq!(
        env.git(&bare, &["rev-parse", "main"]),
        env.git(&dir, &["rev-parse", "HEAD"])
    );
}

// ---------------------------------------------------------------- ghswitch scan

#[test]
fn manual_scan_untrack_removes_from_index() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, ".env", secret_line());
    env.git(&dir, &["add", ".env"]);
    let out = env
        .cmd()
        .current_dir(dir.join("."))
        .env("GHSWITCH_TEST_ANSWERS", "1")
        .arg("scan")
        .assert()
        .code(0);
    let stdout = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(
        stdout.contains(".env"),
        "il rapporto prima delle domande: {stdout}"
    );
    assert!(!index(&env, &dir).contains(&".env".to_string()));
    assert!(gitignore(&dir).lines().any(|l| l == "/.env"));
    assert!(dir.join(".env").is_file());
}

#[test]
fn manual_scan_from_subfolder_uses_repo_paths() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, "sub/.env", secret_line());
    env.git(&dir, &["add", "."]);
    env.cmd()
        .current_dir(dir.join("sub"))
        .env("GHSWITCH_TEST_ANSWERS", "1")
        .arg("scan")
        .assert()
        .code(0);
    assert!(!index(&env, &dir).contains(&"sub/.env".to_string()));
    assert!(
        gitignore(&dir).lines().any(|l| l == "/sub/.env"),
        "{}",
        gitignore(&dir)
    );
    assert!(!dir.join("sub/.gitignore").exists());
}

#[test]
fn manual_scan_without_answers_is_report_only() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, ".env", secret_line());
    env.git(&dir, &["add", ".env"]);
    env.cmd().current_dir(&dir).arg("scan").assert().code(1);
    assert!(index(&env, &dir).contains(&".env".to_string()));
    assert!(!dir.join(".gitignore").exists());
}

#[test]
fn push_from_a_bare_repo_is_not_blocked() {
    let env = installed();
    let (dir, bare) = repo_with_remote(&env, "p");
    local_commit(&env, &dir, "secret.pem", "x\n", "uno");
    env.git(&dir, &["push", "-q", "--no-verify", "origin", "main"]);
    let mirror = env.work.join("mirror.git");
    std::fs::create_dir_all(&mirror).unwrap();
    env.git(&mirror, &["init", "-q", "--bare", "-b", "main"]);
    let o = run(
        &env,
        &bare,
        &[
            "push",
            "-q",
            &format!("file://{}", mirror.display()),
            "main",
        ],
        "",
    );
    assert_ok(&o);
    assert!(stderr(&o).contains("senza working tree"), "{}", stderr(&o));
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn commit_count(env: &TestEnv, dir: &Path) -> String {
    env.git(dir, &["rev-list", "--count", "--all"])
}

/// Scenario della revisione: il file è entrato con un commit già su `origin/feature`; `main` lo
/// raggiunge con un fast-forward più un commit locale. Non c'è niente da riscrivere che serva.
#[test]
fn push_file_already_published_on_another_branch_aborts_without_rewrite() {
    let env = installed();
    let (dir, bare) = repo_with_remote(&env, "p");
    let remote_main = env.git(&bare, &["rev-parse", "main"]);
    env.git(&dir, &["checkout", "-q", "-b", "feature"]);
    local_commit(&env, &dir, "secret.pem", "x\n", "feature");
    env.git(&dir, &["push", "-q", "--no-verify", "origin", "feature"]);
    env.git(&dir, &["checkout", "-q", "main"]);
    env.git(&dir, &["merge", "-q", "--ff-only", "feature"]);
    local_commit(&env, &dir, "a.txt", "a\n", "locale");
    let head = env.git(&dir, &["rev-parse", "HEAD"]);
    let count = commit_count(&env, &dir);

    for _ in 0..2 {
        let o = push(&env, &dir, "1");
        assert_failed(&o);
        assert!(
            stderr(&o).contains("già pubblicati su un altro branch"),
            "{}",
            stderr(&o)
        );
        assert!(stderr(&o).contains("revocalo"), "{}", stderr(&o));
        assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), head);
        assert_eq!(commit_count(&env, &dir), count, "nessun commit nuovo");
        assert!(env.git(&dir, &["status", "--porcelain"]).is_empty());
        assert!(!dir.join(".gitignore").exists());
        assert_eq!(env.git(&bare, &["rev-parse", "main"]), remote_main);
    }
}

#[test]
fn push_new_branch_rewrites_only_unpublished_commits() {
    let env = installed();
    let (dir, bare) = repo_with_remote(&env, "p");
    let pushed = env.git(&dir, &["rev-parse", "HEAD"]);
    env.git(&dir, &["checkout", "-q", "-b", "nuovo"]);
    local_commit(&env, &dir, "secret.pem", "x\n", "nuovo");
    // Branch nuovo sul remote: sha remoto tutto zeri.
    let o = run(&env, &dir, &["push", "-q", "origin", "nuovo"], "1");
    assert_failed(&o);
    assert!(stderr(&o).contains("rilancia il push"), "{}", stderr(&o));
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD~1"]), pushed);
    assert!(!tree(&env, &dir, "HEAD").contains(&"secret.pem".to_string()));
    assert_ok(&run(&env, &dir, &["push", "-q", "origin", "nuovo"], ""));
    assert_eq!(
        env.git(&bare, &["rev-parse", "nuovo"]),
        env.git(&dir, &["rev-parse", "HEAD"])
    );
}

#[test]
fn push_of_several_refs_aborts_unchanged() {
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    env.git(&dir, &["checkout", "-q", "-b", "nuovo"]);
    local_commit(&env, &dir, "secret.pem", "x\n", "nuovo");
    let nuovo = env.git(&dir, &["rev-parse", "HEAD"]);
    env.git(&dir, &["checkout", "-q", "main"]);
    local_commit(&env, &dir, "b.txt", "b\n", "main");
    let main = env.git(&dir, &["rev-parse", "HEAD"]);
    let o = run(&env, &dir, &["push", "-q", "origin", "main", "nuovo"], "1");
    assert_failed(&o);
    assert!(
        stderr(&o).contains("Non ho cambiato niente"),
        "{}",
        stderr(&o)
    );
    assert_eq!(env.git(&dir, &["rev-parse", "main"]), main);
    assert_eq!(env.git(&dir, &["rev-parse", "nuovo"]), nuovo);
    assert!(env.git(&dir, &["status", "--porcelain"]).is_empty());
}

#[test]
fn push_during_an_operation_in_progress_aborts_unchanged() {
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    local_commit(&env, &dir, "secret.pem", "x\n", "uno");
    let head = env.git(&dir, &["rev-parse", "HEAD"]);
    std::fs::write(dir.join(".git/CHERRY_PICK_HEAD"), format!("{head}\n")).unwrap();
    let o = push(&env, &dir, "1");
    assert_failed(&o);
    assert!(stderr(&o).contains("in corso"), "{}", stderr(&o));
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), head);
    assert!(!dir.join(".gitignore").exists());
}

#[test]
fn push_message_says_the_answers_were_kept() {
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    local_commit(&env, &dir, "CLAUDE.md", "# note\n", "uno");
    local_commit(&env, &dir, "secret.pem", "x\n", "due");
    // CLAUDE.md approvato, secret.pem tolto, poi no alla riunione dei commit.
    let o = push(&env, &dir, "0;1;n");
    assert_failed(&o);
    assert!(
        stderr(&o).contains("ho solo ricordato i file che hai approvato"),
        "{}",
        stderr(&o)
    );
    assert!(
        !stderr(&o).contains("Non ho cambiato niente"),
        "{}",
        stderr(&o)
    );
}

/// Se il commit interno fallisce, HEAD e indice tornano com'erano e `.gitignore` non cambia.
#[cfg(unix)]
#[test]
fn push_rewrite_failure_restores_everything() {
    use std::os::unix::fs::PermissionsExt;
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    local_commit(&env, &dir, "secret.pem", "x\n", "uno");
    let head = env.git(&dir, &["rev-parse", "HEAD"]);
    // Nessun oggetto nuovo si può scrivere: il blob di .gitignore non entra.
    let objects = dir.join(".git/objects");
    let set_mode = |mode: u32| {
        for e in walk(&objects) {
            std::fs::set_permissions(&e, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    set_mode(0o555);
    let o = push(&env, &dir, "1");
    set_mode(0o755);
    assert_failed(&o);
    assert!(stderr(&o).contains("ripristinati"), "{}", stderr(&o));
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), head);
    assert!(
        env.git(&dir, &["status", "--porcelain"]).is_empty(),
        "{}",
        env.git(&dir, &["status", "--porcelain"])
    );
    assert!(!dir.join(".gitignore").exists());
}

/// Le cartelle sotto `dir` (compresa).
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![dir.to_path_buf()];
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(walk(&p));
        }
    }
    out
}

#[cfg(unix)]
#[test]
fn push_with_gitignore_symlink_aborts_unchanged() {
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    write(&dir, "ignore-vero", "target\n");
    std::os::unix::fs::symlink("ignore-vero", dir.join(".gitignore")).unwrap();
    env.git(&dir, &["add", ".gitignore", "ignore-vero"]);
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "link"]);
    env.git(&dir, &["push", "-q", "--no-verify", "origin", "main"]);
    local_commit(&env, &dir, "secret.pem", "x\n", "uno");
    let head = env.git(&dir, &["rev-parse", "HEAD"]);
    let o = push(&env, &dir, "1");
    assert_failed(&o);
    assert!(stderr(&o).contains("link simbolico"), "{}", stderr(&o));
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        std::fs::read_to_string(dir.join("ignore-vero")).unwrap(),
        "target\n"
    );
}

// ------------------------------------------- file con una versione già pubblicata

/// `.env` innocuo già su `origin`, poi modificato con un segreto.
fn published_env_then_secret(env: &TestEnv) -> (PathBuf, PathBuf) {
    let (dir, bare) = repo_with_remote(env, "p");
    local_commit(env, &dir, ".env", "A=1\n", "env innocuo");
    env.git(&dir, &["push", "-q", "--no-verify", "origin", "main"]);
    write(&dir, ".env", secret_line());
    (dir, bare)
}

#[test]
fn commit_untrack_of_a_published_file_warns_about_the_earlier_version() {
    let env = installed();
    let (dir, _bare) = published_env_then_secret(&env);
    env.git(&dir, &["add", ".env"]);
    write(&dir, "a.txt", "a\n");
    env.git(&dir, &["add", "a.txt"]);
    let o = commit(&env, &dir, "1");
    assert_ok(&o);
    let err = stderr(&o);
    assert!(
        err.contains("una versione precedente di .env è già su GitHub")
            && err.contains("revocalo o cambialo"),
        "{err}"
    );
}

#[test]
fn commit_untrack_of_a_new_file_does_not_warn_about_earlier_versions() {
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    write(&dir, ".env", secret_line());
    env.git(&dir, &["add", ".env"]);
    let o = commit(&env, &dir, "1");
    assert!(
        !stderr(&o).contains("versione precedente"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn push_untrack_of_a_published_file_warns_about_the_earlier_version() {
    let env = installed();
    let (dir, bare) = published_env_then_secret(&env);
    let pushed = env.git(&bare, &["rev-parse", "main"]);
    env.git(&dir, &["add", ".env"]);
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "segreto"]);
    let o = push(&env, &dir, "1");
    assert_failed(&o);
    let err = stderr(&o);
    assert!(err.contains("rilancia il push"), "{err}");
    assert!(
        err.contains("una versione precedente di .env è già su GitHub")
            && err.contains("revocalo o cambialo"),
        "{err}"
    );
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD~1"]), pushed);
    assert!(!tree(&env, &dir, "HEAD").contains(&".env".to_string()));
}

#[test]
fn push_untrack_of_a_new_file_does_not_warn_about_earlier_versions() {
    let env = installed();
    let (dir, _bare) = repo_with_remote(&env, "p");
    local_commit(&env, &dir, "secret.pem", "x\n", "nuovo");
    let o = push(&env, &dir, "1");
    assert!(stderr(&o).contains("rilancia il push"), "{}", stderr(&o));
    assert!(
        !stderr(&o).contains("versione precedente"),
        "{}",
        stderr(&o)
    );
}

/// Un «sì» vale per quella versione del file: se cambia si richiede.
#[test]
fn an_approved_file_is_asked_again_when_it_changes() {
    let env = installed();
    let dir = repo(&env, "p");
    write(&dir, ".env", "NOME=uno\n");
    env.git(&dir, &["add", ".env"]);
    assert_ok(&commit(&env, &dir, "0"));
    write(&dir, "b.txt", "b\n");
    env.git(&dir, &["add", "b.txt"]);
    assert_ok(&commit(&env, &dir, ""));
    write(&dir, ".env", "NOME=due\n");
    env.git(&dir, &["add", ".env"]);
    assert_failed(&commit(&env, &dir, ""));
}
