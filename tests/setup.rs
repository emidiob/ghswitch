mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use predicates::prelude::*;

fn account(name: &str, login: &str, email: &str, owners: &[&str]) -> Account {
    Account {
        name: name.into(),
        login: login.into(),
        commit_name: format!("Nome {name}"),
        commit_email: email.into(),
        owners: owners.iter().map(|o| o.to_string()).collect(),
    }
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
    env
}

fn email(env: &TestEnv, dir: &std::path::Path) -> String {
    env.git(dir, &["config", "user.email"])
}

#[test]
fn setup_without_yes_and_unable_to_ask_exits_1_suggesting_yes_and_changes_nothing() {
    let env = seeded();
    std::fs::write(&env.gitconfig, "[user]\n\tname = x\n").unwrap();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "") // nessuna risposta = non si può chiedere
        .arg("setup")
        .assert()
        .failure()
        .code(1)
        .stderr(predicates::str::contains("ghswitch setup --yes"));
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        "[user]\n\tname = x\n"
    );
    assert!(!env.config_dir.join("backup").exists());
}

#[test]
fn setup_without_yes_proceeds_when_the_user_answers_yes() {
    let env = seeded();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "y")
        .arg("setup")
        .assert()
        .success();
    let repo = env.repo("a", Some("https://github.com/DevStudio/x.git"));
    assert_eq!(email(&env, &repo), "dev@studio.example");
    assert!(env.config_dir.join("backup").exists());
}

#[test]
fn setup_without_yes_changes_nothing_when_the_user_answers_no() {
    let env = seeded();
    std::fs::write(&env.gitconfig, "[user]\n\tname = x\n").unwrap();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "n")
        .arg("setup")
        .assert()
        .success()
        .stdout(predicates::str::contains("Annullato"));
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        "[user]\n\tname = x\n"
    );
    assert!(!env.config_dir.join("backup").exists());
    assert!(!env.config_dir.join("hooks").exists());
}

#[test]
fn setup_with_a_malformed_scripted_answer_fails_naming_the_expected_form() {
    let env = seeded();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "3")
        .arg("setup")
        .assert()
        .failure()
        .code(1)
        .stderr(predicates::str::contains("`confirm`").and(predicates::str::contains("`y`")));
}

#[test]
fn setup_with_yes_does_not_consume_answers_or_ask() {
    let env = seeded();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "n")
        .args(["setup", "--yes"])
        .assert()
        .success();
    assert!(env.config_dir.join("backup").exists());
}

#[test]
fn setup_makes_git_pick_the_right_identity() {
    let env = seeded();
    env.cmd().args(["setup", "--yes"]).assert().success();

    let dev = env.repo("a", Some("https://github.com/DevStudio/x.git"));
    assert_eq!(email(&env, &dev), "dev@studio.example");

    let with_user = env.repo("b", Some("https://elenab@github.com/elenab/y.git"));
    assert_eq!(email(&env, &with_user), "elena@example.com");

    let with_user_dev = env.repo("c", Some("https://tizio@github.com/DEVSTUDIO/z"));
    assert_eq!(email(&env, &with_user_dev), "dev@studio.example");

    let no_remote = env.repo("d", None);
    assert_eq!(email(&env, &no_remote), "elena@example.com");
}

#[test]
fn setup_writes_credential_helper_in_shell_form() {
    let env = seeded();
    env.cmd().args(["setup", "--yes"]).assert().success();
    let out = env.git(
        &env.work,
        &[
            "config",
            "--global",
            "--get-all",
            "credential.https://github.com.helper",
        ],
    );
    let lines: Vec<&str> = out.split('\n').collect();
    assert_eq!(lines.len(), 2, "{out:?}");
    assert_eq!(lines[0], "");
    assert_eq!(
        lines[1],
        ghswitch::gitconfig::helper_command(std::path::Path::new(env!("CARGO_BIN_EXE_ghswitch")))
    );
    assert_eq!(
        env.git(
            &env.work,
            &[
                "config",
                "--global",
                "--get",
                "credential.https://github.com.useHttpPath"
            ]
        ),
        "true"
    );
}

#[cfg(unix)]
#[test]
fn git_really_invokes_the_helper_even_with_spaces_in_path() {
    let env = seeded();
    let bindir = env.work.join("cartella con spazio");
    std::fs::create_dir_all(&bindir).unwrap();
    use std::os::unix::fs::PermissionsExt;
    let fake = bindir.join("ghswitch");
    std::fs::write(
        &fake,
        "#!/bin/sh\ncat >/dev/null\nif [ \"$1\" = credential ] && [ \"$2\" = get ]; then\n  printf 'username=x\\npassword=y\\n'\nfi\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    env.cmd()
        .env("GHSWITCH_BIN", &fake)
        .args(["setup", "--yes"])
        .assert()
        .success();

    let repo = env.repo("h", Some("https://github.com/devstudio/x.git"));
    let out = env.git_stdin(
        &repo,
        &["credential", "fill"],
        "protocol=https\nhost=github.com\npath=a/b.git\n\n",
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("password=y"), "{stdout}");
    assert!(stdout.contains("username=x"), "{stdout}");
}

#[test]
fn setup_twice_is_identical_and_uninstall_restores_byte_for_byte() {
    let env = seeded();
    let original = "[user]\n\tname = Studio\n\temail = studio@example.com\n[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\n[alias]\n\tco = checkout";
    std::fs::write(&env.gitconfig, original).unwrap();

    env.cmd().args(["setup", "--yes"]).assert().success();
    let first = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(first.contains("[filter \"lfs\"]"));
    assert!(first.contains("co = checkout"));
    assert!(first.contains("elena@example.com"));
    assert!(!first.contains("studio@example.com"));

    env.cmd().args(["setup", "--yes"]).assert().success();
    assert_eq!(std::fs::read_to_string(&env.gitconfig).unwrap(), first);

    let backups: Vec<_> = std::fs::read_dir(env.config_dir.join("backup"))
        .unwrap()
        .collect();
    assert!(!backups.is_empty());

    env.cmd().arg("uninstall").assert().success();
    assert_eq!(std::fs::read_to_string(&env.gitconfig).unwrap(), original);
}

#[test]
fn uninstall_deletes_global_file_when_it_did_not_exist() {
    let env = seeded();
    std::fs::remove_file(&env.gitconfig).unwrap();
    env.cmd().args(["setup", "--yes"]).assert().success();
    assert!(env.gitconfig.exists());
    env.cmd().arg("uninstall").assert().success();
    assert!(!env.gitconfig.exists());
}

#[test]
fn uninstall_without_backup_only_removes_the_block() {
    let env = seeded();
    env.cmd().args(["setup", "--yes"]).assert().success();
    std::fs::remove_dir_all(env.config_dir.join("backup")).unwrap();
    let with_block = std::fs::read_to_string(&env.gitconfig).unwrap();
    std::fs::write(
        &env.gitconfig,
        format!("[alias]\n\tco = checkout\n{with_block}"),
    )
    .unwrap();
    env.cmd().arg("uninstall").assert().success();
    let after = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(!after.contains("ghswitch"));
    assert!(after.contains("co = checkout"));
}

#[test]
fn setup_without_default_account_keeps_existing_user() {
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
    std::fs::write(
        &env.gitconfig,
        "[user]\n\tname = Studio\n\temail = studio@example.com\n",
    )
    .unwrap();
    env.cmd().args(["setup", "--yes"]).assert().success();
    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(text.contains("studio@example.com"));
    let repo = env.repo("r", Some("https://github.com/devstudio/x.git"));
    assert_eq!(email(&env, &repo), "dev@studio.example");
}

#[test]
fn setup_points_hooks_path_to_the_installed_scripts() {
    let env = seeded();
    env.cmd().args(["setup", "--yes"]).assert().success();
    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    let hooks = env.config_dir.join("hooks");
    assert!(
        text.contains(&format!("hooksPath = \"{}\"", hooks.display())),
        "{text}"
    );
    assert!(hooks.join("pre-commit").is_file());
}

fn pre_uninstall_copies(env: &TestEnv) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(env.config_dir.join("backup"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("pre-uninstall.")
        })
        .collect()
}

#[test]
fn uninstall_keeps_edits_made_after_setup_and_restores_original_user() {
    let env = seeded();
    let original =
        "[user]\n\tname = Studio\n\temail = studio@example.com\n[core]\n\teditor = vim\n";
    std::fs::write(&env.gitconfig, original).unwrap();
    env.cmd().args(["setup", "--yes"]).assert().success();
    let mut after_setup = std::fs::read_to_string(&env.gitconfig).unwrap();
    after_setup.push_str("[alias]\n\tst = status\n");
    std::fs::write(&env.gitconfig, &after_setup).unwrap();

    env.cmd()
        .arg("uninstall")
        .assert()
        .success()
        .stdout(predicates::str::contains("pre-uninstall."))
        .stdout(predicates::str::contains("cambiato dopo `setup`"));

    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(!text.contains("ghswitch"), "{text}");
    assert!(text.contains("[alias]\n\tst = status\n"));
    assert!(text.contains("name = Studio") && text.contains("email = studio@example.com"));
    assert!(!text.contains("elena@example.com"));
    assert!(text.contains("[core]\n\teditor = vim\n"));
    let copies = pre_uninstall_copies(&env);
    assert_eq!(copies.len(), 1);
    assert_eq!(std::fs::read_to_string(&copies[0]).unwrap(), after_setup);
}

#[test]
fn uninstall_after_edit_removes_user_that_setup_created() {
    let env = seeded();
    std::fs::write(&env.gitconfig, "[core]\n\teditor = vim\n").unwrap();
    env.cmd().args(["setup", "--yes"]).assert().success();
    let mut t = std::fs::read_to_string(&env.gitconfig).unwrap();
    t.push_str("[alias]\n\tst = status\n");
    std::fs::write(&env.gitconfig, t).unwrap();
    env.cmd().arg("uninstall").assert().success();
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        "[core]\n\teditor = vim\n[alias]\n\tst = status\n"
    );
}

#[test]
fn uninstall_never_deletes_a_file_that_grew_after_setup() {
    let env = seeded();
    std::fs::remove_file(&env.gitconfig).unwrap();
    env.cmd().args(["setup", "--yes"]).assert().success();
    let mut t = std::fs::read_to_string(&env.gitconfig).unwrap();
    t.push_str("[alias]\n\tst = status\n");
    std::fs::write(&env.gitconfig, t).unwrap();
    env.cmd().arg("uninstall").assert().success();
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        "[alias]\n\tst = status\n"
    );
    assert_eq!(pre_uninstall_copies(&env).len(), 1);
}

#[test]
fn uninstall_saves_a_pre_uninstall_copy_also_when_restoring_exactly() {
    let env = seeded();
    env.cmd().args(["setup", "--yes"]).assert().success();
    let with_block = std::fs::read_to_string(&env.gitconfig).unwrap();
    env.cmd().arg("uninstall").assert().success();
    let copies = pre_uninstall_copies(&env);
    assert_eq!(copies.len(), 1);
    assert_eq!(std::fs::read_to_string(&copies[0]).unwrap(), with_block);
}

#[test]
fn setup_with_no_accounts_refuses_and_changes_nothing() {
    let env = TestEnv::new();
    std::fs::write(&env.gitconfig, "[user]\n\tname = x\n").unwrap();
    env.cmd()
        .args(["setup", "--yes"])
        .assert()
        .failure()
        .code(1)
        .stderr(predicates::str::contains("ghswitch add"));
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        "[user]\n\tname = x\n"
    );
    assert!(!env.config_dir.join("backup").exists());
    assert!(!env.config_dir.join("hooks").exists());
}

#[test]
fn setup_makes_a_backup_when_block_exists_but_no_backup_does() {
    let env = seeded();
    env.cmd().args(["setup", "--yes"]).assert().success();
    std::fs::remove_dir_all(env.config_dir.join("backup")).unwrap();
    env.cmd().args(["setup", "--yes"]).assert().success();
    let backups: Vec<_> = std::fs::read_dir(env.config_dir.join("backup"))
        .unwrap()
        .collect();
    assert_eq!(backups.len(), 1);
}

// ------------------------------------------- core.hooksPath globale di altri

const OTHER_HOOKS: &str = "[core]\n\thooksPath = /altri/hook\n";

#[test]
fn setup_asks_before_replacing_a_foreign_global_hooks_path_and_no_changes_nothing() {
    let env = seeded();
    std::fs::write(&env.gitconfig, OTHER_HOOKS).unwrap();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "y;n")
        .arg("setup")
        .assert()
        .success()
        .stdout(predicates::str::contains("Annullato"));
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        OTHER_HOOKS
    );
    assert!(!env.config_dir.join("backup").exists());
}

#[test]
fn setup_without_an_answer_about_the_foreign_hooks_path_changes_nothing() {
    let env = seeded();
    std::fs::write(&env.gitconfig, OTHER_HOOKS).unwrap();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "y")
        .arg("setup")
        .assert()
        .failure()
        .code(1)
        .stderr(predicates::str::contains("/altri/hook"));
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        OTHER_HOOKS
    );
}

#[test]
fn setup_confirmed_replaces_the_foreign_hooks_path_and_uninstall_puts_it_back() {
    let env = seeded();
    std::fs::write(&env.gitconfig, OTHER_HOOKS).unwrap();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "y;y")
        .arg("setup")
        .assert()
        .success()
        .stdout(predicates::str::contains("non partono più"));
    let probe = env.repo("probe", None);
    assert_eq!(
        env.git(
            &probe,
            &["config", "--global", "--get-all", "core.hooksPath"]
        )
        .lines()
        .last()
        .unwrap(),
        env.config_dir.join("hooks").display().to_string()
    );
    // Un programma azzera core.hooksPath (tutte le righe, anche quella di prima).
    env.git(
        &probe,
        &["config", "--global", "--unset-all", "core.hooksPath"],
    );
    env.cmd()
        .arg("uninstall")
        .assert()
        .success()
        .stdout(predicates::str::contains("core.hooksPath = /altri/hook"));
    assert_eq!(
        env.git(
            &probe,
            &["config", "--global", "--get-all", "core.hooksPath"]
        ),
        "/altri/hook"
    );
}

#[test]
fn uninstall_after_setup_over_a_foreign_hooks_path_keeps_it_once() {
    let env = seeded();
    std::fs::write(&env.gitconfig, OTHER_HOOKS).unwrap();
    env.cmd().args(["setup", "--yes"]).assert().success();
    env.cmd().arg("uninstall").assert().success();
    assert_eq!(
        std::fs::read_to_string(&env.gitconfig).unwrap(),
        OTHER_HOOKS
    );
}
