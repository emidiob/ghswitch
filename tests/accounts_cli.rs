mod common;

use common::TestEnv;
use ghswitch::accounts::{Account, AccountStore};
use ghswitch::tokens::{FileStore, TokenStore};
use httpmock::prelude::*;
use predicates::prelude::*;
use serde_json::json;

const TOKEN: &str = "ghp_TOKEN_DI_PROVA_123";

fn account(name: &str, login: &str, email: &str, owners: &[&str]) -> Account {
    Account {
        name: name.into(),
        login: login.into(),
        commit_name: format!("Nome {name}"),
        commit_email: email.into(),
        owners: owners.iter().map(|o| o.to_string()).collect(),
    }
}

/// Un `ghswitch` che parla col server finto e con le risposte date.
fn cmd(env: &TestEnv, server: &MockServer, answers: &str) -> assert_cmd::Command {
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
    c.env("GHSWITCH_API_URL", server.base_url())
        .env("GHSWITCH_TEST_ANSWERS", answers);
    c
}

/// `/user` (login + scope) e `/user/orgs`.
fn mock_github(server: &MockServer, login: &str, scopes: &str, orgs: &[&str]) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/user")
            .header("authorization", format!("Bearer {TOKEN}"));
        then.status(200)
            .header("X-OAuth-Scopes", scopes)
            .json_body(json!({ "login": login }));
    });
    let body: Vec<_> = orgs.iter().map(|o| json!({ "login": o })).collect();
    server.mock(|when, then| {
        when.method(GET).path("/user/orgs");
        then.status(200).json_body(body.clone());
    });
}

fn load(env: &TestEnv) -> AccountStore {
    let text = std::fs::read_to_string(env.config_dir.join("accounts.toml")).unwrap_or_default();
    toml::from_str(&text).unwrap()
}

fn token(env: &TestEnv, name: &str) -> Option<String> {
    FileStore::new(&env.token_file).get(name).unwrap()
}

fn seeded() -> TestEnv {
    let env = TestEnv::new();
    env.seed_accounts(
        &[
            account("dev", "devstudio", "dev@studio.example", &["devstudio"]),
            account("personale", "elenab", "elena@example.com", &["elenab"]),
        ],
        Some("personale"),
    );
    env.seed_token("dev", "vecchio-dev");
    env.seed_token("personale", "vecchio-pers");
    env
}

fn setup(env: &TestEnv) {
    env.cmd().args(["setup", "--yes"]).assert().success();
}

// ------------------------------------------------------------------ add

#[test]
fn add_creates_the_account_with_login_owners_and_token_outside_accounts_toml() {
    let env = TestEnv::new();
    let server = MockServer::start();
    mock_github(&server, "devstudio", "repo, read:org", &["studio-org"]);
    cmd(
        &env,
        &server,
        &format!("dev;Dev Studio;dev@studio.example;{TOKEN};all"),
    )
    .arg("add")
    .assert()
    .success()
    .stdout(predicate::str::contains("devstudio, studio-org"))
    .stdout(predicate::str::contains(TOKEN).not())
    .stderr(predicate::str::contains(TOKEN).not());

    let store = load(&env);
    let a = store.get("dev").expect("account creato");
    assert_eq!(a.login, "devstudio");
    assert_eq!(a.commit_name, "Dev Studio");
    assert_eq!(a.commit_email, "dev@studio.example");
    assert_eq!(a.owners, vec!["devstudio", "studio-org"]);
    assert_eq!(token(&env, "dev").as_deref(), Some(TOKEN));
    assert!(
        !std::fs::read_to_string(env.config_dir.join("accounts.toml"))
            .unwrap()
            .contains(TOKEN)
    );
}

#[test]
fn add_with_the_name_as_argument_asks_only_the_rest() {
    let env = TestEnv::new();
    let server = MockServer::start();
    mock_github(&server, "elenab", "repo,read:org", &[]);
    cmd(&env, &server, &format!("Elena;e@x.it;{TOKEN};0"))
        .args(["add", "personale"])
        .assert()
        .success();
    assert_eq!(load(&env).get("personale").unwrap().owners, vec!["elenab"]);
}

#[test]
fn add_lets_the_user_pick_a_subset_of_owners() {
    let env = TestEnv::new();
    let server = MockServer::start();
    mock_github(&server, "devstudio", "repo, read:org", &["org-a", "org-b"]);
    cmd(&env, &server, &format!("dev;N;n@x.it;{TOKEN};0,2"))
        .arg("add")
        .assert()
        .success();
    assert_eq!(
        load(&env).get("dev").unwrap().owners,
        vec!["devstudio", "org-b"]
    );
}

#[test]
fn add_without_setup_does_not_touch_the_global_gitconfig_and_points_to_setup() {
    let env = TestEnv::new();
    std::fs::write(&env.gitconfig, "[user]\n\tname = x\n").unwrap();
    let server = MockServer::start();
    mock_github(&server, "devstudio", "repo, read:org", &[]);
    cmd(&env, &server, &format!("dev;N;n@x.it;{TOKEN};all"))
        .arg("add")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Per attivarlo lancia `ghswitch setup`.",
        ));
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        "[user]\n\tname = x\n"
    );
    assert!(
        env.config_dir.join("git/dev.gitconfig").exists(),
        "il file d'identità va scritto comunque"
    );
}

#[test]
fn add_after_setup_regenerates_the_include_blocks() {
    let env = seeded();
    setup(&env);
    let server = MockServer::start();
    mock_github(&server, "fm", "repo, read:org", &["fm-org"]);
    cmd(&env, &server, &format!("fm;Fm;fm@x.it;{TOKEN};all"))
        .arg("add")
        .assert()
        .success()
        .stdout(predicate::str::contains("ghswitch setup").not());
    let global = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(
        global.contains(&ghswitch::gitconfig::ci_glob("fm-org")),
        "{global}"
    );
    let repo = env.repo("r", Some("https://github.com/fm-org/x.git"));
    assert_eq!(env.git(&repo, &["config", "user.email"]), "fm@x.it");
}

#[test]
fn add_reports_missing_scopes() {
    let env = TestEnv::new();
    let server = MockServer::start();
    mock_github(&server, "devstudio", "repo", &[]);
    cmd(&env, &server, &format!("dev;N;n@x.it;{TOKEN};all"))
        .arg("add")
        .assert()
        .success()
        .stdout(predicate::str::contains("read:org"));
}

#[test]
fn add_with_an_invalid_token_fails_and_creates_nothing() {
    let env = TestEnv::new();
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/user");
        then.status(401)
            .json_body(json!({"message": "Bad credentials"}));
    });
    cmd(&env, &server, &format!("dev;N;n@x.it;{TOKEN};all"))
        .arg("add")
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("token non valido o scaduto"))
        .stderr(predicate::str::contains(TOKEN).not());
    assert!(load(&env).accounts.is_empty());
    assert_eq!(token(&env, "dev"), None);
}

#[test]
fn add_with_an_owner_already_assigned_fails_citing_use_and_saves_nothing() {
    let env = seeded();
    let server = MockServer::start();
    // Un altro profilo con lo stesso login: il proprietario `devstudio` è già dell'account `dev`.
    mock_github(&server, "devstudio", "repo, read:org", &[]);
    cmd(&env, &server, &format!("dev2;N;n@x.it;{TOKEN};all"))
        .arg("add")
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("ghswitch use"))
        .stderr(predicate::str::contains("devstudio"));
    let store = load(&env);
    assert!(store.get("dev2").is_none());
    assert_eq!(store.accounts.len(), 2);
    assert_eq!(token(&env, "dev2"), None);
}

#[test]
fn add_without_a_terminal_for_the_token_exits_1_and_never_takes_it_from_env_or_args() {
    let env = TestEnv::new();
    let server = MockServer::start();
    mock_github(&server, "devstudio", "repo, read:org", &[]);
    // Il nome, il nome commit e l'email ci sono; il token no (non c'è un terminale).
    cmd(&env, &server, "dev;N;n@x.it")
        .arg("add")
        .env("GHSWITCH_TOKEN", TOKEN)
        .env("GITHUB_TOKEN", TOKEN)
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("terminale"));
    assert!(load(&env).accounts.is_empty());
    assert_eq!(token(&env, "dev"), None);
}

#[test]
fn add_rejects_an_invalid_name_before_asking_for_anything_else() {
    let env = TestEnv::new();
    let server = MockServer::start();
    cmd(&env, &server, "")
        .args(["add", "Nome Sbagliato"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("non è valido"));
}

#[test]
fn add_rejects_an_email_without_at() {
    let env = TestEnv::new();
    let server = MockServer::start();
    cmd(&env, &server, "dev;N;non-una-email")
        .arg("add")
        .assert()
        .failure()
        .stderr(predicate::str::contains("email"));
}

#[test]
fn add_cancelled_at_the_owner_choice_saves_nothing() {
    let env = TestEnv::new();
    let server = MockServer::start();
    mock_github(&server, "devstudio", "repo, read:org", &[]);
    cmd(&env, &server, &format!("dev;N;n@x.it;{TOKEN}")) // nessuna risposta per i proprietari
        .arg("add")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Annullato"));
    assert!(load(&env).accounts.is_empty());
    assert_eq!(token(&env, "dev"), None);
}

#[test]
fn add_continues_with_the_login_only_when_the_organizations_cannot_be_read() {
    let env = TestEnv::new();
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/user");
        then.status(200)
            .header("X-OAuth-Scopes", "repo")
            .json_body(json!({"login": "devstudio"}));
    });
    server.mock(|when, then| {
        when.method(GET).path("/user/orgs");
        then.status(403).header("X-GitHub-SSO", "required");
    });
    cmd(&env, &server, &format!("dev;N;n@x.it;{TOKEN};all"))
        .arg("add")
        .assert()
        .success()
        .stdout(predicate::str::contains("SSO"));
    assert_eq!(load(&env).get("dev").unwrap().owners, vec!["devstudio"]);
}

#[test]
fn add_on_an_existing_name_replaces_only_the_token() {
    let env = seeded();
    let before = std::fs::read_to_string(env.config_dir.join("accounts.toml")).unwrap();
    let server = MockServer::start();
    mock_github(&server, "DevStudio", "repo, read:org", &["altra-org"]);
    // Solo il token: nessuna domanda su nome, email o proprietari.
    cmd(&env, &server, TOKEN)
        .args(["add", "dev"])
        .assert()
        .success()
        .stdout(predicate::str::contains("aggiorno solo il token"));
    assert_eq!(token(&env, "dev").as_deref(), Some(TOKEN));
    assert_eq!(token(&env, "personale").as_deref(), Some("vecchio-pers"));
    assert_eq!(
        std::fs::read_to_string(env.config_dir.join("accounts.toml")).unwrap(),
        before
    );
}

#[test]
fn add_on_an_existing_name_with_a_token_of_another_login_changes_nothing() {
    let env = seeded();
    let server = MockServer::start();
    mock_github(&server, "qualcun-altro", "repo, read:org", &[]);
    cmd(&env, &server, TOKEN)
        .args(["add", "dev"])
        .assert()
        .failure()
        .code(1)
        .stderr(
            predicate::str::contains("qualcun-altro").and(predicate::str::contains("devstudio")),
        )
        .stderr(predicate::str::contains(TOKEN).not());
    assert_eq!(token(&env, "dev").as_deref(), Some("vecchio-dev"));
}

#[test]
fn add_on_an_existing_name_with_a_rejected_token_keeps_the_old_one() {
    let env = seeded();
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/user");
        then.status(401);
    });
    cmd(&env, &server, TOKEN)
        .args(["add", "dev"])
        .assert()
        .failure()
        .code(1);
    assert_eq!(token(&env, "dev").as_deref(), Some("vecchio-dev"));
}

// ----------------------------------------------------------------- list

#[test]
fn list_shows_name_login_email_owners_and_default_but_no_token() {
    let env = seeded();
    env.cmd()
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("dev").and(predicate::str::contains("devstudio")))
        .stdout(predicate::str::contains("dev@studio.example"))
        .stdout(predicate::str::contains(
            "personale  elenab     elena@example.com   elenab  [predefinito]",
        ))
        .stdout(predicate::str::contains("vecchio").not());
}

#[test]
fn list_with_no_accounts_points_to_add() {
    let env = TestEnv::new();
    env.cmd()
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("ghswitch add"));
}

// --------------------------------------------------------------- remove

#[test]
fn remove_deletes_account_token_identity_file_and_include_blocks() {
    let env = seeded();
    setup(&env);
    let identity = env.config_dir.join("git/dev.gitconfig");
    assert!(identity.exists());
    let before = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(before.contains(&ghswitch::gitconfig::ci_glob("devstudio")));

    env.cmd().args(["remove", "dev"]).assert().success();

    let store = load(&env);
    assert!(store.get("dev").is_none());
    assert!(store.get("personale").is_some());
    assert_eq!(token(&env, "dev"), None);
    assert_eq!(token(&env, "personale").as_deref(), Some("vecchio-pers"));
    assert!(!identity.exists());
    let after = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(
        !after.contains(&ghswitch::gitconfig::ci_glob("devstudio")),
        "{after}"
    );
    assert!(!after.contains("dev.gitconfig"), "{after}");
    assert!(
        after.contains(&ghswitch::gitconfig::ci_glob("elenab")),
        "{after}"
    );
    assert!(ghswitch::gitconfig::has_block(&after));
}

#[test]
fn remove_without_setup_leaves_the_global_gitconfig_alone() {
    let env = seeded();
    std::fs::write(&env.gitconfig, "[user]\n\tname = x\n").unwrap();
    env.cmd()
        .args(["remove", "dev"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Per attivarlo lancia `ghswitch setup`.",
        ));
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        "[user]\n\tname = x\n"
    );
    assert!(load(&env).get("dev").is_none());
    assert_eq!(token(&env, "dev"), None);
}

#[test]
fn remove_unknown_account_fails() {
    let env = seeded();
    env.cmd()
        .args(["remove", "nessuno"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains(
            "Nessun account chiamato \"nessuno\"",
        ));
    assert_eq!(load(&env).accounts.len(), 2);
}

#[test]
fn remove_the_default_account_clears_the_default() {
    let env = seeded();
    env.cmd().args(["remove", "personale"]).assert().success();
    assert_eq!(load(&env).default, None);
}

// -------------------------------------------------------------- default

#[test]
fn default_sets_the_default_and_updates_the_global_identity_after_setup() {
    let env = seeded();
    setup(&env);
    let repo = env.repo("senza-remote", None);
    assert_eq!(
        env.git(&repo, &["config", "user.email"]),
        "elena@example.com"
    );
    env.cmd().args(["default", "dev"]).assert().success();
    assert_eq!(load(&env).default.as_deref(), Some("dev"));
    assert_eq!(
        env.git(&repo, &["config", "user.email"]),
        "dev@studio.example"
    );
}

#[test]
fn default_without_setup_saves_but_does_not_touch_the_global_gitconfig() {
    let env = seeded();
    env.cmd()
        .args(["default", "dev"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Per attivarlo lancia `ghswitch setup`.",
        ));
    assert_eq!(load(&env).default.as_deref(), Some("dev"));
    assert_eq!(std::fs::read_to_string(&env.gitconfig).unwrap(), "");
}

#[test]
fn default_unknown_account_fails_and_keeps_the_current_default() {
    let env = seeded();
    env.cmd()
        .args(["default", "nessuno"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Nessun account chiamato"));
    assert_eq!(load(&env).default.as_deref(), Some("personale"));
}

// ------------------------------------------- primo account = predefinito

#[test]
fn first_add_becomes_the_default_and_the_second_does_not_change_it() {
    let env = TestEnv::new();
    let server = MockServer::start();
    mock_github(&server, "devstudio", "repo, read:org", &[]);
    cmd(&env, &server, &format!("dev;N;n@x.it;{TOKEN};all"))
        .arg("add")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Account predefinito: dev (cambialo con `ghswitch default <nome>`).",
        ));
    assert_eq!(load(&env).default.as_deref(), Some("dev"));

    let server2 = MockServer::start();
    mock_github(&server2, "elenab", "repo, read:org", &[]);
    cmd(&env, &server2, &format!("pers;N2;n2@x.it;{TOKEN};all"))
        .arg("add")
        .assert()
        .success()
        .stdout(predicate::str::contains("Account predefinito").not());
    let store = load(&env);
    assert_eq!(store.default.as_deref(), Some("dev"));
    assert_eq!(store.accounts.len(), 2);
}

#[test]
fn first_add_after_setup_puts_its_identity_in_the_global_user() {
    let env = TestEnv::new();
    // Un account senza predefinito, `setup` fatto: il prossimo `add` è "il primo" a diventarlo.
    env.seed_accounts(
        &[account("vecchio", "vecchio", "vecchio@x.it", &["vecchio"])],
        None,
    );
    setup(&env);
    let server = MockServer::start();
    mock_github(&server, "devstudio", "repo, read:org", &[]);
    cmd(
        &env,
        &server,
        &format!("dev;Dev Studio;dev@studio.example;{TOKEN};all"),
    )
    .arg("add")
    .assert()
    .success();
    assert_eq!(load(&env).default.as_deref(), Some("dev"));
    let repo = env.repo("senza-remote", None);
    assert_eq!(
        env.git(&repo, &["config", "user.email"]),
        "dev@studio.example"
    );
    assert_eq!(env.git(&repo, &["config", "user.name"]), "Dev Studio");
}

#[test]
fn add_with_an_existing_default_leaves_it_alone() {
    let env = seeded(); // default = personale
    let server = MockServer::start();
    mock_github(&server, "fm", "repo, read:org", &[]);
    cmd(&env, &server, &format!("fm;Fm;fm@x.it;{TOKEN};all"))
        .arg("add")
        .assert()
        .success();
    assert_eq!(load(&env).default.as_deref(), Some("personale"));
}

// ------------------------------------------- remove dell'account predefinito

fn global_user(env: &TestEnv, key: &str) -> String {
    let repo = env.work.join("probe");
    if !repo.exists() {
        env.repo("probe", None);
    }
    String::from_utf8_lossy(
        &env.git_stdin(&repo, &["config", "--global", "--get", key], "")
            .stdout,
    )
    .trim()
    .to_string()
}

#[test]
fn removing_the_default_after_setup_warns_and_drops_its_global_identity() {
    let env = seeded(); // default = personale
    setup(&env);
    assert_eq!(global_user(&env, "user.email"), "elena@example.com");
    env.cmd()
        .args(["remove", "personale"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Nessun account predefinito: impostalo con `ghswitch default <nome>`.",
        ));
    assert_eq!(load(&env).default, None);
    assert_eq!(global_user(&env, "user.email"), "");
    assert_eq!(global_user(&env, "user.name"), "");
    // Il resto del blocco ghswitch c'è ancora (l'altro account funziona).
    let global = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(ghswitch::gitconfig::has_block(&global));
    let repo = env.repo("r", Some("https://github.com/devstudio/x.git"));
    assert_eq!(
        env.git(&repo, &["config", "user.email"]),
        "dev@studio.example"
    );
}

#[test]
fn removing_the_default_keeps_a_global_identity_the_user_changed_since() {
    let env = seeded();
    setup(&env);
    let probe = env.repo("probe", None);
    env.git(
        &probe,
        &["config", "--global", "user.email", "altra@mia.it"],
    );
    env.cmd().args(["remove", "personale"]).assert().success();
    assert_eq!(global_user(&env, "user.email"), "altra@mia.it"); // non era più quella dell'account
    assert_eq!(global_user(&env, "user.name"), ""); // quello sì, coincideva
}

#[test]
fn removing_the_default_without_setup_still_warns_and_leaves_the_global_alone() {
    let env = seeded();
    std::fs::write(&env.gitconfig, "[user]\n\temail = elena@example.com\n").unwrap();
    env.cmd()
        .args(["remove", "personale"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Nessun account predefinito: impostalo con `ghswitch default <nome>`.",
        ));
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        "[user]\n\temail = elena@example.com\n"
    );
}

#[test]
fn removing_a_non_default_account_keeps_the_default_identity() {
    let env = seeded();
    setup(&env);
    env.cmd()
        .args(["remove", "dev"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Nessun account predefinito").not());
    assert_eq!(global_user(&env, "user.email"), "elena@example.com");
}

#[test]
fn remove_succeeds_with_a_warning_when_the_token_cannot_be_deleted() {
    let env = seeded();
    setup(&env);
    std::fs::write(&env.token_file, "non è json").unwrap(); // l'archivio token è illeggibile
    env.cmd()
        .args(["remove", "dev"])
        .assert()
        .success()
        .stderr(predicate::str::contains("Attenzione").and(predicate::str::contains("token")));
    assert!(load(&env).get("dev").is_none());
    // La sincronizzazione è avvenuta comunque: niente file d'identità né includeIf dell'account.
    assert!(!env.config_dir.join("git/dev.gitconfig").exists());
    let after = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(!after.contains(&ghswitch::gitconfig::ci_glob("devstudio")));
}

// ------------------------------------------- `git config --global` scritto dopo setup

/// Le chiavi che `git config --global` mette nel blocco (ultima `[core]` / `[credential "https://github.com"]`).
fn write_user_keys_after_setup(env: &TestEnv) {
    env.git(&env.work, &["config", "--global", "core.editor", "vim"]);
    env.git(
        &env.work,
        &[
            "config",
            "--global",
            "credential.https://github.com.username",
            "devstudio",
        ],
    );
    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    let block = ghswitch::gitconfig::current_blocks(&text);
    assert!(
        block.contains("editor = vim"),
        "il test riproduce il caso: {text}"
    );
}

fn assert_user_keys_kept(env: &TestEnv) {
    assert_eq!(global_user(env, "core.editor"), "vim");
    assert_eq!(
        global_user(env, "credential.https://github.com.username"),
        "devstudio"
    );
    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    let block = ghswitch::gitconfig::current_blocks(&text);
    assert!(
        !block.contains("editor") && !block.contains("username"),
        "{text}"
    );
    assert!(text.matches("[core]").count() <= 2, "{text}");
    assert!(
        text.matches("[credential \"https://github.com\"]").count() <= 2,
        "{text}"
    );
}

#[test]
fn keys_written_after_setup_survive_default_and_repeated_syncs() {
    let env = seeded();
    setup(&env);
    write_user_keys_after_setup(&env);
    env.cmd()
        .args(["default", "dev"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("core.editor")
                .and(predicate::str::contains("con lo stesso valore")),
        );
    assert_user_keys_kept(&env);
    // Il credential helper di ghswitch resta l'ultimo, dopo l'azzeramento.
    let helpers = global_user(&env, "credential.https://github.com.helper");
    assert!(helpers.contains("credential"), "{helpers}");

    let once = std::fs::read_to_string(&env.gitconfig).unwrap();
    env.cmd().args(["default", "dev"]).assert().success();
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        once,
        "idempotente"
    );

    // Una seconda chiave nuova finisce di nuovo nel blocco e va nella stessa sezione di sopra.
    env.git(&env.work, &["config", "--global", "core.pager", "less"]);
    env.cmd().args(["default", "personale"]).assert().success();
    assert_user_keys_kept(&env);
    assert_eq!(global_user(&env, "core.pager"), "less");
}

#[test]
fn keys_written_after_setup_survive_add() {
    let env = seeded();
    setup(&env);
    write_user_keys_after_setup(&env);
    let server = MockServer::start();
    mock_github(&server, "fm", "repo, read:org", &[]);
    cmd(&env, &server, &format!("Fm;fm@x.it;{TOKEN};all"))
        .args(["add", "fm"])
        .assert()
        .success();
    assert_user_keys_kept(&env);
}

#[test]
fn keys_written_after_setup_survive_doctor_fix() {
    let env = seeded();
    setup(&env);
    write_user_keys_after_setup(&env);
    env.cmd().arg("doctor").assert().stdout(
        predicate::str::contains("core.editor").and(predicate::str::contains("doctor --fix")),
    );
    let _ = env.cmd().args(["doctor", "--fix"]).assert(); // esito: dipende da altri controlli
    assert_user_keys_kept(&env);
    env.cmd()
        .arg("doctor")
        .assert()
        .stdout(predicate::str::contains("core.editor").not());
    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert_eq!(
        ghswitch::gitconfig::current_blocks(&text)
            .matches(">>> ghswitch")
            .count(),
        1
    );
}

#[test]
fn keys_written_after_setup_survive_uninstall() {
    let env = seeded();
    std::fs::write(&env.gitconfig, "[alias]\n\tco = checkout\n").unwrap();
    setup(&env);
    write_user_keys_after_setup(&env);
    env.cmd()
        .arg("uninstall")
        .assert()
        .success()
        .stdout(predicate::str::contains("cambiato dopo `setup`"));
    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(!text.contains("ghswitch"), "{text}");
    assert!(text.contains("[alias]\n\tco = checkout\n"), "{text}");
    assert_eq!(global_user(&env, "core.editor"), "vim");
    assert_eq!(
        global_user(&env, "credential.https://github.com.username"),
        "devstudio"
    );
}

/// L'username che `git credential fill` dà per github.com (helper sostituito da uno finto, che dà
/// solo la password: l'username viene dalla config).
fn credential_username(env: &TestEnv) -> String {
    let repo = env.work.join("probe");
    if !repo.exists() {
        env.repo("probe", None);
    }
    let out = env.git_stdin(
        &repo,
        &[
            "-c",
            "credential.helper=",
            "-c",
            "credential.helper=!f() { echo password=finta; }; f",
            "credential",
            "fill",
        ],
        "protocol=https\nhost=github.com\npath=a/b.git\n\n",
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("username=").map(str::to_string))
        .unwrap_or_default()
}

/// Il valore che git usa davvero (tutte le config, `include` compresi).
fn effective(env: &TestEnv, key: &str) -> String {
    let repo = env.work.join("probe");
    if !repo.exists() {
        env.repo("probe", None);
    }
    env.git(&repo, &["config", "--get", key])
}

#[test]
fn moved_key_keeps_its_effect_with_an_include_in_between() {
    let env = seeded();
    std::fs::write(
        env.home.join("local.gitconfig"),
        "[core]\n\teditor = nano\n",
    )
    .unwrap();
    std::fs::write(
        &env.gitconfig,
        "[core]\n\tautocrlf = input\n[include]\n\tpath = local.gitconfig\n",
    )
    .unwrap();
    setup(&env);
    env.git(&env.work, &["config", "--global", "core.editor", "vim"]);
    assert_eq!(effective(&env, "core.editor"), "vim");
    env.cmd().args(["default", "dev"]).assert().success();
    assert_eq!(effective(&env, "core.editor"), "vim", "dopo default");
    env.cmd().args(["default", "dev"]).assert().success();
    assert_eq!(effective(&env, "core.editor"), "vim", "dopo un'altra sync");
    env.cmd().arg("uninstall").assert().success();
    assert_eq!(effective(&env, "core.editor"), "vim", "dopo uninstall");
}

#[test]
fn moved_credential_key_keeps_its_effect_with_a_plain_credential_section_in_between() {
    let env = seeded();
    std::fs::write(
        &env.gitconfig,
        "[credential \"https://github.com\"]\n\tprovider = github\n[credential]\n\tusername = generico\n",
    )
    .unwrap();
    setup(&env);
    env.git(
        &env.work,
        &[
            "config",
            "--global",
            "credential.https://github.com.username",
            "mio",
        ],
    );
    assert_eq!(credential_username(&env), "mio");
    env.cmd().args(["default", "dev"]).assert().success();
    assert_eq!(credential_username(&env), "mio", "dopo default");
    env.cmd().arg("uninstall").assert().success();
    assert_eq!(credential_username(&env), "mio", "dopo uninstall");
}
