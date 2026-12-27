//! L'aiuto in riga di comando è tutto in italiano.
use assert_cmd::Command;

fn help(args: &[&str]) -> String {
    let out = Command::cargo_bin("ghswitch")
        .unwrap()
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

const ENGLISH: &[&str] = &[
    "Usage:",
    "Commands:",
    "Options:",
    "Arguments:",
    "Print help",
    "Print version",
];

#[test]
fn every_help_screen_is_in_italian() {
    for args in [
        &["--help"][..],
        &["help"],
        &["setup", "--help"],
        &["add", "--help"],
        &["use", "-h"],
        &["owner", "--help"],
        &["repos", "--help"],
        &["clone", "--help"],
        &["scan", "--help"],
        &["doctor", "--help"],
        &["hooks", "--help"],
        &["hooks", "install", "--help"],
        &["help", "doctor"],
    ] {
        let text = help(args);
        assert!(text.contains("Uso:"), "{args:?}: {text}");
        assert!(text.contains("Mostra questo aiuto"), "{args:?}: {text}");
        for word in ENGLISH {
            assert!(!text.contains(word), "{args:?} contiene \"{word}\": {text}");
        }
    }
}

#[test]
fn main_help_lists_commands_and_hides_internal_ones() {
    let text = help(&["--help"]);
    assert!(
        text.contains("Comandi:") && text.contains("Opzioni:"),
        "{text}"
    );
    for cmd in ["setup", "add", "doctor", "uninstall"] {
        assert!(text.contains(cmd), "{cmd}: {text}");
    }
    for hidden in ["  credential ", "  debug-prompt ", "  hook "] {
        assert!(!text.contains(hidden), "{hidden}: {text}");
    }
}

#[test]
fn version_flag_still_works() {
    assert!(help(&["-V"]).starts_with("ghswitch "));
}
