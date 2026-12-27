//! Cosa può mettere online un'AI: approvazioni, regole e registro.
mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use httpmock::prelude::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

fn installed() -> TestEnv {
    let env = TestEnv::new();
    let account = Account {
        name: "studio".into(),
        login: "elenab".into(),
        commit_name: "Elena".into(),
        commit_email: "elena@example.com".into(),
        owners: vec!["devstudio".into()],
    };
    env.seed_accounts(&[account], Some("studio"));
    env.seed_token("studio", "ghp_PROVA");
    env.cmd().args(["setup", "--yes"]).assert().success();
    env
}

/// Un progetto con `origin` verso un bare locale e un primo commit già online.
fn project(env: &TestEnv) -> PathBuf {
    let bare = env.work.join("sito.git");
    std::fs::create_dir_all(&bare).unwrap();
    env.git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    let dir = env.repo("sito", Some(&format!("file://{}", bare.display())));
    save(env, &dir, "a.txt", "uno");
    env.git(&dir, &["push", "-q", "-u", "origin", "main"]);
    dir
}

fn save(env: &TestEnv, dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    env.git(dir, &["add", file]);
    env.git(dir, &["commit", "-q", "-m", text]);
}

fn as_ai(env: &TestEnv, dir: &Path, args: &[&str], answers: &str) -> Output {
    let envs = [
        ("GHSWITCH_AGENT", "Codex"),
        ("GHSWITCH_WHY", "nuova pagina"),
        ("GHSWITCH_TEST_ANSWERS", answers),
    ];
    env.git_stdin_env(dir, args, "", &envs)
}

fn online(env: &TestEnv) -> String {
    env.git(&env.work.join("sito.git"), &["rev-parse", "main"])
}

fn log(env: &TestEnv) -> Vec<Value> {
    std::fs::read_to_string(env.config_dir.join("activity.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn rules(env: &TestEnv, everywhere: Value) {
    std::fs::write(
        env.config_dir.join("rules.json"),
        json!({ "everywhere": everywhere }).to_string(),
    )
    .unwrap();
}

/// L'hook di un push verso GitHub, con l'API finta.
fn hook(env: &TestEnv, dir: &Path, api: &str, answers: &str) -> (bool, String) {
    let id = env.git(dir, &["rev-parse", "HEAD"]);
    let old = env.git(dir, &["rev-parse", "HEAD~1"]);
    let out = env
        .cmd()
        .current_dir(dir)
        .args(["hook", "pre-push", "origin"])
        .arg("https://github.com/devstudio/sito.git")
        .env("GHSWITCH_AGENT", "Codex")
        .env("GHSWITCH_API_URL", api)
        .env("GHSWITCH_TEST_ANSWERS", answers)
        .write_stdin(format!("refs/heads/main {id} refs/heads/main {old}\n"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), text)
}

fn github(private: bool) -> MockServer {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/repos/devstudio/sito");
        then.status(200).json_body(json!({
            "full_name": "devstudio/sito", "private": private, "clone_url": "", "description": null,
            "permissions": { "admin": true }
        }));
    });
    server
}

#[test]
fn a_person_uploads_and_an_ai_needs_a_yes() {
    let env = installed();
    let dir = project(&env); // da una persona, senza risposte
    save(&env, &dir, "a.txt", "due");
    let before = online(&env);
    assert!(!as_ai(&env, &dir, &["push", "-q"], "").status.success());
    let no = as_ai(&env, &dir, &["push", "-q"], "1");
    assert!(!no.status.success());
    assert_eq!(online(&env), before);
    assert!(as_ai(&env, &dir, &["push", "-q"], "0").status.success());
    assert_ne!(online(&env), before);

    let all = log(&env);
    let answers: Vec<&str> = all
        .iter()
        .filter(|e| e["what"] == "answer")
        .map(|e| e["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(answers, ["no_answer", "refused", "ok"]);
    let last = all.last().unwrap();
    assert_eq!(last["what"], "push");
    assert_eq!(last["agent"], "Codex");
    assert_eq!(last["why"], "nuova pagina");
    assert_eq!(last["files"], json!(["a.txt"]));
    assert_eq!(all[0]["what"], "commit");
    assert_eq!(all[0]["agent"], Value::Null);
}

#[test]
fn a_private_repo_is_approved_once_and_a_public_one_every_time() {
    let env = installed();
    let dir = project(&env);
    save(&env, &dir, "a.txt", "due");
    let private = github(true);
    assert!(!hook(&env, &dir, &private.base_url(), "").0);
    assert!(
        hook(&env, &dir, &private.base_url(), "1").0,
        "solo questa volta"
    );
    assert!(!hook(&env, &dir, &private.base_url(), "").0);
    assert!(hook(&env, &dir, &private.base_url(), "0").0);
    assert!(hook(&env, &dir, &private.base_url(), "").0, "già approvato");
    // Diventato pubblico, o GitHub non risponde: il sì di prima non vale.
    let public = github(false);
    assert!(!hook(&env, &dir, &public.base_url(), "").0);
    assert!(!hook(&env, &dir, "http://127.0.0.1:9", "").0);
    assert!(hook(&env, &dir, &public.base_url(), "0").0);
    assert!(!hook(&env, &dir, &public.base_url(), "").0);
    // Un file delicato si chiede anche dove il caricamento è libero.
    save_unchecked(&env, &dir);
    assert!(!hook(&env, &dir, &private.base_url(), "").0);
}

fn save_unchecked(env: &TestEnv, dir: &Path) {
    std::fs::write(dir.join(".env"), "NOME=x\n").unwrap();
    env.git(dir, &["add", ".env"]);
    env.git(dir, &["commit", "-q", "--no-verify", "-m", "env"]);
    assert_eq!(log(env).last().unwrap()["outcome"], "unchecked");
}

#[test]
fn deleting_or_rewriting_online_commits_is_always_asked() {
    let env = installed();
    let dir = project(&env);
    rules(&env, json!({ "uploads": "free" }));
    save(&env, &dir, "a.txt", "due");
    assert!(as_ai(&env, &dir, &["push", "-q"], "").status.success());
    env.git(&dir, &["commit", "-q", "--amend", "-m", "altro"]);
    let push = ["push", "-q", "--force"];
    assert!(!as_ai(&env, &dir, &push, "").status.success());
    assert!(as_ai(&env, &dir, &push, "0").status.success());
    env.git(&dir, &["push", "-q", "origin", "main:prova"]);
    let delete = ["push", "-q", "origin", ":prova"];
    assert!(!as_ai(&env, &dir, &delete, "").status.success());
    assert!(as_ai(&env, &dir, &delete, "0").status.success());
}

/// Modi strani di caricare che un tempo passavano senza controllo.
#[test]
fn odd_uploads_are_checked_too() {
    let env = installed();
    let dir = project(&env);
    rules(&env, json!({ "uploads": "free" }));
    let push = |args: &[&str]| {
        let mut all = vec!["push", "-q"];
        all.extend(args);
        as_ai(&env, &dir, &all, "").status.success()
    };
    let hidden = |name: &str| {
        std::fs::write(dir.join(name), "NOME=x\n").unwrap();
        env.git(&dir, &["add", "-f", name]);
    };
    // Un ref con uno spazio dentro.
    hidden(".env");
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "due parole"]);
    assert!(!push(&["origin", "HEAD^{/due parole}:refs/heads/main"]));
    env.git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
    // Un file da solo, dietro a un tag.
    std::fs::write(dir.join("k"), "x").unwrap();
    let blob = env.git(&dir, &["hash-object", "-w", "k"]);
    assert!(!push(&["origin", &format!("{blob}:refs/tags/x")]));
    // Un file aggiunto dentro un'unione.
    env.git(&dir, &["switch", "-q", "-c", "altro"]);
    save(&env, &dir, "b.txt", "b");
    env.git(&dir, &["switch", "-q", "main"]);
    save(&env, &dir, "c.txt", "c");
    env.git(&dir, &["merge", "-q", "--no-commit", "altro"]);
    hidden(".env.local");
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "unione"]);
    assert!(!push(&["origin", "main"]));
    env.git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
    // Già su un remote, non su quello nuovo.
    hidden(".env");
    env.git(&dir, &["commit", "-q", "--no-verify", "-m", "env"]);
    env.git(&dir, &["push", "-q", "--no-verify", "origin", "main"]);
    let other = env.work.join("altro.git");
    std::fs::create_dir(&other).unwrap();
    env.git(&other, &["init", "-q", "--bare"]);
    let url = format!("file://{}", other.display());
    env.git(&dir, &["remote", "add", "pub", &url]);
    assert!(!push(&["pub", "main"]));
    assert!(!push(&[&url, "main"]));
}

/// Un hook del repo che ferma il commit, poi `--no-verify`: il controllo di prima non vale.
#[cfg(unix)]
#[test]
fn a_retry_that_skips_the_checks_is_marked() {
    use std::os::unix::fs::PermissionsExt;
    let env = installed();
    let dir = project(&env);
    let hook = dir.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.join("a.txt"), "due").unwrap();
    assert!(
        !as_ai(&env, &dir, &["commit", "-qam", "x"], "")
            .status
            .success()
    );
    assert!(
        as_ai(&env, &dir, &["commit", "-qnam", "x"], "")
            .status
            .success()
    );
    assert_eq!(log(&env).last().unwrap()["outcome"], "unchecked");
}

#[test]
fn rules_hold_for_everyone_and_never_is_not_a_choice() {
    let env = installed();
    let dir = project(&env);
    rules(
        &env,
        json!({ "uploads": "never", "never": ["clienti/"], "fine": ["*.pdf", "*.js"] }),
    );
    std::fs::create_dir(dir.join("clienti")).unwrap();
    std::fs::write(dir.join("clienti/rossi.txt"), "x").unwrap();
    std::fs::write(dir.join("listino.pdf"), "x").unwrap();
    env.git(&dir, &["add", "."]);
    let commit = |answers| {
        let envs = [("GHSWITCH_TEST_ANSWERS", answers)];
        env.git_stdin_env(&dir, &["commit", "-q", "-m", "prova"], "", &envs)
    };
    // Le voci sono «apri», «togli» e «annulla»: manca «pubblica».
    assert!(!commit("2").status.success());
    assert!(commit("1").status.success());
    let files = env.git(&dir, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert_eq!(files, "a.txt\nlistino.pdf");
    assert!(dir.join("clienti/rossi.txt").is_file());
    // «Va bene» non vale per i segreti.
    let key = format!("ghp_{}", "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5");
    std::fs::write(dir.join("k.js"), format!("k = \"{key}\"")).unwrap();
    env.git(&dir, &["add", "k.js"]);
    assert!(!commit("").status.success());
    env.git(&dir, &["reset", "-q"]);

    let no = as_ai(&env, &dir, &["push", "-q"], "0");
    assert!(!no.status.success());
    env.git(&dir, &["push", "-q"]); // una persona sì
}

#[test]
fn an_ai_cannot_skip_the_check_with_the_variable() {
    let env = installed();
    let dir = project(&env);
    std::fs::write(dir.join(".env"), "NOME=x\n").unwrap();
    env.git(&dir, &["add", ".env"]);
    let try_as = |agent: &str| {
        let envs = [("GHSWITCH_SKIP_SCAN", "1"), ("GHSWITCH_TEST_ACTOR", agent)];
        env.git_stdin_env(&dir, &["commit", "-q", "-m", "x"], "", &envs)
            .status
            .success()
    };
    assert!(!try_as("Muse"));
    assert!(try_as(""));
}

#[test]
fn a_suggested_rule_needs_a_yes() {
    let env = installed();
    let dir = project(&env);
    let suggest = |answers: &str| {
        env.cmd()
            .current_dir(&dir)
            .args([
                "suggest-rule",
                "never",
                "--why",
                "contratti",
                "--",
                "-x/*.doc",
            ])
            .env("GHSWITCH_AGENT", "Codex")
            .env("GHSWITCH_TEST_ANSWERS", answers)
            .output()
            .unwrap()
            .status
            .success()
    };
    let saved = || {
        std::fs::read_to_string(env.config_dir.join("rules.json"))
            .is_ok_and(|t| t.contains("-x/*.doc"))
    };
    assert!(!suggest("") && !suggest("1") && !saved());
    assert!(suggest("0") && saved());
}

// `activity::list` e `backup` leggono l'ambiente del processo: un solo test.
#[test]
fn finds_skipped_pushes_and_backs_up_everything() {
    use ghswitch::{activity, backup};
    use std::sync::atomic::AtomicBool;
    let env = installed();
    let dir = project(&env);
    unsafe {
        std::env::set_var("HOME", &env.home);
        std::env::set_var("GIT_CONFIG_GLOBAL", &env.gitconfig);
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        std::env::set_var("GHSWITCH_CONFIG_DIR", &env.config_dir);
        std::env::set_var("GHSWITCH_TOKEN_FILE", &env.token_file);
        std::env::set_var("GHSWITCH_TEST_ACTOR", "");
    }
    save(&env, &dir, "a.txt", "due");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    env.git(&dir, &["push", "-q", "--no-verify"]);
    let all = activity::list(None, 50);
    let skipped: Vec<_> = all.iter().filter(|e| e.what == "skipped_push").collect();
    assert_eq!(skipped.len(), 1, "{all:?}");

    let write = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(".gitignore", "video.mov\nnode_modules\n.env\n");
    write("video.mov", "solo qui");
    write(".env", "K=1");
    write("bozze/x.txt", "uno");
    write("node_modules/m/i.js", "x");
    write("node_modules/m/node_modules/n/i.js", "x");
    let go = |stop: bool| backup::run(&dir, &AtomicBool::new(stop), &|_, _| {});
    assert!(go(false).is_err(), "nessuna destinazione");
    let inside = dir.join("dentro");
    std::fs::create_dir(&inside).unwrap();
    backup::choose(&inside).unwrap();
    assert!(go(false).is_err(), "una dentro l'altra");
    std::fs::remove_dir_all(&inside).unwrap();
    let disk = env.home.join("disco");
    std::fs::create_dir(&disk).unwrap();
    backup::choose(&disk).unwrap();

    let plan = backup::plan(&dir, true).unwrap();
    assert_eq!(plan.rebuildable.len(), 1);
    assert_eq!(plan.secrets, [".env"]);
    assert!(go(true).is_err(), "fermato");
    let r = go(false).unwrap();
    assert!(r.failed.is_empty(), "{r:?}");
    let copy = r.folder.join("files");
    let read = |p: &Path| std::fs::read_to_string(p).unwrap();
    assert_eq!(read(&copy.join("video.mov")), "solo qui");
    assert!(copy.join(".env").is_file(), "resta sul computer: ci va");
    assert!(!copy.join("node_modules").exists());
    // La copia è un repo che funziona, con la cronologia.
    env.git(&copy, &["fsck", "--full"]);
    assert_eq!(env.git(&copy, &["log", "-1", "--format=%s"]), "due");
    let clone = env.work.join("ripreso");
    env.git(
        &env.work,
        &[
            "clone",
            "-q",
            copy.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    assert_eq!(read(&clone.join("a.txt")), "due");

    assert_eq!(go(false).unwrap().copied, 0, "niente di nuovo");

    // Cambiati, tolti, un file diventato cartella: le versioni di prima restano.
    write("video.mov", "solo qui, più lungo");
    std::fs::remove_file(dir.join("bozze/x.txt")).unwrap();
    std::fs::create_dir(dir.join("bozze/x.txt")).unwrap();
    write("bozze/x.txt/dentro.txt", "due");
    let vecchia = r.folder.join("versions/1000");
    std::fs::create_dir_all(&vecchia).unwrap();
    std::fs::create_dir_all(r.folder.join("versions/mia")).unwrap();
    backup::include(&dir, "node_modules", true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let r = go(false).unwrap();
    assert!(r.failed.is_empty(), "{r:?}");
    assert_eq!(read(&copy.join("video.mov")), "solo qui, più lungo");
    assert_eq!(read(&copy.join("bozze/x.txt/dentro.txt")), "due");
    assert!(copy.join("node_modules/m/node_modules/n/i.js").is_file());
    // Due commit nello stesso secondo: il ramo ha sempre la stessa misura.
    save(&env, &dir, "a.txt", "tre");
    go(false).unwrap();
    save(&env, &dir, "a.txt", "quattro");
    go(false).unwrap();
    assert_eq!(env.git(&copy, &["log", "-1", "--format=%s"]), "quattro");
    // Un worktree tiene la cronologia altrove: il backup ne porta una sua.
    let tree = env.work.join("albero");
    env.git(&dir, &["worktree", "add", "-q", tree.to_str().unwrap()]);
    let w = backup::run(&tree, &AtomicBool::new(false), &|_, _| {}).unwrap();
    assert!(w.failed.is_empty(), "{w:?}");
    let bundle = w.folder.join("history.bundle");
    let again = env.work.join("da-bundle");
    env.git(
        &env.work,
        &[
            "clone",
            "-q",
            bundle.to_str().unwrap(),
            again.to_str().unwrap(),
        ],
    );
    assert_eq!(read(&again.join("a.txt")), "quattro");
    // Il progetto sparisce durante la copia: quella di prima non si tocca.
    let away = env.work.join("staccato");
    let lost = backup::run(&dir, &AtomicBool::new(false), &|at, _| {
        if at == 1 {
            std::fs::rename(&dir, &away).unwrap();
        }
    });
    std::fs::rename(&away, &dir).unwrap();
    assert!(lost.is_err() && copy.join("video.mov").is_file());
    let before = |name: &str| {
        std::fs::read_dir(r.folder.join("versions"))
            .unwrap()
            .flatten()
            .any(|v| v.path().join(name).is_file())
    };
    assert!(before("video.mov") && before("bozze/x.txt"));
    assert!(!vecchia.exists() && r.folder.join("versions/mia").exists());

    // In un cloud le password restano fuori finché l'utente non dice di sì.
    let cloud = env.home.join("Dropbox");
    std::fs::create_dir(&cloud).unwrap();
    backup::choose(&cloud).unwrap();
    assert!(backup::place().away);
    let r = go(false).unwrap();
    assert_eq!(r.secrets_out, [".env"]);
    assert!(!r.folder.join("files/.env").exists());
    backup::set_secrets(true).unwrap();
    let r = go(false).unwrap();
    assert!(r.folder.join("files/.env").is_file());
    backup::set_secrets(false).unwrap();
    go(false).unwrap();
    assert!(!r.folder.join("files/.env").exists());

    // Un file illeggibile è detto, e la copia di prima non si tocca.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path, m| {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        };
        mode(&dir.join("bozze"), 0o000);
        let r = go(false).unwrap();
        mode(&dir.join("bozze"), 0o755);
        assert_eq!(r.failed.len(), 1, "{r:?}");
        assert!(r.folder.join("files/bozze/x.txt/dentro.txt").is_file());
    }
    // Disco staccato.
    std::fs::remove_dir_all(&cloud).unwrap();
    assert!(go(false).is_err() && !backup::place().available && !cloud.exists());
}
