mod common;

use common::TestEnv;
use predicates::prelude::*;

#[test]
fn debug_prompt_prints_scripted_answers() {
    let env = TestEnv::new();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "1;0,2;n")
        .arg("debug-prompt")
        .assert()
        .success()
        .stdout(predicates::str::contains("choose: Seconda voce (1)"))
        .stdout(predicates::str::contains("choose_many: [0, 2]"))
        .stdout(predicates::str::contains("confirm: no"));
}

#[test]
fn debug_prompt_without_answers_reports_no_answer() {
    let env = TestEnv::new();
    env.cmd()
        .env("GHSWITCH_TEST_ANSWERS", "")
        .arg("debug-prompt")
        .assert()
        .success()
        .stdout(predicates::str::contains("choose: nessuna risposta"))
        .stdout(predicates::str::contains("confirm: nessuna risposta"));
}

#[test]
fn debug_prompt_is_hidden_from_help() {
    let env = TestEnv::new();
    env.cmd()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicates::str::contains("debug-prompt").not());
}

#[test]
fn test_env_is_hermetic_by_default_and_never_asks() {
    // Nessun override di GHSWITCH_TEST_ANSWERS: il TestEnv deve già garantire "non si può chiedere".
    let env = TestEnv::new();
    env.cmd()
        .arg("debug-prompt")
        .timeout(std::time::Duration::from_secs(20))
        .assert()
        .success()
        .stdout(predicates::str::contains("choose: nessuna risposta"))
        .stdout(predicates::str::contains("choose_many: nessuna risposta"))
        .stdout(predicates::str::contains("confirm: nessuna risposta"));
}
