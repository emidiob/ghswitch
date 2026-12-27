//! `api` (i dati dell'app grafica) e `WindowPrompter`, nell'ambiente isolato.
//! `api` legge l'ambiente del processo: un solo test alla volta, con le variabili di `TestEnv`.
mod common;

use common::TestEnv;
use ghswitch::prompt::{AskReply, AskRequest, Prompter, WindowPrompter};
use ghswitch::{api, paths, work};
use httpmock::prelude::*;
use serde_json::json;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

static LOCK: Mutex<()> = Mutex::new(());
const TOKEN: &str = "ghp_TOKEN_DI_PROVA_123";

fn enter(env: &TestEnv, server: Option<&MockServer>) -> MutexGuard<'static, ()> {
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let set = |k: &str, v: &Path| unsafe { std::env::set_var(k, v) };
    set("HOME", &env.home);
    set("GIT_CONFIG_GLOBAL", &env.gitconfig);
    set("GHSWITCH_CONFIG_DIR", &env.config_dir);
    set("GHSWITCH_TOKEN_FILE", &env.token_file);
    set("GHSWITCH_BIN", Path::new(env!("CARGO_BIN_EXE_ghswitch")));
    let url = server.map_or("http://127.0.0.1:9".to_string(), |s| s.base_url());
    unsafe {
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        std::env::set_var("GHSWITCH_API_URL", url);
        std::env::set_var("GHSWITCH_TEST_ANSWERS", "");
    }
    guard
}

fn github(login: &str, orgs: &[&str]) -> MockServer {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/user");
        then.status(200)
            .header("X-OAuth-Scopes", "repo, read:org, workflow")
            .json_body(json!({ "login": login }));
    });
    let orgs: Vec<_> = orgs.iter().map(|o| json!({ "login": o })).collect();
    server.mock(|when, then| {
        when.method(GET).path("/user/orgs");
        then.status(200).json_body(json!(orgs));
    });
    server
}

fn add(name: &str, email: &str, owners: &[&str]) {
    let owners = owners.iter().map(|o| o.to_string()).collect();
    api::add_account(name, "Elena", email, owners, TOKEN).unwrap();
}

#[test]
fn check_token_lists_owners_and_who_already_has_them() {
    let env = TestEnv::new();
    let server = github("emi", &["Studio"]);
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["Studio"]);
    let check = api::check_token(&format!("  {TOKEN}\n")).unwrap();
    assert_eq!(check.login, "emi");
    assert_eq!(check.owners[0].name, "emi");
    assert_eq!(check.owners[0].taken_by, None);
    assert_eq!(check.owners[1].taken_by.as_deref(), Some("personale"));
    assert!(api::check_token("  ").is_err());
}

#[test]
fn check_token_warns_when_an_org_hides_results_behind_sso() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    server.mock(|when, then| {
        when.method(GET).path("/user/repos");
        then.status(200)
            .header("X-GitHub-SSO", "partial-results; organizations=1")
            .json_body(json!([]));
    });
    let _g = enter(&env, Some(&server));
    let check = api::check_token(TOKEN).unwrap();
    assert!(
        check.warnings.iter().any(|w| w.contains("SSO")),
        "{check:?}"
    );
}

#[test]
fn accounts_first_is_default_and_replace_token_checks_the_user() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi"]);
    add("fm", "fm@x.it", &["fmphoto"]);
    let o = api::overview().unwrap();
    assert!(!o.active && o.repairs.is_empty());
    assert!(o.accounts[0].is_default && !o.accounts[1].is_default);
    // l'elenco per l'interfaccia non contiene il token
    assert!(!serde_json::to_string(&o).unwrap().contains(TOKEN));

    let other = github("un-altro", &[]);
    unsafe { std::env::set_var("GHSWITCH_API_URL", other.base_url()) };
    let e = format!("{:#}", api::replace_token("fm", "ghp_ALTRO").unwrap_err());
    assert!(e.contains("un-altro") && !e.contains("ghp_ALTRO"), "{e}");
    assert!(
        std::fs::read_to_string(&env.token_file)
            .unwrap()
            .contains(TOKEN)
    );
    assert!(api::add_account("x", "Elena", "non-email", vec![], TOKEN).is_err());
}

#[test]
fn projects_report_account_reason_and_problems_and_the_fixes_work() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi"]);
    add("dev", "dev@x.it", &["studio"]);
    let ok = env.repo("ok", Some("https://github.com/Studio/Vetrina.git"));
    let unknown = env.repo("ignoto", Some("https://github.com/boh/x.git"));
    let ssh = env.repo("ssh", Some("git@github.com:emi/y.git"));
    env.repo("altrove", Some("https://gitlab.com/a/b.git"));
    env.git(&ok, &["config", "user.email", "e@x.it"]);

    let all = api::projects(std::slice::from_ref(&env.work), &[]).unwrap();
    assert_eq!(all.len(), 4);
    let codes = |p: &Path| -> Vec<&str> {
        let v = api::project(p).unwrap();
        assert!(
            v.findings
                .iter()
                .all(|f| !f.text.is_empty() && !f.code.is_empty())
        );
        v.findings.iter().map(|f| f.code).collect()
    };

    let v = api::project(&ok).unwrap();
    assert_eq!(v.account.as_deref(), Some("dev"));
    assert_eq!(
        (v.reason, v.repo.as_deref()),
        ("owner", Some("Studio/Vetrina"))
    );
    assert_eq!(v.repos, ["studio/vetrina"]);
    assert!(codes(&ok).contains(&"identity"));
    api::fix_identity(&ok).unwrap();
    assert!(!codes(&ok).contains(&"identity"));
    assert_eq!(api::project(&ok).unwrap().reason, "owner"); // corretta l'email, non fissato

    api::set_project_account(&ok, Some("personale")).unwrap();
    assert_eq!(api::project(&ok).unwrap().reason, "explicit");
    api::set_project_account(&ok, None).unwrap();
    assert_eq!(api::project(&ok).unwrap().account.as_deref(), Some("dev"));

    assert_eq!(codes(&unknown), ["unknown_owner"]);
    assert!(api::assign_owner("dev", "../x").is_err());
    assert!(api::assign_owner("dev", "emi").is_err()); // è già dell'altro
    api::assign_owner("dev", "boh").unwrap();
    assert_eq!(
        api::project(&unknown).unwrap().account.as_deref(),
        Some("dev")
    );

    assert!(codes(&ssh).contains(&"ssh"));
    api::use_https(&ssh).unwrap();
    assert!(!codes(&ssh).contains(&"ssh"));
    assert_eq!(
        env.git(&ssh, &["remote", "get-url", "origin"]),
        "https://github.com/emi/y.git"
    );
    assert!(all.iter().any(|p| p.name == "altrove" && p.elsewhere));
}

#[test]
fn github_repos_merges_accounts_and_keeps_errors_apart() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    server.mock(|when, then| {
        when.method(GET).path("/user/repos");
        then.status(200).json_body(json!([
            {"full_name": "emi/a", "private": true, "updated_at": "2026-01-01T00:00:00Z", "clone_url": "x"},
            {"full_name": "emi/b", "private": false, "updated_at": "2026-02-01T00:00:00Z", "clone_url": "x"}
        ]));
    });
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi"]);
    add("dev", "dev@x.it", &["studio"]);
    let list = api::github_repos().unwrap();
    assert_eq!(list.repos.len(), 2);
    assert_eq!(list.repos[0].full_name, "emi/b");
    assert_eq!(list.repos[0].accounts, ["personale", "dev"]);
    std::fs::write(&env.token_file, format!("{{\"personale\":\"{TOKEN}\"}}")).unwrap();
    let list = api::github_repos().unwrap();
    assert_eq!(list.repos.len(), 2);
    assert_eq!(list.errors[0].0, "dev");
}

#[test]
fn app_path_wins_over_the_running_binary_only_while_it_exists() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    unsafe { std::env::remove_var("GHSWITCH_BIN") };
    let app = env.work.join("ghswitch-app");
    std::fs::create_dir_all(&env.config_dir).unwrap();
    std::fs::write(paths::app_path_file(), app.display().to_string()).unwrap();
    assert_ne!(ghswitch::gitconfig::bin_path(), app);
    std::fs::write(&app, "").unwrap();
    assert_eq!(ghswitch::gitconfig::bin_path(), app);
}

#[cfg(unix)]
#[test]
fn window_prompter_sends_the_question_and_reads_the_answer() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("app");
    let asked = dir.path().join("asked.json");
    let answer = |reply: &AskReply| {
        let text = format!(
            "#!/bin/sh\n[ \"$1\" = --ask ] || exit 9\ncat > '{}'\nprintf '%s' '{}'\n",
            asked.display(),
            serde_json::to_string(reply).unwrap()
        );
        std::fs::write(&bin, text).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        WindowPrompter {
            bin: bin.clone(),
            cancel_stops: false,
        }
    };
    let items = vec!["a".to_string(), "b".to_string()];
    let p = answer(&AskReply::Index(1));
    assert!(p.can_ask());
    assert_eq!(p.choose("Quale?", &items).unwrap(), Some(1));
    let sent: AskRequest = serde_json::from_slice(&std::fs::read(&asked).unwrap()).unwrap();
    assert_eq!(
        sent,
        AskRequest::Choose {
            title: "Quale?".into(),
            items: items.clone()
        }
    );
    assert_eq!(
        answer(&AskReply::Cancelled).choose("q", &items).unwrap(),
        None
    );
    assert_eq!(
        answer(&AskReply::Bool(false)).confirm("q", true).unwrap(),
        Some(false)
    );
    assert_eq!(
        answer(&AskReply::Indices(vec![1, 0, 1]))
            .choose_many("q", &items, &[])
            .unwrap(),
        Some(vec![0, 1])
    );
    assert_eq!(
        answer(&AskReply::Text("x".into()))
            .input("q", false)
            .unwrap(),
        Some("x".into())
    );
    let mut from_app = answer(&AskReply::Cancelled);
    from_app.cancel_stops = true;
    assert_eq!(
        from_app.confirm("q", true).unwrap_err().to_string(),
        ghswitch::prompt::cancelled()
    );
    // un segreto non passa mai dalla finestra
    assert_eq!(
        answer(&AskReply::Text("x".into()))
            .input("q", true)
            .unwrap(),
        None
    );
}

#[test]
fn use_https_says_so_when_an_instead_of_rule_brings_ssh_back() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = env.repo("x", Some("https://github.com/emi/y.git"));
    env.git(
        &repo,
        &[
            "config",
            "url.git@github.com:.insteadOf",
            "https://github.com/",
        ],
    );
    let e = api::use_https(&repo).unwrap_err().to_string();
    assert!(e.contains("insteadOf"), "{e}");
}

#[test]
fn removing_an_account_deletes_the_token_even_if_the_git_config_cannot_be_written() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi"]);
    env.cmd().args(["setup", "--yes"]).assert().success();
    // una cartella al posto del file: la config globale non si può leggere né scrivere
    std::fs::remove_file(&env.gitconfig).unwrap();
    std::fs::create_dir(&env.gitconfig).unwrap();
    let _ = api::remove_account("personale");
    assert!(
        !std::fs::read_to_string(&env.token_file)
            .unwrap()
            .contains(TOKEN)
    );
}

#[test]
fn a_missing_program_stops_git_with_an_explanation() {
    let env = TestEnv::new();
    let helper = ghswitch::gitconfig::helper_command(Path::new("/non/c'è/ghswitch"));
    let repo = env.repo("x", None);
    env.git(&repo, &["config", "credential.helper", &helper]);
    let out = env.git_stdin(
        &repo,
        &["credential", "fill"],
        "protocol=https\nhost=github.com\n\n",
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && err.contains("non si trova più"),
        "{err}"
    );
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
}

/// Un repo con un commit già caricato su un server finto (una cartella).
fn published(env: &TestEnv, name: &str) -> std::path::PathBuf {
    let server = env.work.join(format!("{name}.server"));
    std::fs::create_dir_all(&server).unwrap();
    env.git(&server, &["init", "-q", "--bare", "-b", "main"]);
    let repo = env.repo(name, Some(server.to_str().unwrap()));
    env.git(&repo, &["config", "user.name", "Elena"]);
    env.git(&repo, &["config", "user.email", "e@x.it"]);
    write(&repo, "a.txt", "uno\n");
    work::commit(&repo, "primo", &["a.txt".into()]).unwrap();
    work::push(&repo).unwrap();
    repo
}

fn status(repo: &Path) -> work::Work {
    work::status(&ghswitch::git::Git::new(repo)).unwrap()
}

#[test]
fn commit_takes_only_the_chosen_files_and_push_publishes_them() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = published(&env, "x");
    let w = status(&repo);
    assert!(w.published && w.remote && w.ahead == 0 && w.changes.is_empty());

    write(&repo, "a.txt", "due\n");
    write(&repo, "già pronto.txt", "x");
    write(&repo, "[b]*.txt", "x");
    std::fs::create_dir(repo.join("cartella")).unwrap();
    write(&repo, "cartella/c.txt", "x");
    env.git(&repo, &["add", "già pronto.txt"]);
    assert!(work::commit(&repo, "  ", &["a.txt".into()]).is_err());
    assert!(work::commit(&repo, "m", &["non c'è".into(), "a.txt".into()]).is_err());
    work::commit(
        &repo,
        "secondo\n\n# non è un commento",
        &["[b]*.txt".into(), "cartella/".into()],
    )
    .unwrap();
    assert_eq!(
        env.git(&repo, &["show", "--format=", "--name-only", "HEAD"]),
        "[b]*.txt\ncartella/c.txt"
    );
    let w = status(&repo);
    let left: Vec<_> = w.changes.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(left, ["a.txt", "già pronto.txt"]);
    assert_eq!(w.ahead, 1);
    work::push(&repo).unwrap();
    assert_eq!(status(&repo).ahead, 0);
}

#[test]
fn first_commit_can_leave_out_a_file_that_was_already_staged() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = env.repo("nuovo", None);
    env.git(&repo, &["config", "user.name", "Elena"]);
    env.git(&repo, &["config", "user.email", "e@x.it"]);
    write(&repo, "a", "a");
    write(&repo, "b", "b");
    env.git(&repo, &["add", "b"]);
    work::commit(&repo, "primo", &["a".into()]).unwrap();
    assert_eq!(env.git(&repo, &["ls-tree", "--name-only", "HEAD"]), "a");
    assert_eq!(env.git(&repo, &["ls-files"]), "a\nb"); // resta preparato
    assert_eq!(status(&repo).ahead, 1);
    let e = work::push(&repo).unwrap_err().to_string();
    assert!(e.contains("Metti su GitHub"), "{e}");
}

#[test]
fn pull_merges_and_undoes_a_conflict() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = published(&env, "x");
    let other = env.work.join("altro");
    let server = env.work.join("x.server");
    env.git(
        &env.work,
        &["clone", "-q", server.to_str().unwrap(), "altro"],
    );
    env.git(&other, &["config", "user.name", "Altro"]);
    env.git(&other, &["config", "user.email", "a@x.it"]);
    assert_eq!(work::pull(&repo, false).unwrap(), 0);

    // solo dal server: avanti veloce
    write(&other, "b.txt", "b\n");
    work::commit(&other, "b", &["b.txt".into()]).unwrap();
    work::push(&other).unwrap();
    assert_eq!(work::pull(&repo, false).unwrap(), 1);

    // da tutte e due le parti, file diversi
    write(&other, "c.txt", "c\n");
    work::commit(&other, "c", &["c.txt".into()]).unwrap();
    work::push(&other).unwrap();
    write(&repo, "d.txt", "d\n");
    work::commit(&repo, "d", &["d.txt".into()]).unwrap();
    let e = work::push(&repo).unwrap_err().to_string();
    assert!(e.contains("«Pull»"), "{e}");
    work::pull(&repo, false).unwrap();
    work::push(&repo).unwrap();

    // stesse righe: si torna a prima
    work::pull(&other, false).unwrap();
    write(&other, "a.txt", "loro\n");
    work::commit(&other, "loro", &["a.txt".into()]).unwrap();
    work::push(&other).unwrap();
    write(&repo, "a.txt", "mio\n");
    work::commit(&repo, "mio", &["a.txt".into()]).unwrap();
    let head = env.git(&repo, &["rev-parse", "HEAD"]);
    let e = work::pull(&repo, false).unwrap_err().to_string();
    assert!(e.contains("stesse righe"), "{e}");
    assert_eq!(env.git(&repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        std::fs::read_to_string(repo.join("a.txt")).unwrap(),
        "mio\n"
    );
    assert!(status(&repo).changes.is_empty());
}

#[test]
fn init_makes_a_project_but_not_inside_another_one() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let dir = env.work.join("nuovo/sotto");
    std::fs::create_dir_all(&dir).unwrap();
    work::init(dir.parent().unwrap()).unwrap();
    assert_eq!(
        status(dir.parent().unwrap()).branch.as_deref(),
        Some("main")
    );
    work::init(dir.parent().unwrap()).unwrap(); // già fatto: va bene
    assert!(work::init(&dir).is_err());
    assert!(work::init(&env.home).is_err());
}

#[test]
fn editing_an_account_moves_token_default_and_projects() {
    let env = TestEnv::new();
    let server = github("emi", &["Studio"]);
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi"]);
    add("dev", "dev@x.it", &["altro"]);
    let pinned = env.repo("fissato", Some("https://github.com/altro/x.git"));
    let signed = env.repo("firmato", Some("https://github.com/emi/x.git"));
    let own = env.repo("suo", Some("https://github.com/emi/y.git"));
    api::set_project_account(&pinned, Some("personale")).unwrap();
    api::fix_identity(&signed).unwrap();
    env.git(&own, &["config", "user.email", "mia@x.it"]);

    let edit = |name: &str, owners: &[&str]| api::AccountEdit {
        name: name.into(),
        commit_name: "Elena".into(),
        commit_email: "nuova@x.it".into(),
        owners: owners.iter().map(|o| o.to_string()).collect(),
    };
    let roots = std::slice::from_ref(&env.work);
    assert!(api::update_account("personale", edit("dev", &["emi"]), roots).is_err());
    assert!(api::update_account("personale", edit("casa", &["altro"]), roots).is_err());
    assert!(api::update_account("personale", edit("casa", &["a b"]), roots).is_err());
    assert_eq!(api::overview().unwrap().accounts[0].commit_email, "e@x.it");

    let choices = api::owner_choices("personale").unwrap();
    let names: Vec<_> = choices.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["emi", "Studio"]);

    let n = api::update_account("personale", edit("casa", &["emi", "Studio"]), roots).unwrap();
    assert_eq!((n.updated, n.problems.len()), (2, 0));
    let o = api::overview().unwrap();
    assert_eq!(o.accounts[0].name, "casa");
    assert!(o.accounts[0].is_default);
    let tokens = std::fs::read_to_string(&env.token_file).unwrap();
    assert!(tokens.contains("\"casa\"") && !tokens.contains("\"personale\""));
    let email = |r: &Path| env.git(r, &["config", "user.email"]);
    assert_eq!(
        api::project(&pinned).unwrap().account.as_deref(),
        Some("casa")
    );
    assert_eq!(
        (email(&pinned), email(&signed)),
        ("nuova@x.it".into(), "nuova@x.it".into())
    );
    assert_eq!(email(&own), "mia@x.it");
}

#[test]
fn renaming_an_active_account_leaves_no_old_lines_in_the_git_config() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi"]);
    env.cmd().args(["setup", "--yes"]).assert().success();
    let edit = api::AccountEdit {
        name: "casa".into(),
        commit_name: "Elena".into(),
        commit_email: "nuova@x.it".into(),
        owners: vec!["emi".into()],
    };
    api::update_account("personale", edit, &[]).unwrap();
    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(!text.contains("personale.gitconfig"), "{text}");
    assert!(
        text.contains("casa.gitconfig") && text.contains("nuova@x.it"),
        "{text}"
    );
    assert!(api::overview().unwrap().repairs.is_empty());
}

#[test]
fn a_branch_born_from_main_is_not_pushed_into_main() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = published(&env, "x");
    let server = env.work.join("x.server");
    let main = env.git(&server, &["rev-parse", "main"]);
    env.git(
        &repo,
        &["switch", "-q", "-c", "prova", "--track", "origin/main"],
    );
    write(&repo, "b.txt", "b");
    work::commit(&repo, "b", &["b.txt".into()]).unwrap();
    work::push(&repo).unwrap();
    assert_eq!(env.git(&server, &["rev-parse", "main"]), main);
    assert_eq!(
        env.git(&server, &["rev-parse", "prova"]),
        env.git(&repo, &["rev-parse", "HEAD"])
    );
    assert_eq!(status(&repo).ahead, 0);

    // un altro server indicato per caricare
    let fork = env.work.join("fork.server");
    std::fs::create_dir_all(&fork).unwrap();
    env.git(&fork, &["init", "-q", "--bare", "-b", "main"]);
    env.git(&repo, &["remote", "add", "fork", fork.to_str().unwrap()]);
    env.git(&repo, &["config", "remote.pushDefault", "fork"]);
    env.git(&repo, &["switch", "-q", "main"]);
    work::push(&repo).unwrap();
    assert_eq!(env.git(&fork, &["rev-parse", "main"]), main);
}

#[test]
fn pull_never_overwrites_a_file_git_ignores_nor_stashes() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = published(&env, "x");
    let other = env.work.join("altro");
    let server = env.work.join("x.server");
    env.git(
        &env.work,
        &["clone", "-q", server.to_str().unwrap(), "altro"],
    );
    env.git(&other, &["config", "user.name", "Altro"]);
    env.git(&other, &["config", "user.email", "a@x.it"]);
    write(&other, ".env", "loro");
    work::commit(&other, "env", &[".env".into()]).unwrap();
    work::push(&other).unwrap();
    write(&repo, ".git/info/exclude", ".env\n");
    write(&repo, ".env", "mio");
    let env_file = || std::fs::read_to_string(repo.join(".env")).unwrap();
    let e = work::pull(&repo, false).unwrap_err().to_string();
    assert!(e.contains(".env"), "{e}");
    write(&repo, "b.txt", "b");
    work::commit(&repo, "b", &["b.txt".into()]).unwrap(); // ora sarebbe un'unione vera
    assert!(work::pull(&repo, false).is_err());
    assert_eq!(env_file(), "mio");
    std::fs::remove_file(repo.join(".env")).unwrap();
    work::pull(&repo, false).unwrap();
    assert_eq!(env_file(), "loro");

    work::push(&repo).unwrap();
    work::pull(&other, false).unwrap();
    write(&other, "a.txt", "loro");
    work::commit(&other, "a", &["a.txt".into()]).unwrap();
    work::push(&other).unwrap();
    env.git(&repo, &["config", "merge.autostash", "true"]);
    write(&repo, "a.txt", "mio");
    assert!(work::pull(&repo, false).is_err());
    assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "mio");
}

#[test]
fn a_commit_keeps_what_was_staged_even_when_it_is_refused() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = published(&env, "x");
    write(&repo, "g", "A");
    write(&repo, "via", "v");
    env.git(&repo, &["add", "g", "via"]);
    write(&repo, "g", "B");
    std::fs::remove_file(repo.join("via")).unwrap();
    env.git(&repo, &["rm", "-q", "--cached", "a.txt"]);
    write(&repo, "f", "f");
    let index = || env.git(&repo, &["ls-files", "-s", "g", "via", "a.txt"]);
    let before = index();
    let hooks = env.work.join("rifiuta");
    std::fs::create_dir_all(&hooks).unwrap();
    write(&hooks, "pre-commit", "#!/bin/sh\nexit 1\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(hooks.join("pre-commit"), p).unwrap();
    }
    env.git(
        &repo,
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );
    assert!(work::commit(&repo, "f", &["f".into()]).is_err());
    assert_eq!(index(), before);
    assert_eq!(env.git(&repo, &["ls-files", "f"]), "");
    env.git(&repo, &["config", "--unset", "core.hooksPath"]);
    work::commit(&repo, "f", &["f".into()]).unwrap();
    assert_eq!(index(), before);
    assert_eq!(
        env.git(&repo, &["show", "--format=", "--name-only", "HEAD"]),
        "f"
    );

    // tolto da git ma ancora sul disco: il commit è la sola rimozione
    let c = status(&repo).changes;
    let kinds: Vec<_> = c
        .iter()
        .filter(|c| c.path == "a.txt")
        .map(|c| c.kind)
        .collect();
    assert_eq!(kinds, ["removed"]);
    work::commit(&repo, "via a", &["a.txt".into()]).unwrap();
    assert_eq!(env.git(&repo, &["ls-tree", "--name-only", "HEAD"]), "f");
    assert!(repo.join("a.txt").exists());
}

#[test]
fn projects_inside_projects_are_not_swallowed() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = published(&env, "x");
    let make = |dir: &str| {
        std::fs::create_dir_all(repo.join(dir)).unwrap();
        env.git(&repo.join(dir), &["init", "-q", "-b", "main"]);
        env.git(&repo.join(dir), &["config", "user.name", "E"]);
        env.git(&repo.join(dir), &["config", "user.email", "e@x.it"]);
        write(&repo.join(dir), "f", "f");
        work::commit(&repo.join(dir), "f", &["f".into()]).unwrap();
    };
    make("sub");
    make("cartella/dentro");
    write(&repo, "cartella/c.txt", "c");
    let c = status(&repo).changes;
    assert!(
        c.iter().any(|c| c.path == "sub/" && c.kind == "nested"),
        "{c:?}"
    );
    for dir in ["sub/", "cartella/"] {
        let wanted: Vec<String> = c
            .iter()
            .map(|c| c.path.clone())
            .filter(|p| p.starts_with(dir))
            .collect();
        let e = work::commit(&repo, "m", &wanted).unwrap_err().to_string();
        assert!(e.contains("altro progetto"), "{e}");
    }
    assert_eq!(env.git(&repo, &["ls-files"]), "a.txt");
    assert!(work::init(&env.work).is_err());
    assert!(!env.work.join(".git").exists());
}

#[test]
fn a_file_turned_into_a_folder_says_so() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = published(&env, "x");
    std::fs::remove_file(repo.join("a.txt")).unwrap();
    std::fs::create_dir(repo.join("a.txt")).unwrap();
    write(&repo, "a.txt/privato", "p");
    let c = status(&repo).changes;
    assert_eq!((c.len(), c[0].kind), (1, "folder"), "{c:?}");
    let all: Vec<String> = c.into_iter().map(|c| c.path).collect();
    work::commit(&repo, "m", &all).unwrap();
    assert!(status(&repo).changes.is_empty());
}

#[test]
fn a_project_linked_to_a_repo_with_a_readme_can_be_merged_and_pushed() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let first = published(&env, "x");
    let server = env.work.join("x.server");
    let repo = env.repo("nuovo", Some(server.to_str().unwrap()));
    env.git(&repo, &["config", "user.name", "Elena"]);
    env.git(&repo, &["config", "user.email", "e@x.it"]);
    write(&repo, "mio", "m");
    work::commit(&repo, "mio", &["mio".into()]).unwrap();
    let e = work::push(&repo).unwrap_err().to_string();
    assert!(e.contains("«Pull»"), "{e}");
    assert_eq!(work::pull(&repo, false).unwrap(), 1);
    work::push(&repo).unwrap();
    assert_eq!(work::pull(&first, false).unwrap(), 2);
}

#[test]
fn editing_goes_on_past_a_stuck_project_and_leaves_other_accounts_alone() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    let _g = enter(&env, Some(&server));
    add("a", "e@x.it", &["emi"]);
    add("b", "e@x.it", &["altro"]);
    let repos: Vec<_> = ["p1", "p2", "p3"]
        .iter()
        .map(|n| env.repo(n, Some("https://github.com/emi/x.git")))
        .collect();
    for r in &repos {
        api::set_project_account(r, Some("a")).unwrap();
    }
    let others = env.repo("suo", Some("https://github.com/altro/x.git"));
    api::fix_identity(&others).unwrap();
    write(&repos[1], ".git/config.lock", "");
    let edit = api::AccountEdit {
        name: "anew".into(),
        commit_name: "Elena".into(),
        commit_email: "nuova@x.it".into(),
        owners: vec!["emi".into()],
    };
    let out = api::update_account("a", edit, std::slice::from_ref(&env.work)).unwrap();
    assert_eq!((out.updated, out.problems.len()), (2, 1), "{out:?}");
    let pin = |r: &Path| env.git(r, &["config", "ghswitch.account"]);
    assert_eq!(
        (pin(&repos[0]), pin(&repos[2])),
        ("anew".into(), "anew".into())
    );
    let email = env.git(
        &others,
        &["config", "--default", "nessuna", "--get", "user.email"],
    );
    assert_ne!(email, "nuova@x.it");
}

#[test]
fn a_commit_with_the_wrong_signature_is_fixed_and_done_in_one_go() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi"]);
    env.cmd().args(["setup", "--yes"]).assert().success();
    let repo = env.repo("x", Some("https://github.com/emi/x.git"));
    // la firma di un altro account di ghswitch, rimasta nel progetto
    add("dev", "dev@x.it", &["altro"]);
    env.git(&repo, &["config", "user.name", "Elena"]);
    env.git(&repo, &["config", "user.email", "dev@x.it"]);
    write(&repo, "a.txt", "ciao");
    work::commit(&repo, "primo", &["a.txt".into()]).unwrap();
    assert_eq!(env.git(&repo, &["log", "--format=%ae"]), "e@x.it");
}

#[test]
fn the_github_private_email_is_suggested_for_new_and_saved_accounts() {
    let env = TestEnv::new();
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/user");
        then.status(200)
            .json_body(json!({ "login": "emi", "id": 32203919 }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/user/orgs");
        then.status(200).json_body(json!([]));
    });
    let _g = enter(&env, Some(&server));
    let expected = Some("32203919+emi@users.noreply.github.com".to_string());
    assert_eq!(api::check_token(TOKEN).unwrap().email, expected);
    add("personale", "e@x.it", &["emi"]);
    assert_eq!(api::noreply_email("personale").unwrap(), expected);
}

#[test]
fn new_repo_is_created_only_if_the_name_is_free_and_valid() {
    let env = TestEnv::new();
    let server = github("emi", &["Studio"]);
    let body = |full: &str| json!({ "full_name": full, "private": true, "updated_at": "", "clone_url": "" });
    let taken = body("emi/preso");
    server.mock(|when, then| {
        when.method(GET).path("/repos/emi/preso");
        then.status(200).json_body(taken);
    });
    for path in ["/repos/emi/nuovo", "/repos/Studio/sito"] {
        server.mock(|when, then| {
            when.method(GET).path(path);
            then.status(404);
        });
    }
    let (mine, org) = (body("emi/nuovo"), body("Studio/sito"));
    let user_post = server.mock(|when, then| {
        when.method(POST)
            .path("/user/repos")
            .json_body(json!({ "name": "nuovo", "private": true }));
        then.status(201).json_body(mine);
    });
    let org_post = server.mock(|when, then| {
        when.method(POST)
            .path("/orgs/Studio/repos")
            .json_body(json!({ "name": "sito", "private": false }));
        then.status(201).json_body(org);
    });
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi", "Studio"]);

    let e = api::new_repo("emi", "preso", true).unwrap_err();
    assert!(e.to_string().contains("c'è già emi/preso"), "{e}");
    assert!(api::new_repo("emi", "con spazi", true).is_err());
    assert!(api::new_repo("altri", "x", true).is_err());
    user_post.assert_calls(0);
    assert_eq!(api::new_repo("emi", " nuovo ", true).unwrap(), "emi/nuovo");
    assert_eq!(
        api::new_repo("Studio", "sito", false).unwrap(),
        "Studio/sito"
    );
    user_post.assert();
    org_post.assert();
}

#[test]
fn a_project_linked_to_someone_else_becomes_mine() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    for (path, push) in [("/repos/altri/p", false), ("/repos/cliente/sito", true)] {
        server.mock(|when, then| {
            when.method(GET).path(path);
            then.status(200)
                .json_body(json!({ "full_name": path, "permissions": { "push": push } }));
        });
    }
    server.mock(|when, then| {
        when.method(GET).path("/repos/emi/p");
        then.status(404);
    });
    server.mock(|when, then| {
        when.method(POST).path("/user/repos");
        then.status(201).json_body(
            json!({ "full_name": "emi/p", "private": true, "updated_at": "", "clone_url": "" }),
        );
    });
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi"]);
    add("studio", "s@x.it", &["studio"]);
    assert!(!api::can_push("altri/p").unwrap());
    assert!(api::can_push("cliente/sito").unwrap());

    let dir = env.repo("p", Some("https://github.com/altri/p.git"));
    env.commit_empty(&dir, "di altri");
    env.git(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    env.git(&dir, &["branch", "-q", "--set-upstream-to=origin/main"]);
    api::set_project_account(&dir, Some("studio")).unwrap();
    env.commit_empty(&dir, "mio");
    assert!(api::project(&dir).unwrap().foreign);

    assert_eq!(api::make_mine(&dir, "emi", "p", true).unwrap(), "emi/p");
    let v = api::project(&dir).unwrap();
    assert!(!v.foreign);
    assert_eq!(v.repo.as_deref(), Some("emi/p"));
    assert_eq!(
        (v.account.as_deref(), v.reason),
        (Some("personale"), "owner")
    );
    assert_eq!(env.git(&dir, &["config", "user.email"]), "e@x.it");
    assert_eq!(
        env.git(&dir, &["remote", "get-url", "upstream"]),
        "https://github.com/altri/p.git"
    );
    assert_eq!(v.work.unwrap().ahead, 1, "solo il commit mio è da caricare");
    // L'avviso sulle email conta solo i commit miei, non quelli del progetto originale.
    let history: Vec<_> = v
        .findings
        .iter()
        .filter(|f| f.code == "history")
        .map(|f| f.text.clone())
        .collect();
    assert_eq!(history.len(), 1);
    assert!(history[0].starts_with("1 "), "{history:?}");
}

/// Il controllo rifà i commit e ferma git: `push` riparte da solo e riferisce cosa è successo.
#[cfg(unix)]
#[test]
fn a_push_stopped_after_rewriting_the_commits_goes_on_by_itself() {
    let env = TestEnv::new();
    let _g = enter(&env, None);
    let repo = published(&env, "p");
    write(&repo, "b.txt", "due\n");
    work::commit(&repo, "secondo", &["b.txt".into()]).unwrap();
    let hook = repo.join(".git/hooks/pre-push");
    let script = "#!/bin/sh\n[ -f .git/fatto ] && exit 0\ntouch .git/fatto\n\
        git commit -q --amend -m rifatto\nprintf 'rilancia il push.\\nFile tolti:\\n  x.pem\\n' >&2\nexit 1\n";
    std::fs::write(&hook, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        work::push(&repo).unwrap().as_deref(),
        Some("File tolti:\n  x.pem")
    );
    assert_eq!(status(&repo).ahead, 0);
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%s", "origin/main"]),
        "rifatto"
    );
}

#[test]
fn a_renamed_repo_keeps_its_local_projects_linked() {
    let env = TestEnv::new();
    let server = github("emi", &[]);
    for (name, answer) in [("Ghswitch", 404), ("preso", 200)] {
        server.mock(|when, then| {
            when.method(GET).path(format!("/repos/emi/{name}"));
            then.status(answer)
                .json_body(json!({ "full_name": format!("emi/{name}") }));
        });
    }
    let patch = server.mock(|when, then| {
        when.method(httpmock::Method::PATCH)
            .path("/repos/emi/GITHUB_SWITCH")
            .json_body(json!({ "name": "Ghswitch" }));
        then.status(200)
            .json_body(json!({ "full_name": "emi/Ghswitch", "private": true, "clone_url": "" }));
    });
    let _g = enter(&env, Some(&server));
    add("personale", "e@x.it", &["emi"]);
    let https = env.repo("Uno", Some("https://github.com/Emi/github_switch.git"));
    let ssh = env.repo("due", Some("git@github.com:emi/GITHUB_SWITCH"));
    let other = env.repo("tre", Some("https://github.com/emi/GITHUB_SWITCH-2.git"));
    let roots = [env.work.clone()];
    let rename = |new: &str| api::rename_repo("emi/GITHUB_SWITCH", new, &roots);
    for bad in ["preso", "con spazi", "", "a/b", "x.git", "GITHUB_SWITCH"] {
        assert!(rename(bad).is_err(), "{bad}");
    }
    assert!(api::rename_repo("altri/x", "y", &roots).is_err());
    patch.assert_calls(0);
    assert_eq!(rename(" Ghswitch ").unwrap(), "emi/Ghswitch");
    patch.assert();
    let url = |dir: &Path| env.git(dir, &["config", "remote.origin.url"]);
    assert_eq!(url(&https), "https://github.com/Emi/Ghswitch.git");
    assert_eq!(url(&ssh), "git@github.com:emi/Ghswitch");
    assert_eq!(url(&other), "https://github.com/emi/GITHUB_SWITCH-2.git");

    assert!(api::rename_folder(&https, "due").is_err());
    assert!(api::rename_folder(&https, "../fuori").is_err());
    let moved = api::rename_folder(&https, "UNO").unwrap();
    assert_eq!(url(&moved), "https://github.com/Emi/Ghswitch.git");
    let names: Vec<_> = std::fs::read_dir(&env.work)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(names.contains(&"UNO".to_string()) && !names.contains(&"Uno".to_string()));
}
