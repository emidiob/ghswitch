//! Ricerca dei repo git sul disco (usata da `repos` e da `doctor`).

use std::fs;
use std::path::{Path, PathBuf};

/// Profondità di default per la ricerca a partire dalla home.
pub const DEFAULT_DEPTH: usize = 6;

/// Cartelle che non vale la pena visitare (le cartelle nascoste si saltano a parte).
const SKIP: [&str; 6] = [
    "node_modules",
    "target",
    "Library",
    ".Trash",
    ".cache",
    crate::backup::FOLDER, // le copie non sono altri progetti
];

/// Pacchetti di macOS (sembrano cartelle): entrarci non serve e farebbe chiedere al sistema il permesso
/// di leggere foto e musica.
const SKIP_EXT: [&str; 5] = [
    ".app",
    ".photoslibrary",
    ".musiclibrary",
    ".tvlibrary",
    ".fcpbundle",
];

/// I repo git sotto `root` (compreso `root` stesso), in ordine di percorso.
///
/// `root` è a profondità 0; si scende fino a `max_depth` livelli. Si saltano `node_modules`, `target`,
/// `Library`, `.Trash`, `.cache` e le cartelle nascoste; i link simbolici non si seguono; le cartelle
/// illeggibili si ignorano in silenzio. Una cartella con `.git` (cartella, oppure file di worktree
/// e submodule) è un repo e non si visita al suo interno.
pub fn find_repos(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk_folders(root, max_depth, &mut |dir, is_repo| {
        if is_repo {
            found.push(dir.to_path_buf());
        }
    });
    found.sort();
    found
}

/// Passa a `visit` ogni cartella che `find_repos` guarderebbe, e se è un repo.
pub fn walk_folders(root: &Path, max_depth: usize, visit: &mut dyn FnMut(&Path, bool)) {
    walk(root, 0, max_depth, visit);
}

fn is_repo(dir: &Path) -> bool {
    // `symlink_metadata`: un `.git` che è un link simbolico non si segue.
    fs::symlink_metadata(dir.join(".git")).is_ok_and(|m| m.is_dir() || m.is_file())
}

fn walk(dir: &Path, depth: usize, max_depth: usize, visit: &mut dyn FnMut(&Path, bool)) {
    let repo = is_repo(dir);
    visit(dir, repo);
    if repo || depth >= max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        // `DirEntry::file_type` non segue i link simbolici.
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.')
            || SKIP.contains(&name.as_ref())
            || SKIP_EXT.iter().any(|ext| name.ends_with(ext))
        {
            continue;
        }
        walk(&entry.path(), depth + 1, max_depth, visit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(root: &Path, rel: &str) -> PathBuf {
        let p = root.join(rel);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn repo(root: &Path, rel: &str) -> PathBuf {
        let p = mk(root, rel);
        fs::create_dir_all(p.join(".git")).unwrap();
        p
    }

    fn rels(root: &Path, found: &[PathBuf]) -> Vec<String> {
        found
            .iter()
            .map(|p| {
                p.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect()
    }

    #[test]
    fn finds_repos_sorted_and_does_not_enter_them() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        repo(r, "code/b");
        repo(r, "code/a");
        repo(r, "code/a/nested"); // dentro un repo: non si cerca
        mk(r, "code/plain/x");
        assert_eq!(rels(r, &find_repos(r, DEFAULT_DEPTH)), ["code/a", "code/b"]);
    }

    #[test]
    fn macos_packages_are_not_entered() {
        let d = tempfile::tempdir().unwrap();
        repo(d.path(), "Foto.photoslibrary/x");
        repo(d.path(), "Gioco.app/Contents");
        assert!(find_repos(d.path(), DEFAULT_DEPTH).is_empty());
    }

    #[test]
    fn root_itself_can_be_a_repo() {
        let d = tempfile::tempdir().unwrap();
        repo(d.path(), "");
        assert_eq!(find_repos(d.path(), 3), vec![d.path().to_path_buf()]);
    }

    #[test]
    fn depth_limit_is_inclusive() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        repo(r, "a/b/c");
        repo(r, "a/b/c/d/e/f"); // dentro un repo
        repo(r, "x/y/z/w");
        assert_eq!(rels(r, &find_repos(r, 3)), ["a/b/c"]);
        assert_eq!(rels(r, &find_repos(r, 4)), ["a/b/c", "x/y/z/w"]);
        assert!(find_repos(r, 2).is_empty());
    }

    #[test]
    fn skips_noise_and_hidden_directories() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        for skip in [
            "node_modules/p",
            "target/p",
            "Library/p",
            ".Trash/p",
            ".cache/p",
            ".hidden/p",
            "ok/node_modules/p",
        ] {
            repo(r, skip);
        }
        repo(r, "ok/p");
        assert_eq!(rels(r, &find_repos(r, DEFAULT_DEPTH)), ["ok/p"]);
    }

    #[test]
    fn git_file_of_worktrees_and_submodules_counts() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let wt = mk(r, "wt");
        fs::write(wt.join(".git"), "gitdir: /somewhere/.git/worktrees/wt\n").unwrap();
        assert_eq!(rels(r, &find_repos(r, DEFAULT_DEPTH)), ["wt"]);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let outside = tempfile::tempdir().unwrap();
        repo(outside.path(), "secret");
        std::os::unix::fs::symlink(outside.path(), r.join("link")).unwrap();
        // un link a una cartella del proprio albero non causa cicli né doppioni
        repo(r, "real");
        std::os::unix::fs::symlink(r, r.join("loop")).unwrap();
        // un `.git` che è un link non fa di una cartella un repo
        let odd = mk(r, "odd");
        std::os::unix::fs::symlink(outside.path(), odd.join(".git")).unwrap();
        assert_eq!(rels(r, &find_repos(r, DEFAULT_DEPTH)), ["real"]);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_directories_are_ignored() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        repo(r, "ok");
        let locked = repo(r, "locked/inner");
        let locked_dir = locked.parent().unwrap().to_path_buf();
        fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o000)).unwrap();
        let found = find_repos(r, DEFAULT_DEPTH);
        fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o755)).unwrap();
        // (se i test girano come root la cartella resta leggibile: l'importante è non andare in panic)
        assert!(rels(r, &found).contains(&"ok".to_string()));
    }

    #[test]
    fn missing_root_gives_nothing() {
        assert!(find_repos(Path::new("/definitely/not/here"), 3).is_empty());
    }
}
