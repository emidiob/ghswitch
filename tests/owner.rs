//! `ghswitch owner`: correzione del proprietario del remote `origin`, con server GitHub finto.
mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use httpmock::prelude::*;
use predicates::prelude::*;
use serde_json::json;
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

/// Due account: `dev` (devstudio + studio-org) e `personale` (elenab), con i loro token.
fn seeded() -> TestEnv {
    let env = TestEnv::new();
    env.seed_accounts(
        &[
            account(
                "dev",
                "devstudio",
                "dev@studio.example",
                &["devstudio", "studio-org"],
            ),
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

fn repo_body(full_name: &str) -> serde_json::Value {
    json!({
        "full_name": full_name, "private": true, "updated_at": "2026-01-02T03:04:05Z",
        "clone_url": format!("https://github.com/{full_name}.git")
    })
}

/// Il repo esiste su GitHub (visto con il token di `token`), con `full_name` come lo scrive GitHub.
fn mock_exists(server: &MockServer, path: &str, token: &str, full_name: &str) {
    server.mock(|when, then| {
        when.method(GET)
            .path(path)
            .header("authorization", format!("Bearer {token}"));
        then.status(200).json_body(repo_body(full_name));
    });
}

fn mock_missing(server: &MockServer, path: &str) {
    server.mock(|when, then| {
        when.method(GET).path(path);
        then.status(404)
            .json_body(json!({ "message": "Not Found" }));
    });
}

fn mock_user(server: &MockServer, token: &str, login: &str) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/user")
            .header("authorization", format!("Bearer {token}"));
        then.status(200).json_body(json!({ "login": login }));
    });
}

fn origin(env: &TestEnv, dir: &Path) -> String {
    env.git(dir, &["remote", "get-url", "origin"])
}

fn local(env: &TestEnv, dir: &Path, key: &str) -> Option<String> {
    env.git_at(dir).config_get_local(key)
}

fn head(env: &TestEnv, dir: &Path) -> String {
    env.git(dir, &["rev-parse", "HEAD"])
}

// ------------------------------------------------------------- repo esistente

#[test]
fn existing_repo_updates_url_normalized_and_realigns_account_after_confirm() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/DevStudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://elenab@github.com/elenab/VETRINA.git"));
    env.commit_empty(&dir, "uno");
    let before = head(&env, &dir);
    env.cmd()
        .args(["use", "personale"])
        .current_dir(&dir)
        .assert()
        .success();

    cmd(&env, &server.base_url(), "y")
        .args(["owner", "DevStudio/VETRINA"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Prima: https://elenab@github.com/elenab/VETRINA.git",
        ))
        .stdout(predicate::str::contains(
            "Ora: https://github.com/devstudio/VETRINA.git",
        ))
        .stdout(predicate::str::contains("Account: dev"));

    assert_eq!(
        origin(&env, &dir),
        "https://github.com/devstudio/VETRINA.git"
    );
    assert_eq!(
        local(&env, &dir, "ghswitch.account").as_deref(),
        Some("dev")
    );
    assert_eq!(
        local(&env, &dir, "user.email").as_deref(),
        Some("dev@studio.example")
    );
    assert_eq!(head(&env, &dir), before, "la storia non cambia");
}

#[test]
fn owner_only_keeps_repo_name_from_origin_and_does_not_pin_without_local_account() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));

    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Ora: https://github.com/devstudio/VETRINA.git",
        ))
        .stdout(predicate::str::contains("Account: dev"));

    assert_eq!(
        origin(&env, &dir),
        "https://github.com/devstudio/VETRINA.git"
    );
    assert_eq!(
        local(&env, &dir, "ghswitch.account"),
        None,
        "nessuna scelta fissata: segue il proprietario"
    );
    assert_eq!(
        local(&env, &dir, "user.email"),
        None,
        "l'identità la sistema l'hook, non owner"
    );
}

#[test]
fn owner_is_written_as_github_spells_it() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/DEVSTUDIO/vetrina",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/elenab/vetrina"));

    cmd(&env, &server.base_url(), "")
        .args(["owner", "DEVSTUDIO"])
        .current_dir(&dir)
        .assert()
        .success();
    assert_eq!(
        origin(&env, &dir),
        "https://github.com/devstudio/VETRINA.git"
    );
}

#[test]
fn without_origin_adds_it_using_the_folder_name() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(&server, "/repos/elenab/p", TOKEN_PERS, "elenab/p");
    let dir = env.repo("p", None);

    cmd(&env, &server.base_url(), "")
        .args(["owner", "elenab"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains("Prima: nessun remote"))
        .stdout(predicate::str::contains(
            "Ora: https://github.com/elenab/p.git",
        ));
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/p.git");
}

#[test]
fn ssh_origin_stays_ssh_with_a_note_about_the_credential_helper() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("git@github.com:elenab/VETRINA.git"));

    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Ora: git@github.com:devstudio/VETRINA.git",
        ))
        .stdout(predicate::str::contains("solo HTTPS"));
    assert_eq!(origin(&env, &dir), "git@github.com:devstudio/VETRINA.git");
}

#[test]
fn declining_the_pin_keeps_the_explicit_account() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));
    env.cmd()
        .args(["use", "personale"])
        .current_dir(&dir)
        .assert()
        .success();

    cmd(&env, &server.base_url(), "n")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains("Account: personale"));
    assert_eq!(
        origin(&env, &dir),
        "https://github.com/devstudio/VETRINA.git"
    );
    assert_eq!(
        local(&env, &dir, "ghswitch.account").as_deref(),
        Some("personale")
    );
}

#[test]
fn local_account_already_matching_is_not_asked_about() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));
    env.cmd()
        .args(["use", "dev"])
        .current_dir(&dir)
        .assert()
        .success();
    // Nessuna risposta disponibile: se chiedesse, fallirebbe.
    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .success();
    assert_eq!(
        local(&env, &dir, "ghswitch.account").as_deref(),
        Some("dev")
    );
}

#[test]
fn no_argument_chooses_among_all_owners() {
    let env = seeded();
    let server = MockServer::start();
    // Voci: devstudio, studio-org, elenab → 2 = elenab.
    mock_exists(
        &server,
        "/repos/elenab/VETRINA",
        TOKEN_PERS,
        "elenab/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/devstudio/VETRINA.git"));

    cmd(&env, &server.base_url(), "2")
        .arg("owner")
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Ora: https://github.com/elenab/VETRINA.git",
        ))
        .stdout(predicate::str::contains("Account: personale"));
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/VETRINA.git");
}

// ----------------------------------------------------------- repo non esistente

#[test]
fn missing_repo_create_posts_private_repo_then_updates_url() {
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/devstudio/nuovo");
    mock_user(&server, TOKEN_DEV, "devstudio");
    let post = server.mock(|when, then| {
        when.method(POST)
            .path("/user/repos")
            .header("authorization", format!("Bearer {TOKEN_DEV}"))
            .json_body(json!({ "name": "nuovo", "private": true }));
        then.status(201).json_body(repo_body("devstudio/nuovo"));
    });
    let dir = env.repo("p", Some("https://github.com/elenab/vecchio.git"));
    env.commit_empty(&dir, "uno");
    let before = head(&env, &dir);

    cmd(&env, &server.base_url(), "0;y")
        .args(["owner", "devstudio/nuovo"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Ora: https://github.com/devstudio/nuovo.git",
        ));
    post.assert();
    assert_eq!(origin(&env, &dir), "https://github.com/devstudio/nuovo.git");
    assert_eq!(head(&env, &dir), before);
}

#[test]
fn missing_repo_under_an_organization_is_created_in_the_org() {
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/studio-org/nuovo");
    mock_user(&server, TOKEN_DEV, "devstudio");
    let post = server.mock(|when, then| {
        when.method(POST)
            .path("/orgs/studio-org/repos")
            .json_body(json!({ "name": "nuovo", "private": true }));
        then.status(201).json_body(repo_body("studio-org/nuovo"));
    });
    let dir = env.repo("p", Some("https://github.com/elenab/vecchio.git"));

    cmd(&env, &server.base_url(), "0;y")
        .args(["owner", "studio-org/nuovo"])
        .current_dir(&dir)
        .assert()
        .success();
    post.assert();
    assert_eq!(
        origin(&env, &dir),
        "https://github.com/studio-org/nuovo.git"
    );
}

#[test]
fn missing_repo_declining_the_second_confirm_changes_nothing() {
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/devstudio/nuovo");
    let post = server.mock(|when, then| {
        when.method(POST);
        then.status(201).json_body(repo_body("devstudio/nuovo"));
    });
    let dir = env.repo("p", Some("https://github.com/elenab/vecchio.git"));

    cmd(&env, &server.base_url(), "0;n")
        .args(["owner", "devstudio/nuovo"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains("Annullato"));
    assert_eq!(post.calls(), 0);
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/vecchio.git");
}

#[test]
fn missing_repo_save_anyway_writes_the_address_as_typed_without_creating() {
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/DevStudio/nuovo");
    let post = server.mock(|when, then| {
        when.method(POST);
        then.status(201).json_body(repo_body("x/y"));
    });
    let dir = env.repo("p", Some("https://github.com/elenab/vecchio.git"));

    cmd(&env, &server.base_url(), "1")
        .args(["owner", "DevStudio/nuovo"])
        .current_dir(&dir)
        .assert()
        .success();
    assert_eq!(post.calls(), 0);
    assert_eq!(origin(&env, &dir), "https://github.com/DevStudio/nuovo.git");
}

#[test]
fn missing_repo_cancel_leaves_the_url_and_history_untouched() {
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/devstudio/nuovo");
    let dir = env.repo("p", Some("https://github.com/elenab/vecchio.git"));
    env.commit_empty(&dir, "uno");
    let before = head(&env, &dir);

    cmd(&env, &server.base_url(), "2")
        .args(["owner", "devstudio/nuovo"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains("Annullato"));
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/vecchio.git");
    assert_eq!(head(&env, &dir), before);
}

#[test]
fn missing_repo_without_a_way_to_ask_fails_and_changes_nothing() {
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/devstudio/nuovo");
    let dir = env.repo("p", Some("https://github.com/elenab/vecchio.git"));

    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio/nuovo"])
        .current_dir(&dir)
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Non posso chiedertelo"));
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/vecchio.git");
}

// ------------------------------------------------------------------- errori

#[test]
fn unknown_owner_is_an_error_suggesting_add() {
    let env = seeded();
    let server = MockServer::start();
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));

    cmd(&env, &server.base_url(), "")
        .args(["owner", "sconosciuto"])
        .current_dir(&dir)
        .assert()
        .failure()
        .code(1)
        .stderr(
            predicate::str::contains("sconosciuto").and(predicate::str::contains("ghswitch add")),
        );
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/VETRINA.git");
}

#[test]
fn network_error_is_reported_and_the_url_is_unchanged() {
    let env = seeded();
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));

    cmd(&env, "http://127.0.0.1:1", "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Non riesco a contattare GitHub"));
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/VETRINA.git");
}

#[test]
fn missing_token_points_to_add() {
    let env = TestEnv::new();
    env.seed_accounts(
        &[account(
            "dev",
            "devstudio",
            "dev@studio.example",
            &["devstudio"],
        )],
        None,
    );
    let server = MockServer::start();
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));

    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .failure()
        .code(1)
        .stderr(
            predicate::str::contains("token").and(predicate::str::contains("ghswitch add dev")),
        );
}

#[test]
fn invalid_argument_is_rejected() {
    let env = seeded();
    let server = MockServer::start();
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));
    for bad in ["a/b/c", "dev studio", "/repo", "devstudio/"] {
        cmd(&env, &server.base_url(), "")
            .args(["owner", bad])
            .current_dir(&dir)
            .assert()
            .failure()
            .code(1)
            .stderr(predicate::str::contains("owner/repo"));
    }
}

#[test]
fn outside_a_repo_is_an_error() {
    let env = seeded();
    let server = MockServer::start();
    let plain = env.work.join("niente-git");
    std::fs::create_dir_all(&plain).unwrap();
    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&plain)
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Non sei in un progetto git"));
}

// ------------------------------------------------- correzioni della revisione

#[test]
fn non_github_origin_is_refused_before_any_api_call() {
    let env = seeded();
    let server = MockServer::start();
    let any = server.mock(|when, then| {
        when.any_request();
        then.status(200).json_body(json!({}));
    });
    let dir = env.repo("p", Some("https://gitlab.com/elenab/VETRINA.git"));

    cmd(&env, &server.base_url(), "0;y")
        .args(["owner", "devstudio/VETRINA"])
        .current_dir(&dir)
        .assert()
        .failure()
        .code(1)
        .stderr(
            predicate::str::contains("https://gitlab.com/elenab/VETRINA.git")
                .and(predicate::str::contains("non è un remote GitHub"))
                .and(predicate::str::contains("git remote add github")),
        );
    assert_eq!(any.calls(), 0, "nessuna chiamata all'API");
    assert_eq!(origin(&env, &dir), "https://gitlab.com/elenab/VETRINA.git");
}

#[test]
fn non_github_pushurl_is_refused_too() {
    let env = seeded();
    let server = MockServer::start();
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));
    env.git(
        &dir,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "https://gitlab.com/elenab/VETRINA.git",
        ],
    );

    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .failure()
        .code(1)
        .stderr(
            predicate::str::contains("pushurl").and(predicate::str::contains(
                "https://gitlab.com/elenab/VETRINA.git",
            )),
        );
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/VETRINA.git");
}

#[test]
fn pushurl_is_updated_in_its_own_form_and_shown() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));
    env.git(
        &dir,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "git@github.com:elenab/VETRINA.git",
        ],
    );

    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Prima (push): git@github.com:elenab/VETRINA.git",
        ))
        .stdout(predicate::str::contains(
            "Ora (push): git@github.com:devstudio/VETRINA.git",
        ));
    assert_eq!(
        origin(&env, &dir),
        "https://github.com/devstudio/VETRINA.git"
    );
    assert_eq!(
        env.git(&dir, &["config", "--get", "remote.origin.pushurl"]),
        "git@github.com:devstudio/VETRINA.git"
    );
}

#[test]
fn stored_url_is_used_not_the_insteadof_rewrite() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));
    env.git(
        &dir,
        &[
            "config",
            "url.git@github.com:.insteadOf",
            "https://github.com/",
        ],
    );

    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Prima: https://github.com/elenab/VETRINA.git",
        ))
        .stdout(predicate::str::contains(
            "Ora: https://github.com/devstudio/VETRINA.git",
        ));
    assert_eq!(
        env.git(&dir, &["config", "--get", "remote.origin.url"]),
        "https://github.com/devstudio/VETRINA.git"
    );
}

#[test]
fn pin_naming_a_nonexistent_account_is_not_asked_about() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));
    env.git(&dir, &["config", "--local", "ghswitch.account", "fantasma"]);

    // Nessuna risposta disponibile: se chiedesse, fallirebbe.
    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains("Account: dev"));
    assert_eq!(
        origin(&env, &dir),
        "https://github.com/devstudio/VETRINA.git"
    );
    assert_eq!(
        local(&env, &dir, "ghswitch.account").as_deref(),
        Some("fantasma"),
        "la config locale non si tocca"
    );
}

#[test]
fn cannot_ask_the_pin_question_is_an_error_and_changes_nothing() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));
    env.cmd()
        .args(["use", "personale"])
        .current_dir(&dir)
        .assert()
        .success();

    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .failure()
        .code(1)
        .stderr(
            predicate::str::contains("Non posso chiedertelo")
                .and(predicate::str::contains("ghswitch use dev")),
        );
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/VETRINA.git");
    assert_eq!(
        local(&env, &dir, "ghswitch.account").as_deref(),
        Some("personale")
    );
}

#[test]
fn create_is_not_posted_when_the_pin_question_cannot_be_asked() {
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/devstudio/nuovo");
    mock_user(&server, TOKEN_DEV, "devstudio");
    let post = server.mock(|when, then| {
        when.method(POST);
        then.status(201).json_body(repo_body("devstudio/nuovo"));
    });
    let dir = env.repo("p", Some("https://github.com/elenab/vecchio.git"));
    env.cmd()
        .args(["use", "personale"])
        .current_dir(&dir)
        .assert()
        .success();

    // «Crealo» e conferma, poi la domanda sul cambio di account resta senza risposta.
    cmd(&env, &server.base_url(), "0;y")
        .args(["owner", "devstudio/nuovo"])
        .current_dir(&dir)
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Non posso chiedertelo"));
    assert_eq!(
        post.calls(),
        0,
        "niente di irreversibile prima delle risposte"
    );
    assert_eq!(origin(&env, &dir), "https://github.com/elenab/vecchio.git");
}

#[test]
fn create_posts_only_after_all_questions_are_answered() {
    // L'ordine delle domande: creazione (scelta + conferma), poi cambio di account, poi il POST.
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/devstudio/nuovo");
    mock_user(&server, TOKEN_DEV, "devstudio");
    let post = server.mock(|when, then| {
        when.method(POST).path("/user/repos");
        then.status(201).json_body(repo_body("devstudio/nuovo"));
    });
    let dir = env.repo("p", Some("https://github.com/elenab/vecchio.git"));
    env.cmd()
        .args(["use", "personale"])
        .current_dir(&dir)
        .assert()
        .success();

    cmd(&env, &server.base_url(), "0;y;y")
        .args(["owner", "devstudio/nuovo"])
        .current_dir(&dir)
        .assert()
        .success();
    assert_eq!(post.calls(), 1);
    assert_eq!(
        local(&env, &dir, "ghswitch.account").as_deref(),
        Some("dev")
    );
}

#[test]
fn owner_updates_an_existing_local_identity_without_pinning() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/VETRINA",
        TOKEN_DEV,
        "devstudio/VETRINA",
    );
    let dir = env.repo("p", Some("https://github.com/elenab/VETRINA.git"));
    env.git(&dir, &["config", "user.name", "Nome personale"]);
    env.git(&dir, &["config", "user.email", "elena@example.com"]);

    cmd(&env, &server.base_url(), "")
        .args(["owner", "devstudio"])
        .current_dir(&dir)
        .assert()
        .success();
    assert_eq!(local(&env, &dir, "ghswitch.account"), None);
    assert_eq!(
        local(&env, &dir, "user.email").as_deref(),
        Some("dev@studio.example"),
        "il prossimo commit non va bloccato"
    );
    assert_eq!(local(&env, &dir, "user.name").as_deref(), Some("Nome dev"));
}

#[test]
fn create_flag_creates_a_private_repo_without_asking() {
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/devstudio/nuovo");
    mock_user(&server, TOKEN_DEV, "devstudio");
    let post = server.mock(|when, then| {
        when.method(POST)
            .path("/user/repos")
            .json_body(json!({ "name": "nuovo", "private": true }));
        then.status(201).json_body(repo_body("devstudio/nuovo"));
    });
    let dir = env.repo("p", None);

    cmd(&env, &server.base_url(), "")
        .args(["owner", "--create", "--", "devstudio/nuovo"])
        .current_dir(&dir)
        .assert()
        .success();
    post.assert();
    assert_eq!(origin(&env, &dir), "https://github.com/devstudio/nuovo.git");
}

#[test]
fn create_flag_asks_before_linking_a_repo_that_already_exists() {
    let env = seeded();
    let server = MockServer::start();
    mock_exists(
        &server,
        "/repos/devstudio/sito",
        TOKEN_DEV,
        "devstudio/sito",
    );
    let post = server.mock(|when, then| {
        when.method(POST);
        then.status(500);
    });
    let dir = env.repo("p", None);
    let run = |answers: &str| {
        cmd(&env, &server.base_url(), answers)
            .args(["owner", "--create", "--", "devstudio/sito"])
            .current_dir(&dir)
            .assert()
    };

    run("")
        .failure()
        .stderr(predicate::str::contains("c'è già devstudio/sito"));
    assert_eq!(local(&env, &dir, "remote.origin.url"), None);
    run("n")
        .success()
        .stdout(predicate::str::contains("Annullato"));
    assert_eq!(local(&env, &dir, "remote.origin.url"), None);
    run("y").success();
    assert_eq!(origin(&env, &dir), "https://github.com/devstudio/sito.git");
    post.assert_calls(0);
}

#[test]
fn create_flag_with_public_creates_a_public_repo() {
    let env = seeded();
    let server = MockServer::start();
    mock_missing(&server, "/repos/devstudio/aperto");
    mock_user(&server, TOKEN_DEV, "devstudio");
    let post = server.mock(|when, then| {
        when.method(POST)
            .path("/user/repos")
            .json_body(json!({ "name": "aperto", "private": false }));
        then.status(201).json_body(json!({
            "full_name": "devstudio/aperto", "private": false, "updated_at": "2026-01-02T03:04:05Z",
            "clone_url": "https://github.com/devstudio/aperto.git"
        }));
    });
    let dir = env.repo("p", None);
    cmd(&env, &server.base_url(), "")
        .args(["owner", "--create", "--public", "--", "devstudio/aperto"])
        .current_dir(&dir)
        .assert()
        .success()
        .stdout(predicate::str::contains("(pubblico)"));
    post.assert();
}
