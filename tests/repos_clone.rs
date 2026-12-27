//! `ghswitch repos` e `ghswitch clone`, con server GitHub finto e repo "bare" locali (file://).
mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use httpmock::prelude::*;
use predicates::prelude::*;
use serde_json::{Value, json};
use std::path::Path;

const TOKEN_DEV: &str = "ghp_TOKEN_DEV_123";
const TOKEN_PERS: &str = "ghp_TOKEN_PERS_456";

fn account(name: &str, login: &str, email: &str, owners: &[&str]) -> Account {
    Account {
        name: name.into(),
        login: login.into(),
        commit_name: format!("Nome {name}"),
        commit_email: email.into(),
        owners: owners.iter().map(|o| o.to_string()).collect(),
    }
}

/// `dev` (devstudio) e `personale` (elenab), con i loro token. Predefinito: `personale`.
fn seeded() -> TestEnv {
    let env = TestEnv::new();
    env.seed_accounts(
        &[
            account("dev", "devstudio", "dev@studio.example", &["devstudio"]),
            account("personale", "elenab", "elena@example.com", &["elenab"]),
        ],
        Some("personale"),
    );
    env.seed_token("dev", TOKEN_DEV);
    env.seed_token("personale", TOKEN_PERS);
    env
}

fn cmd(env: &TestEnv, api: &str, answers: &str) -> assert_cmd::Command {
    let mut c = env.cmd();
    for var in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        c.env_remove(var);
    }
    c.env("GHSWITCH_API_URL", api)
        .env("GHSWITCH_TEST_ANSWERS", answers);
    c
}

fn repo(full_name: &str, private: bool, updated: &str, clone_url: &str) -> Value {
    json!({ "full_name": full_name, "private": private, "updated_at": updated, "clone_url": clone_url })
}

fn gh_url(full_name: &str) -> String {
    format!("https://github.com/{full_name}.git")
}

/// `GET /user/repos` con il token dato risponde con `repos`.
fn mock_repos<'a>(server: &'a MockServer, token: &str, repos: Vec<Value>) -> httpmock::Mock<'a> {
    let token = token.to_string();
    server.mock(move |when, then| {
        when.method(GET)
            .path("/user/repos")
            .header("authorization", format!("Bearer {token}"));
        then.status(200).json_body(Value::Array(repos));
    })
}

/// Un repo bare con un commit, in `work/bare/<name>.git`; restituisce il suo URL `file://`.
fn bare_repo(env: &TestEnv, name: &str) -> String {
    let src = env.repo(&format!("src-{name}"), None);
    env.commit_empty(&src, "primo");
    let bare = env.work.join("bare").join(format!("{name}.git"));
    std::fs::create_dir_all(bare.parent().unwrap()).unwrap();
    env.git(
        &env.work,
        &[
            "clone",
            "-q",
            "--bare",
            src.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    format!("file://{}", bare.display())
}

fn local(env: &TestEnv, dir: &Path, key: &str) -> Option<String> {
    env.git_at(dir).config_get_local(key)
}

fn out(o: &assert_cmd::assert::Assert) -> (String, String) {
    let o = o.get_output();
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

// ------------------------------------------------------------------- repos

#[test]
fn repos_lists_each_account_newest_first_and_a_shared_repo_under_both() {
    let env = seeded();
    let server = MockServer::start();
    mock_repos(
        &server,
        TOKEN_DEV,
        vec![
            repo(
                "devstudio/vecchio",
                false,
                "2025-01-01T00:00:00Z",
                &gh_url("devstudio/vecchio"),
            ),
            repo(
                "devstudio/comune",
                true,
                "2026-03-04T05:06:07Z",
                &gh_url("devstudio/comune"),
            ),
        ],
    );
    mock_repos(
        &server,
        TOKEN_PERS,
        vec![
            repo(
                "elenab/mio",
                true,
                "2026-02-01T00:00:00Z",
                &gh_url("elenab/mio"),
            ),
            repo(
                "devstudio/comune",
                true,
                "2026-03-04T05:06:07Z",
                &gh_url("devstudio/comune"),
            ),
        ],
    );

    let assert = cmd(&env, &server.base_url(), "")
        .args(["repos", "--no-local"])
        .assert()
        .success();
    let (stdout, _) = out(&assert);
    let dev = stdout.find("dev (devstudio)").expect("intestazione dev");
    let pers = stdout
        .find("personale (elenab)")
        .expect("intestazione personale");
    assert!(dev < pers, "{stdout}");
    let (dev_part, pers_part) = (&stdout[dev..pers], &stdout[pers..]);
    assert!(
        dev_part.contains("devstudio/comune") && pers_part.contains("devstudio/comune"),
        "{stdout}"
    );
    assert!(
        dev_part.find("comune").unwrap() < dev_part.find("vecchio").unwrap(),
        "più recente per primo: {stdout}"
    );
    let line = stdout.lines().find(|l| l.contains("elenab/mio")).unwrap();
    assert!(
        line.contains("privato") && line.contains("aggiornato 2026-02-01"),
        "{line}"
    );
    let line = stdout
        .lines()
        .find(|l| l.contains("devstudio/vecchio"))
        .unwrap();
    assert!(
        line.contains("pubblico") && line.contains("aggiornato 2025-01-01"),
        "{line}"
    );
    assert!(!stdout.contains("locale:"), "--no-local: {stdout}");
}

#[test]
fn repos_marks_local_copies_ignoring_case_and_the_url_form() {
    let env = seeded();
    let server = MockServer::start();
    mock_repos(
        &server,
        TOKEN_DEV,
        vec![repo(
            "devstudio/VETRINA",
            true,
            "2026-03-04T00:00:00Z",
            &gh_url("devstudio/VETRINA"),
        )],
    );
    mock_repos(
        &server,
        TOKEN_PERS,
        vec![repo(
            "elenab/altro",
            true,
            "2026-01-01T00:00:00Z",
            &gh_url("elenab/altro"),
        )],
    );
    // La copia sta sotto la home, con un indirizzo scritto in modo diverso (utente, minuscole, senza .git).
    let copy = env.home.join("code/vetrina");
    std::fs::create_dir_all(&copy).unwrap();
    env.git(&copy, &["init", "-q", "-b", "main"]);
    env.git(
        &copy,
        &[
            "remote",
            "add",
            "origin",
            "https://elenab@GitHub.com/DEVSTUDIO/vetrina",
        ],
    );
    // Un repo con lo stesso nome ma un altro proprietario non è la stessa copia.
    let other = env.home.join("code/altro");
    std::fs::create_dir_all(&other).unwrap();
    env.git(&other, &["init", "-q", "-b", "main"]);
    env.git(
        &other,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/qualcuno/altro.git",
        ],
    );
    // Dentro node_modules non si cerca.
    let hidden = env.home.join("code/node_modules/x");
    std::fs::create_dir_all(&hidden).unwrap();
    env.git(&hidden, &["init", "-q", "-b", "main"]);
    env.git(
        &hidden,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/elenab/altro.git",
        ],
    );

    let assert = cmd(&env, &server.base_url(), "")
        .arg("repos")
        .assert()
        .success();
    let (stdout, _) = out(&assert);
    let line = stdout
        .lines()
        .find(|l| l.contains("devstudio/VETRINA"))
        .unwrap();
    assert!(
        line.contains(&format!("locale: {}", copy.display())),
        "{line}"
    );
    let line = stdout.lines().find(|l| l.contains("elenab/altro")).unwrap();
    assert!(!line.contains("locale:"), "{line}");
}

#[test]
fn repos_with_account_asks_only_that_account() {
    let env = seeded();
    let server = MockServer::start();
    let dev = mock_repos(
        &server,
        TOKEN_DEV,
        vec![repo(
            "devstudio/a",
            true,
            "2026-01-01T00:00:00Z",
            &gh_url("devstudio/a"),
        )],
    );
    let pers = mock_repos(&server, TOKEN_PERS, vec![]);

    cmd(&env, &server.base_url(), "")
        .args(["repos", "--account", "dev", "--no-local"])
        .assert()
        .success()
        .stdout(predicate::str::contains("devstudio/a"))
        .stdout(predicate::str::contains("personale").not());
    dev.assert_calls(1);
    pers.assert_calls(0);

    cmd(&env, &server.base_url(), "")
        .args(["repos", "--account", "nessuno", "--no-local"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Non esiste nessun account \"nessuno\"",
        ))
        .stderr(predicate::str::contains("dev, personale"));
}

#[test]
fn repos_reports_a_failing_account_continues_with_the_others_and_exits_1() {
    let env = seeded();
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/user/repos")
            .header("authorization", format!("Bearer {TOKEN_DEV}"));
        then.status(401)
            .json_body(json!({ "message": "Bad credentials" }));
    });
    mock_repos(
        &server,
        TOKEN_PERS,
        vec![repo(
            "elenab/mio",
            true,
            "2026-02-01T00:00:00Z",
            &gh_url("elenab/mio"),
        )],
    );

    let assert = cmd(&env, &server.base_url(), "")
        .args(["repos", "--no-local"])
        .assert()
        .code(1);
    let (stdout, stderr) = out(&assert);
    assert!(stdout.contains("elenab/mio"), "{stdout}");
    assert!(
        stderr.contains("dev") && stderr.contains("token non valido o scaduto"),
        "{stderr}"
    );
    assert!(!stdout.contains(TOKEN_DEV) && !stderr.contains(TOKEN_DEV));
    assert!(!stdout.contains(TOKEN_PERS) && !stderr.contains(TOKEN_PERS));
}

#[test]
fn repos_reports_an_account_without_a_token() {
    let env = seeded();
    std::fs::remove_file(&env.token_file).unwrap();
    env.seed_token("personale", TOKEN_PERS);
    let server = MockServer::start();
    mock_repos(
        &server,
        TOKEN_PERS,
        vec![repo(
            "elenab/mio",
            false,
            "2026-02-01T00:00:00Z",
            &gh_url("elenab/mio"),
        )],
    );

    let assert = cmd(&env, &server.base_url(), "")
        .args(["repos", "--no-local"])
        .assert()
        .code(1);
    let (stdout, stderr) = out(&assert);
    assert!(stdout.contains("elenab/mio"), "{stdout}");
    assert!(stderr.contains("ghswitch add dev"), "{stderr}");
}

// ------------------------------------------------------------------- clone

#[test]
fn clone_of_a_known_owner_writes_the_identity_but_does_not_pin_the_account() {
    let env = seeded();
    let server = MockServer::start();
    let bare = bare_repo(&env, "vetrina");
    mock_repos(
        &server,
        TOKEN_DEV,
        vec![repo(
            "devstudio/vetrina",
            true,
            "2026-03-04T00:00:00Z",
            &bare,
        )],
    );
    mock_repos(&server, TOKEN_PERS, vec![]);

    let assert = cmd(&env, &server.base_url(), "")
        .args(["clone", "DevStudio/vetrina"])
        .current_dir(&env.work)
        .assert()
        .success()
        .stdout(predicate::str::contains("Account: dev"));
    let (stdout, stderr) = out(&assert);
    for text in [&stdout, &stderr] {
        assert!(!text.contains(TOKEN_DEV) && !text.contains(TOKEN_PERS));
    }

    let dest = env.work.join("vetrina");
    assert_eq!(env.git(&dest, &["remote", "get-url", "origin"]), bare);
    assert_eq!(env.git(&dest, &["log", "-1", "--format=%s"]), "primo");
    assert_eq!(
        local(&env, &dest, "ghswitch.account"),
        None,
        "il proprietario porta già a dev: non si fissa"
    );
    assert_eq!(
        local(&env, &dest, "user.email").as_deref(),
        Some("dev@studio.example")
    );
    assert_eq!(local(&env, &dest, "user.name").as_deref(), Some("Nome dev"));
}

#[test]
fn clone_of_an_unknown_owner_pins_the_account_that_sees_it() {
    let env = seeded();
    let server = MockServer::start();
    let bare = bare_repo(&env, "tool");
    mock_repos(&server, TOKEN_DEV, vec![]);
    mock_repos(
        &server,
        TOKEN_PERS,
        vec![repo("acme/tool", true, "2026-03-04T00:00:00Z", &bare)],
    );

    cmd(&env, &server.base_url(), "")
        .args(["clone", "acme/tool"])
        .current_dir(&env.work)
        .assert()
        .success()
        .stdout(predicate::str::contains("fissato"));

    let dest = env.work.join("tool");
    assert_eq!(
        local(&env, &dest, "ghswitch.account").as_deref(),
        Some("personale")
    );
    assert_eq!(
        local(&env, &dest, "user.email").as_deref(),
        Some("elena@example.com")
    );
}

#[test]
fn clone_of_a_repo_seen_by_both_accounts_asks_which_and_pins_only_when_it_matters() {
    // Risposta 0 = dev: coincide con la regola del proprietario, niente da fissare.
    // Risposta 1 = personale: l'indirizzo porterebbe a dev, quindi si fissa.
    for (answer, pinned, email) in [
        ("0", None, "dev@studio.example"),
        ("1", Some("personale"), "elena@example.com"),
    ] {
        let env = seeded();
        let server = MockServer::start();
        let bare = bare_repo(&env, "comune");
        let r = repo("devstudio/comune", true, "2026-03-04T00:00:00Z", &bare);
        mock_repos(&server, TOKEN_DEV, vec![r.clone()]);
        mock_repos(&server, TOKEN_PERS, vec![r]);

        cmd(&env, &server.base_url(), answer)
            .args(["clone", "devstudio/comune"])
            .current_dir(&env.work)
            .assert()
            .success();
        let dest = env.work.join("comune");
        assert_eq!(
            local(&env, &dest, "ghswitch.account").as_deref(),
            pinned,
            "risposta {answer}"
        );
        assert_eq!(
            local(&env, &dest, "user.email").as_deref(),
            Some(email),
            "risposta {answer}"
        );
    }
}

#[test]
fn clone_of_a_shared_repo_without_a_way_to_ask_uses_the_owners_account() {
    let env = seeded();
    let server = MockServer::start();
    let bare = bare_repo(&env, "comune");
    let r = repo("devstudio/comune", true, "2026-03-04T00:00:00Z", &bare);
    mock_repos(&server, TOKEN_DEV, vec![r.clone()]);
    mock_repos(&server, TOKEN_PERS, vec![r]);

    cmd(&env, &server.base_url(), "")
        .args(["clone", "devstudio/comune"])
        .current_dir(&env.work)
        .assert()
        .success();
    assert_eq!(
        local(&env, &env.work.join("comune"), "user.email").as_deref(),
        Some("dev@studio.example")
    );
}

#[test]
fn clone_without_argument_picks_from_the_list_of_all_accounts_and_takes_a_destination() {
    let env = seeded();
    let server = MockServer::start();
    let bare = bare_repo(&env, "mio");
    mock_repos(
        &server,
        TOKEN_DEV,
        vec![repo(
            "devstudio/altro",
            true,
            "2026-01-01T00:00:00Z",
            &gh_url("devstudio/altro"),
        )],
    );
    mock_repos(
        &server,
        TOKEN_PERS,
        vec![repo("elenab/mio", true, "2026-02-01T00:00:00Z", &bare)],
    );

    // Ordine: più recente per primo → 0 = elenab/mio.
    cmd(&env, &server.base_url(), "0")
        .arg("clone")
        .current_dir(&env.work)
        .assert()
        .success();
    assert_eq!(
        local(&env, &env.work.join("mio"), "user.email").as_deref(),
        Some("elena@example.com")
    );
    assert_eq!(local(&env, &env.work.join("mio"), "ghswitch.account"), None);

    // Cartella esplicita (anche annidata e non esistente).
    cmd(&env, &server.base_url(), "0")
        .args(["clone", "elenab/mio", "sub/dove"])
        .current_dir(&env.work)
        .assert()
        .success();
    assert_eq!(
        env.git(&env.work.join("sub/dove"), &["log", "-1", "--format=%s"]),
        "primo"
    );
}

#[test]
fn clone_without_argument_and_without_a_way_to_ask_suggests_the_explicit_form() {
    let env = seeded();
    let server = MockServer::start();
    mock_repos(
        &server,
        TOKEN_DEV,
        vec![repo(
            "devstudio/a",
            true,
            "2026-01-01T00:00:00Z",
            &gh_url("devstudio/a"),
        )],
    );
    mock_repos(&server, TOKEN_PERS, vec![]);

    cmd(&env, &server.base_url(), "")
        .arg("clone")
        .current_dir(&env.work)
        .assert()
        .failure()
        .stderr(predicate::str::contains("ghswitch clone owner/repo"));
    assert!(!env.work.join("a").exists());
}

#[test]
fn clone_of_a_repo_no_account_sees_fails_without_writing_anything() {
    let env = seeded();
    let server = MockServer::start();
    mock_repos(&server, TOKEN_DEV, vec![]);
    mock_repos(&server, TOKEN_PERS, vec![]);
    server.mock(|when, then| {
        when.method(GET).path_includes("/repos/");
        then.status(404)
            .json_body(json!({ "message": "Not Found" }));
    });

    cmd(&env, &server.base_url(), "")
        .args(["clone", "nessuno/niente"])
        .current_dir(&env.work)
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Nessun account vede il repo nessuno/niente",
        ));
    assert!(!env.work.join("niente").exists());
}

#[test]
fn clone_of_a_repo_missing_from_the_list_is_found_directly_and_uses_the_github_address() {
    let env = seeded();
    let server = MockServer::start();
    mock_repos(&server, TOKEN_DEV, vec![]);
    mock_repos(&server, TOKEN_PERS, vec![]);
    server.mock(|when, then| {
        when.method(GET)
            .path("/repos/altri/pubblico")
            .header("authorization", format!("Bearer {TOKEN_PERS}"));
        then.status(200).json_body(repo(
            "altri/pubblico",
            false,
            "2026-01-01T00:00:00Z",
            &gh_url("altri/pubblico"),
        ));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/repos/altri/pubblico")
            .header("authorization", format!("Bearer {TOKEN_DEV}"));
        then.status(404)
            .json_body(json!({ "message": "Not Found" }));
    });
    // L'indirizzo github.com viene riscritto verso un bare locale: niente esce dalla macchina.
    bare_repo(&env, "pubblico");
    let bare_dir = env.work.join("bare");
    std::fs::write(
        &env.gitconfig,
        format!(
            "[url \"file://{}/\"]\n\tinsteadOf = https://github.com/altri/\n",
            bare_dir.display()
        ),
    )
    .unwrap();

    cmd(&env, &server.base_url(), "")
        .args(["clone", "altri/pubblico"])
        .current_dir(&env.work)
        .assert()
        .success();

    let dest = env.work.join("pubblico");
    assert_eq!(
        env.git(&dest, &["config", "--get", "remote.origin.url"]),
        "https://github.com/altri/pubblico.git"
    );
    assert_eq!(env.git(&dest, &["log", "-1", "--format=%s"]), "primo");
    assert_eq!(
        local(&env, &dest, "ghswitch.account").as_deref(),
        Some("personale"),
        "solo personale lo vede; proprietario sconosciuto"
    );
}

#[test]
fn clone_into_an_existing_destination_fails_and_leaves_it_alone() {
    let env = seeded();
    let server = MockServer::start();
    let bare = bare_repo(&env, "vetrina");
    mock_repos(
        &server,
        TOKEN_DEV,
        vec![repo(
            "devstudio/vetrina",
            true,
            "2026-03-04T00:00:00Z",
            &bare,
        )],
    );
    mock_repos(&server, TOKEN_PERS, vec![]);

    // Destinazione di default non vuota.
    let existing = env.work.join("vetrina");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::write(existing.join("mio.txt"), "importante").unwrap();
    cmd(&env, &server.base_url(), "")
        .args(["clone", "devstudio/vetrina"])
        .current_dir(&env.work)
        .assert()
        .failure()
        .stderr(predicate::str::contains("esiste già"));
    assert_eq!(
        std::fs::read_to_string(existing.join("mio.txt")).unwrap(),
        "importante"
    );
    assert_eq!(std::fs::read_dir(&existing).unwrap().count(), 1);

    // Destinazione esplicita che è un file.
    let file = env.work.join("un-file");
    std::fs::write(&file, "x").unwrap();
    cmd(&env, &server.base_url(), "")
        .args(["clone", "devstudio/vetrina", "un-file"])
        .current_dir(&env.work)
        .assert()
        .failure()
        .stderr(predicate::str::contains("esiste già"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "x");

    // Una cartella vuota già esistente va bene.
    let empty = env.work.join("vuota");
    std::fs::create_dir_all(&empty).unwrap();
    cmd(&env, &server.base_url(), "")
        .args(["clone", "devstudio/vetrina", "vuota"])
        .current_dir(&env.work)
        .assert()
        .success();
    assert_eq!(env.git(&empty, &["log", "-1", "--format=%s"]), "primo");
}

#[test]
fn a_failed_clone_removes_only_what_it_created() {
    let env = seeded();
    let server = MockServer::start();
    let missing = format!("file://{}", env.work.join("bare/non-esiste.git").display());
    mock_repos(
        &server,
        TOKEN_DEV,
        vec![repo(
            "devstudio/rotto",
            true,
            "2026-03-04T00:00:00Z",
            &missing,
        )],
    );
    mock_repos(&server, TOKEN_PERS, vec![]);
    let vicino = env.work.join("vicino.txt");
    std::fs::write(&vicino, "resta").unwrap();
    let vuota = env.work.join("vuota");
    std::fs::create_dir_all(&vuota).unwrap();

    cmd(&env, &server.base_url(), "")
        .args(["clone", "devstudio/rotto"])
        .current_dir(&env.work)
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Clone di devstudio/rotto non riuscito",
        ));
    assert!(
        !env.work.join("rotto").exists(),
        "la cartella creata dal comando non resta"
    );

    cmd(&env, &server.base_url(), "")
        .args(["clone", "devstudio/rotto", "vuota"])
        .current_dir(&env.work)
        .assert()
        .failure();
    assert!(vuota.is_dir(), "una cartella che c'era già non si cancella");
    assert_eq!(std::fs::read_to_string(&vicino).unwrap(), "resta");
}

#[test]
fn the_helper_is_passed_once_only_when_setup_was_not_done_and_never_saved_in_the_repo() {
    let env = seeded();
    let server = MockServer::start();
    let missing = format!("file://{}", env.work.join("bare/non-esiste.git").display());
    mock_repos(
        &server,
        TOKEN_DEV,
        vec![repo(
            "devstudio/rotto",
            true,
            "2026-03-04T00:00:00Z",
            &missing,
        )],
    );
    mock_repos(&server, TOKEN_PERS, vec![]);
    let bin = env!("CARGO_BIN_EXE_ghswitch");
    let helper_flag = format!(
        "credential.https://github.com.helper={}",
        ghswitch::gitconfig::helper_command(Path::new(bin))
    );

    // Senza `setup`: l'errore di git mostra gli argomenti, con l'helper per questa volta (percorso assoluto).
    let assert = cmd(&env, &server.base_url(), "")
        .args(["clone", "devstudio/rotto"])
        .current_dir(&env.work)
        .assert()
        .failure();
    let (stdout, stderr) = out(&assert);
    assert!(stderr.contains(&helper_flag), "{stderr}");
    assert!(
        stderr.contains("credential.https://github.com.useHttpPath=true"),
        "{stderr}"
    );
    for text in [&stdout, &stderr] {
        assert!(!text.contains(TOKEN_DEV) && !text.contains(TOKEN_PERS));
    }

    // Dopo `setup` l'helper è già nella config globale: nessun -c.
    cmd(&env, &server.base_url(), "")
        .args(["setup", "--yes"])
        .assert()
        .success();
    let assert = cmd(&env, &server.base_url(), "")
        .args(["clone", "devstudio/rotto"])
        .current_dir(&env.work)
        .assert()
        .failure();
    let (_, stderr) = out(&assert);
    assert!(
        !stderr.contains("credential.https://github.com.helper="),
        "{stderr}"
    );

    // Un clone riuscito non lascia l'helper (né altro) nella config del repo.
    let fresh = seeded();
    let bare = bare_repo(&fresh, "buono");
    let server2 = MockServer::start();
    mock_repos(
        &server2,
        TOKEN_DEV,
        vec![repo("devstudio/buono", true, "2026-03-04T00:00:00Z", &bare)],
    );
    mock_repos(&server2, TOKEN_PERS, vec![]);
    cmd(&fresh, &server2.base_url(), "")
        .args(["clone", "devstudio/buono"])
        .current_dir(&fresh.work)
        .assert()
        .success();
    let text = std::fs::read_to_string(fresh.work.join("buono/.git/config")).unwrap();
    assert!(
        !text.contains("credential") && !text.contains(TOKEN_DEV),
        "{text}"
    );
}

#[test]
fn clone_cancelled_when_choosing_the_account_clones_nothing() {
    let env = seeded();
    let server = MockServer::start();
    let bare = bare_repo(&env, "comune");
    let r = repo("devstudio/comune", true, "2026-03-04T00:00:00Z", &bare);
    mock_repos(&server, TOKEN_DEV, vec![r.clone()]);
    mock_repos(&server, TOKEN_PERS, vec![r]);

    // `esc` = l'utente annulla la domanda (non "non si può chiedere").
    cmd(&env, &server.base_url(), "esc")
        .args(["clone", "devstudio/comune"])
        .current_dir(&env.work)
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Annullato"));
    assert!(!env.work.join("comune").exists());
}

#[test]
fn clone_cancelled_when_choosing_the_repo_clones_nothing() {
    let env = seeded();
    let server = MockServer::start();
    let bare = bare_repo(&env, "mio");
    mock_repos(&server, TOKEN_DEV, vec![]);
    mock_repos(
        &server,
        TOKEN_PERS,
        vec![repo("elenab/mio", true, "2026-02-01T00:00:00Z", &bare)],
    );
    cmd(&env, &server.base_url(), "esc")
        .arg("clone")
        .current_dir(&env.work)
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Annullato"))
        .stderr(predicate::str::contains("ghswitch clone owner/repo").not());
    assert!(!env.work.join("mio").exists());
}
