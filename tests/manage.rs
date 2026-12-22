//! Gestire i repo su GitHub, e accorgersi di una versione nuova.
mod common;

use common::TestEnv;
use ghswitch::manage::{self, RepoEdit};
use ghswitch::{api, manage::NewVersion};
use httpmock::Method::{DELETE, GET, PATCH, PUT};
use httpmock::prelude::*;
use serde_json::json;

// Un solo test: `manage` legge l'ambiente del processo.
#[test]
fn manages_a_repo_and_finds_new_versions() {
    let env = TestEnv::new();
    let server = MockServer::start();
    unsafe {
        std::env::set_var("HOME", &env.home);
        std::env::set_var("GIT_CONFIG_GLOBAL", &env.gitconfig);
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        std::env::set_var("GHSWITCH_CONFIG_DIR", &env.config_dir);
        std::env::set_var("GHSWITCH_TOKEN_FILE", &env.token_file);
        std::env::set_var("GHSWITCH_BIN", env!("CARGO_BIN_EXE_ghswitch"));
        std::env::set_var("GHSWITCH_API_URL", server.base_url());
        std::env::set_var("GHSWITCH_TEST_ANSWERS", "");
    }
    server.mock(|when, then| {
        when.method(GET).path("/user");
        then.status(200)
            .header("X-OAuth-Scopes", "repo, delete_repo")
            .json_body(json!({ "login": "elenab" }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/user/orgs");
        then.status(200).json_body(json!([]));
    });
    api::add_account("mio", "Elena", "e@x.it", vec!["elenab".into()], "ghp_PROVA").unwrap();
    server.mock(|when, then| {
        when.method(GET).path("/repos/elenab/sito");
        then.status(200).json_body(json!({
            "full_name": "elenab/sito", "private": true, "clone_url": "", "description": null,
            "permissions": { "admin": true }
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/repos/elenab/sito/collaborators");
        then.status(200).json_body(json!([
            { "login": "Elenab", "role_name": "admin" }, { "login": "marco", "role_name": "write" }
        ]));
    });
    server.mock(|when, then| {
        when.method(GET).path("/repos/elenab/sito/invitations");
        then.status(200)
            .json_body(json!([{ "id": 7, "invitee": { "login": "anna" } }]));
    });
    let d = manage::details("elenab/sito").unwrap();
    assert!(d.private && d.admin && d.can_delete && !d.archived);
    assert_eq!(d.people.len(), 1);
    assert_eq!(d.invites[0].id, 7);
    assert!(manage::details("altri/x").is_err());

    // Si manda solo ciò che cambia.
    let patch = server.mock(|when, then| {
        when.method(PATCH)
            .path("/repos/elenab/sito")
            .json_body(json!({ "private": false }));
        then.status(200).json_body(json!({}));
    });
    let edit = RepoEdit {
        private: Some(false),
        ..RepoEdit::default()
    };
    manage::update("elenab/sito", &edit).unwrap();
    patch.assert();

    for (login, status) in [("anna", 200), ("nessuno", 404)] {
        server.mock(|when, then| {
            when.method(GET).path(format!("/users/{login}"));
            then.status(status).json_body(json!({}));
        });
    }
    let put = server.mock(|when, then| {
        when.method(PUT)
            .path("/repos/elenab/sito/collaborators/anna")
            .json_body(json!({ "permission": "push" }));
        then.status(201).json_body(json!({}));
    });
    assert!(manage::invite("elenab/sito", " @anna ", true).unwrap());
    put.assert();
    assert!(manage::invite("elenab/sito", "nessuno", true).is_err());
    assert!(manage::invite("elenab/sito", "a/b", true).is_err());

    let gone = |path: &str| {
        let path = path.to_string();
        server.mock(|when, then| {
            when.method(DELETE).path(path);
            then.status(204);
        })
    };
    let (person, invite, repo) = (
        gone("/repos/elenab/sito/collaborators/marco"),
        gone("/repos/elenab/sito/invitations/7"),
        gone("/repos/elenab/sito"),
    );
    manage::remove_person("elenab/sito", "marco").unwrap();
    manage::cancel_invite("elenab/sito", 7).unwrap();
    assert!(manage::delete("elenab/sito", "Sito").is_err());
    repo.assert_calls(0);
    manage::delete("elenab/sito", " sito ").unwrap();
    for m in [person, invite, repo] {
        m.assert();
    }

    // Versioni: senza token, e «0.10» viene dopo «0.9».
    server.mock(|when, then| {
        when.method(GET)
            .path("/repositories/42")
            .header_missing("authorization");
        then.status(200)
            .json_body(json!({ "html_url": "https://github.com/devstudio/ghswitch" }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/repositories/42/contents/Cargo.toml")
            .header_missing("authorization");
        then.status(200)
            .body("[package]\nname = \"x\"\nversion = \"0.10.0\"\n");
    });
    assert_eq!(
        manage::newer("42", "0.9.3").unwrap(),
        Some(NewVersion {
            version: "0.10.0".into(),
            page: "https://github.com/devstudio/ghswitch".into()
        })
    );
    assert_eq!(manage::newer("42", "0.10.0").unwrap(), None);
    assert_eq!(manage::newer("43", "0.1.0").unwrap(), None); // non pubblico
}
