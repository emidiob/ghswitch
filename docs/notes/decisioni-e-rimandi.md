# ghswitch — decisioni prese durante la costruzione e cose rimandate

Copiato dal registro di lavoro il 2026-12-21. Ogni decisione dice perché e cosa costa se è sbagliata.

## Decisioni (in ordine)

- Ruling: T5 render_block does NOT emit `[core] hooksPath`; T10 adds it (and T10 tests cover it) — avoids disabling repo hooks with an empty dir — cost if wrong: one extra edit in T10.
- Ruling: T6 Prompter gets `fn choose_many(&self, title: &str, items: &[String], preselected: &[bool]) -> Result<Option<Vec<usize>>>`; scripted answer `all` or comma-separated indices — T8 needs it — cost if wrong: trait change later.
- Ruling: T1 step 1 is done; implementer runs `cargo init --name ghswitch` (keep existing .gitignore) and the rest.
- Ruling: Minor http:// accepted as Https — parked: credential helper is configured only for `https://github.com` URL context so git never calls it for http remotes — cost if wrong: token sent over http remote; revisit in T7.
- Ruling: Minor query/fragment not stripped — parked, not a real remote form.
- Ruling: keyring 3.6.x with apple-native/windows-native accepted (4.x renamed features/API) — spec only requires OS keychain via keyring crate — cost if wrong: later migration.
- Ruling (T4 Important #1): keep private envs field; every later dispatch says "construct Git with Git::new(dir)" — hermetic tests need env injection — cost if wrong: compile error caught immediately.
- Ruling (T5): uninstall = pre-uninstall copy + smart restore (exact restore only if nothing else changed; otherwise remove block + restore original [user]) — spec's reversibility anti-goal outranks literal "ripristina backup" — cost if wrong: uninstall leaves later edits in place (benign).
- Ruling (T5): setup refuses with zero accounts. NOTE FOR T8: sync_global from add/remove/default must only rewrite the block if setup was done (block present), else just save accounts and say "lancia ghswitch setup".
- Ruling (T7 ⚠️): explicit ghswitch.account wins even when pushing to another known owner — it is the user's own per-repo choice (spec rule 1); not a silent choice — cost if wrong: user surprised; `status` shows it.
- Ruling (T8 ⚠️ confirmed): first added account becomes default automatically — spec says default initially `personale`, and setup needs a default for global [user] — cost if wrong: user runs `ghswitch default`.
- Ruling (T10 #1): identity guard writes only user.name/email for Owner/Default; pins ghswitch.account only after a user answer — spec "Coerenza" says only identity; pin would hijack push routing — cost if wrong: none significant.
- Ruling (T10 #2): Default-reason repos with a local user.email are left alone (non-GitHub repos keep their identity) — anti-goal "non rompere repo esistenti" + "solo github.com" — cost if wrong: a no-remote personal repo with a wrong local email isn't fixed until it gets a GitHub remote (doctor still reports).
- Ruling (T10 ⚠️): add pre-merge-commit to identity check; rebase/cherry-pick committer identity out of scope (deferred).
- Ruling (T10 fix): both implementer decisions accepted (no-default + local email left alone; UnknownOwner answer always pins).
- Ruling (T12): `--all` reports review files for all tracked docs/media — explicit full audit requested by user — cost if wrong: noisy --all.
- Ruling (T12): commit 8bc3d1f has a Sonnet trailer instead of Opus — cosmetic, not rewriting history.
- Ruling (T13): untrack at commit → Continue (experiment b); `git commit <paths>` also cleans real index — notes — cost if wrong: file returns next commit.
- Ruling (T13): push rewrite aborts if index has staged changes or an op is in progress; old HEAD sha printed for undo — protects user work — cost if wrong: an extra manual step.
- Ruling (T13): `git commit <paths>` cleanup writes to <git-dir>/index.lock (real index is locked) — experiment recorded — cost if wrong: depends on git lock internals; test guards it.
- Ruling (T13): bare repo → scan skipped with warning; multi-ref/non-HEAD push untrack → Abort with no change. Accepted.
- Ruling (T13 ⚠️): pre-merge-commit doesn't scan — clean merges add no content; push scans — cost if wrong: evil-merge content caught only at push.
- Ruling (T14): owner refuses non-GitHub origin (no overwrite) — spec presumes GitHub origin, avoids destroying GitLab remotes — cost if wrong: user adds the GitHub remote by hand.
- Ruling (T15): concerns accepted (pin computed from github full_name; fallback GET /repos; cargo fmt drift deferred to T17).
- Ruling (T16): doctor --fix uses the identity-guard rule (identity only, no pin, non-GitHub local email untouched) — consistency with T10 ruling — cost if wrong: none.
- Ruling (T16): old wrong commits = warnings (exit 0 possible) — history is never rewritten so it can't be fixed — cost if wrong: none.
- Ruling (T16): doctor --fix makes no new gitconfig backup (would break uninstall's restore) — accepted.
- Ruling (T17): Windows cargo check not possible (no rustup, Homebrew Rust) — deferred to user's Windows machine; README documents build there — cost if wrong: Windows compile fixes later.
- Ruling (T17): Linux keyring feature not enabled — README note; out of scope (mac+windows).
- Ruling (final): credential helper may open a native dialog even with GIT_TERMINAL_PROMPT=0 — kept (spec wants native dialog for VS Code) — cost if wrong: one extra dialog per unknown-owner repo.
- Ruling (final fix): concerns accepted — unknown hand-written sections in block now kept; user hooksPath inside block overwritten; native dialog failure in clone = cancel; #2 uses rev-list --remotes on path; old global hooksPath stored in config_dir/core-hookspath-precedente.
- Ruling (final): one narrow follow-up on #1 only (place moved keys directly before the marker) instead of parking — a Critical in the user's ~/.gitconfig cannot ship to the real install — cost if wrong: one extra small fix round beyond the single wave.
- Ruling (final): block always re-appended at end of file (user sections written after setup end up above the block) — pre-existing, intended (ghswitch identity must win) — parked.

## Piccoli difetti rimandati

- Task 5: minor (deferred): dangling symlink + .assente; --get user.name multi-value; `[user] name = x` same-line; remove_block eats user blank line; UTC timestamps; bin path shell metachars; missing symlink/timestamp-order tests.
- Task 6: minor (deferred): Esc/cancel shares "cannot ask" message in setup; Windows open_term returns stderr term; Windows code uncompiled (T17 cargo check windows); scripted input can't contain ';'.
- Task 7: minor (deferred): clone comment wrong (behaviour correct via GIT_DIR) + add test; prompter Err loses "ghswitch use" hint; (None,_) catch-all arm; other_host only direct.
- Task 8: minor (deferred): remove early-return on sync failure leaves orphan token.
- Task 9: minor (deferred): cancel vs cannot-ask wording; `_ =>` arm in status; stale ghswitch.account silently ignored; no test for --auto on clean repo.
- Task 10: minor (deferred): filter.lfs.process alone counts as LFS (perf); `-ef` non-POSIX comment; existing global hooksPath overridden with warning only; husky v9 regenerates .husky/_ (doctor should detect).
- Task 10: minor (deferred): linux test PATH not hermetic; bypass_hint for post-* hooks misleading; old chain format not upgraded; husky v9 .husky/_ generated files.
- Task 11: minor (deferred): unsalted SHA-256 for weak url-passwords (README note T17); mask threshold 12; .envrc flagged; stringly-typed rule dispatch; AKIA only.
- Task 11: minor (deferred): literal PRIVATE KEY header in test; dotted JWT-like tokens skipped by generic; tokenizer_path-like names reach generic.
- Task 12: minor (deferred): merge commits skipped (evil merge); detached HEAD not in Unpushed; non-UTF-8 paths lossy.
- Task 12: minor (deferred): stream_bytes truncation hides git stderr; push_commits rev-parse failure swallowed.
- Task 13: minor (deferred): push-stage Recheck only repeats the question.
- Task 13: minor (deferred): add_to_gitignore failure after successful rewrite resets it; FINAL REVIEW: file already on remote (own base) then modified locally → rewrite without telling user earlier version is published.
- Task 15: minor (deferred): FuzzySelect Esc treated as "cannot ask" and pick_account falls back silently (FIX IN FINAL WAVE); probe swallows errors; HOME-as-repo hides local copies; no clone progress; README must document --no-local; real 401→helper clone path untested (verify live after install).
- Task 16: minor (deferred): check_identity doesn't call enforced_account (rule in two places — FIX IN FINAL WAVE); ~ in hooksPath not expanded; --fix resets global user.* (document in README); no --fix error-path test.
- Task 17: minor (deferred): README Linux keyring wording (FIX IN FINAL WAVE); clap errors English; ignore.rs header "si può committare" contradicts README (FIX IN FINAL WAVE); asset-image exemption not in README; backup/ also holds pre-uninstall.
