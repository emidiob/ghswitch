mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use std::path::Path;
use std::process::Output;

fn account(name: &str, login: &str, email: &str, owners: &[&str]) -> Account {
    Account {
        name: name.into(),
        login: login.into(),
        commit_name: format!("Nome {name}"),
        commit_email: email.into(),
        owners: owners.iter().map(|o| o.to_string()).collect(),
    }
}

/// dev (devstudio, token tok-dev), personale (elenab, token tok-fm, predefinito), `setup --yes` fatto.
fn env() -> TestEnv {
    let env = TestEnv::new();
    env.seed_accounts(
        &[
            account("dev", "devstudio", "dev@studio.example", &["devstudio"]),
            account("personale", "elenab", "elena@example.com", &["elenab"]),
        ],
        Some("personale"),
    );
    env.seed_token("dev", "tok-dev");
    env.seed_token("personale", "tok-fm");
    env.cmd().args(["setup", "--yes"]).assert().success();
    env
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Nessun token deve mai comparire su stderr.
fn no_token_on_stderr(out: &Output) {
    let err = text(&out.stderr);
    assert!(!err.contains("tok-"), "token su stderr: {err}");
}

fn request(path: &str) -> String {
    format!("protocol=https\nhost=github.com\npath={path}\n\n")
}

/// `git credential fill` dentro `dir`: passa dalla vera integrazione di git (helper + useHttpPath).
fn fill(env: &TestEnv, dir: &Path, path: &str, answers: &str) -> Output {
    let out = env.git_stdin_env(
        dir,
        &["credential", "fill"],
        &request(path),
        &[("GHSWITCH_TEST_ANSWERS", answers)],
    );
    no_token_on_stderr(&out);
    out
}

/// `ghswitch credential <op>` diretto, con `input` su stdin, lanciato da `dir`.
fn helper(env: &TestEnv, dir: &Path, op: &str, input: &str, answers: &str) -> Output {
    let out = env
        .cmd()
        .current_dir(dir)
        .env("GHSWITCH_TEST_ANSWERS", answers)
        .args(["credential", op])
        .write_stdin(input.to_string())
        .output()
        .unwrap();
    assert!(out.status.success(), "l'helper esce sempre con 0");
    no_token_on_stderr(&out);
    out
}

#[test]
fn fill_picks_owner_account() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/devstudio/x.git"));
    let out = fill(&env, &repo, "devstudio/x.git", "");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(stdout.contains("username=devstudio"), "{stdout}");
    assert!(stdout.contains("password=tok-dev"), "{stdout}");
}

#[test]
fn fill_uses_the_owner_of_the_operation_not_of_origin() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/devstudio/x.git"));
    let out = fill(&env, &repo, "ElenaB/y.git", "");
    let stdout = text(&out.stdout);
    assert!(
        stdout.contains("username=elenab") && stdout.contains("password=tok-fm"),
        "{stdout}"
    );
}

#[test]
fn fill_uses_explicit_choice() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/devstudio/x.git"));
    env.git(
        &repo,
        &["config", "--local", "ghswitch.account", "personale"],
    );
    let out = fill(&env, &repo, "devstudio/x.git", "");
    let stdout = text(&out.stdout);
    assert!(
        stdout.contains("username=elenab") && stdout.contains("password=tok-fm"),
        "{stdout}"
    );
}

#[test]
fn fill_unknown_owner_asks_and_remembers() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/stranger/x.git"));
    let out = fill(&env, &repo, "stranger/x.git", "1");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(
        stdout.contains("username=elenab") && stdout.contains("password=tok-fm"),
        "{stdout}"
    );
    assert_eq!(
        env.git(&repo, &["config", "--local", "ghswitch.account"]),
        "personale"
    );
    assert_eq!(
        env.git(&repo, &["config", "--local", "user.email"]),
        "elena@example.com"
    );
    assert_eq!(
        env.git(&repo, &["config", "--local", "user.name"]),
        "Nome personale"
    );
    // La seconda volta non chiede più: nessuna risposta disponibile, eppure funziona.
    let again = fill(&env, &repo, "stranger/x.git", "");
    assert!(text(&again.stdout).contains("password=tok-fm"));
}

#[test]
fn fill_unknown_owner_no_prompt_quits() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/stranger/x.git"));
    let out = fill(&env, &repo, "stranger/x.git", "");
    assert!(!out.status.success());
    assert!(!text(&out.stdout).contains("password="));
    let err = text(&out.stderr);
    assert!(
        err.contains("ghswitch use") && err.contains("stranger"),
        "{err}"
    );
    assert!(
        env.git_stdin(&repo, &["config", "--local", "ghswitch.account"], "")
            .stdout
            .is_empty()
    );
}

#[test]
fn unknown_owner_in_path_asks_even_if_origin_is_known() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/devstudio/x.git"));
    let out = helper(&env, &repo, "get", &request("stranger/z.git"), "");
    assert_eq!(text(&out.stdout), "quit=1\n");
    assert!(text(&out.stderr).contains("Nessun account per stranger: lancia `ghswitch use`"));
}

#[test]
fn outside_a_repo_the_answer_is_given_but_nothing_is_written() {
    let env = env();
    let out = helper(&env, &env.work, "get", &request("stranger/x.git"), "0");
    let stdout = text(&out.stdout);
    assert!(
        stdout.contains("username=devstudio") && stdout.contains("password=tok-dev"),
        "{stdout}"
    );
    assert!(!env.work.join(".git").exists());
}

#[test]
fn missing_path_falls_back_to_origin() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/devstudio/x.git"));
    let out = helper(
        &env,
        &repo,
        "get",
        "protocol=https\nhost=github.com\n\n",
        "",
    );
    assert!(text(&out.stdout).contains("password=tok-dev"));
}

#[test]
fn missing_path_and_no_remote_uses_the_default_account() {
    let env = env();
    let repo = env.repo("a", None);
    let out = helper(
        &env,
        &repo,
        "get",
        "protocol=https\nhost=github.com\n\n",
        "",
    );
    assert!(text(&out.stdout).contains("password=tok-fm"));
}

#[test]
fn lfs_style_path_uses_the_owner_segment() {
    let env = env();
    let out = helper(
        &env,
        &env.work,
        "get",
        &request("devstudio/x.git/info/lfs"),
        "",
    );
    assert!(text(&out.stdout).contains("password=tok-dev"));
}

#[test]
fn other_host_ignored() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/devstudio/x.git"));
    for input in [
        "protocol=https\nhost=gitlab.com\npath=devstudio/x.git\n\n",
        "protocol=http\nhost=github.com\npath=devstudio/x.git\n\n",
        "protocol=ssh\nhost=github.com\n\n",
        "",
    ] {
        let out = helper(&env, &repo, "get", input, "");
        assert_eq!(text(&out.stdout), "", "input: {input:?}");
        assert_eq!(text(&out.stderr), "", "input: {input:?}");
    }
}

#[test]
fn host_and_protocol_are_case_insensitive() {
    let env = env();
    let out = helper(
        &env,
        &env.work,
        "get",
        "protocol=HTTPS\nhost=GitHub.com\npath=devstudio/x\n\n",
        "",
    );
    assert!(text(&out.stdout).contains("password=tok-dev"));
}

#[test]
fn account_without_token_quits_pointing_to_add() {
    let env = env();
    std::fs::write(&env.token_file, "{}").unwrap(); // svuota l'archivio: poi solo `personale` ha un token
    env.seed_token("personale", "tok-fm");
    let out = helper(&env, &env.work, "get", &request("devstudio/x.git"), "");
    assert_eq!(text(&out.stdout), "quit=1\n");
    assert!(
        text(&out.stderr).contains("ghswitch add dev"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn erase_reports_the_rejected_token_and_prints_nothing_on_stdout() {
    let env = env();
    let out = helper(
        &env,
        &env.work,
        "erase",
        "protocol=https\nhost=github.com\npath=devstudio/x.git\nusername=devstudio\npassword=tok-dev\n\n",
        "",
    );
    assert_eq!(text(&out.stdout), "");
    assert_eq!(
        text(&out.stderr).trim(),
        "Il token dell'account dev è stato rifiutato da GitHub: inseriscine uno con `ghswitch add dev`"
    );
}

#[test]
fn erase_for_other_host_is_silent() {
    let env = env();
    let out = helper(
        &env,
        &env.work,
        "erase",
        "protocol=https\nhost=gitlab.com\npath=a/b\n\n",
        "",
    );
    assert_eq!(
        (text(&out.stdout), text(&out.stderr)),
        (String::new(), String::new())
    );
}

#[test]
fn store_does_nothing() {
    let env = env();
    let before = std::fs::read_to_string(&env.token_file).unwrap();
    let out = helper(
        &env,
        &env.work,
        "store",
        "protocol=https\nhost=github.com\npath=devstudio/x.git\nusername=u\npassword=tok-new\n\n",
        "",
    );
    assert_eq!(
        (text(&out.stdout), text(&out.stderr)),
        (String::new(), String::new())
    );
    assert_eq!(std::fs::read_to_string(&env.token_file).unwrap(), before);
}

#[test]
fn token_never_on_stderr() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/stranger/x.git"));
    let known = env.repo("b", Some("https://github.com/devstudio/x.git"));
    // Ogni caso passa dai controlli su stderr di `fill` e `helper`; qui li si ripete esplicitamente.
    let outs = [
        fill(&env, &known, "devstudio/x.git", ""),
        fill(&env, &repo, "stranger/x.git", ""),
        fill(&env, &repo, "stranger/x.git", "0"),
        helper(&env, &known, "get", &request("devstudio/x.git"), ""),
        helper(
            &env,
            &known,
            "get",
            "protocol=https\nhost=gitlab.com\n\n",
            "",
        ),
        helper(
            &env,
            &known,
            "erase",
            "protocol=https\nhost=github.com\npath=devstudio/x\npassword=tok-dev\n\n",
            "",
        ),
        helper(
            &env,
            &known,
            "store",
            "protocol=https\nhost=github.com\npassword=tok-dev\n\n",
            "",
        ),
        helper(&env, &known, "get", &request("stranger/x.git"), "zzz"),
    ];
    for out in &outs {
        no_token_on_stderr(out);
    }
}

#[test]
fn a_malformed_scripted_answer_quits_instead_of_panicking() {
    let env = env();
    let repo = env.repo("a", Some("https://github.com/stranger/x.git"));
    let out = helper(&env, &repo, "get", &request("stranger/x.git"), "zzz");
    assert_eq!(text(&out.stdout), "quit=1\n");
    assert!(text(&out.stderr).contains("choose"));
}

#[test]
fn no_accounts_at_all_quits_pointing_to_add() {
    let env = TestEnv::new();
    let out = helper(&env, &env.work, "get", &request("stranger/x.git"), "0");
    assert_eq!(text(&out.stdout), "quit=1\n");
    assert!(text(&out.stderr).contains("ghswitch add"));
}
