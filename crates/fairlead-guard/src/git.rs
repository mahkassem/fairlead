//! The files each stage reads. The check stage reads what git tracks, as it
//! is on disk; the commit stage reads what is staged, from the index, since
//! the working tree can hold changes the commit won't.

use std::path::Path;
use std::process::Command;

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git {}: {}", args.join(" "), err.trim()));
    }
    Ok(out.stdout)
}

fn nul_split(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// Every tracked path, relative to `root`.
pub fn tracked(root: &Path) -> Result<Vec<String>, String> {
    Ok(nul_split(&git(root, &["ls-files", "-z"])?))
}

/// A staged file: where it was at HEAD, if anywhere, and where it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    /// `A`, `C`, `M` or `R`; everything staged before the first commit is `A`.
    pub status: char,
    pub before: Option<String>,
    pub path: String,
}

/// One path in a diff: its status letter (`A`, `C`, `D`, `M`, `R`, `T`),
/// the path it came from for a rename or copy, and where it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub status: char,
    pub before: Option<String>,
    pub path: String,
}

/// What a diff compares the tree with.
#[derive(Debug, Clone, Copy)]
pub enum Against<'a> {
    /// HEAD against the index: what the next commit changes.
    Index,
    /// A revision against the working tree.
    Rev(&'a str),
}

pub fn changes(root: &Path, against: Against<'_>) -> Result<Vec<Change>, String> {
    let mut args = vec!["diff", "--name-status", "-z", "-M", "--relative"];
    match against {
        Against::Index => args.push("--cached"),
        Against::Rev(rev) => args.push(rev),
    }
    let fields = nul_split(&git(root, &args)?);
    let mut out = Vec::new();
    let mut i = 0;
    while i < fields.len() {
        let status = fields[i].chars().next().unwrap_or('?');
        let pair = matches!(status, 'R' | 'C');
        let (before, path) = if pair {
            (fields.get(i + 1).cloned(), fields.get(i + 2))
        } else {
            (None, fields.get(i + 1))
        };
        if let Some(path) = path {
            out.push(Change {
                status,
                before,
                path: path.clone(),
            });
        }
        i += if pair { 3 } else { 2 };
    }
    Ok(out)
}

/// Files the next commit adds, changes or renames. Before the first commit
/// everything staged is added.
pub fn staged(root: &Path) -> Result<Vec<Staged>, String> {
    let has_head = git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok();
    Ok(changes(root, Against::Index)?
        .into_iter()
        .filter(|c| matches!(c.status, 'A' | 'C' | 'M' | 'R'))
        .map(|c| {
            let before = match c.status {
                'R' if has_head => c.before,
                'M' if has_head => Some(c.path.clone()),
                _ => None,
            };
            Staged {
                status: if has_head { c.status } else { 'A' },
                before,
                path: c.path,
            }
        })
        .collect())
}

/// The repository's git directory, a worktree's included: the nearest
/// `.git` directory above `root`, or where a `.git` file's `gitdir:` line
/// points. Read from the filesystem, since the write hook can't spare a
/// `git` process.
pub fn git_dir(root: &Path) -> Option<std::path::PathBuf> {
    repo(root).map(|(_, dir)| plain(dir))
}

/// The git directory every worktree of the repository shares: the main
/// `.git` itself, or the one a linked worktree's `commondir` file names.
/// Hooks run from there, and records that outlive a worktree belong there.
pub fn common_dir(root: &Path) -> Option<std::path::PathBuf> {
    git_dir(root).map(|dir| common_of(&dir))
}

/// `common_dir` for a git directory already found.
pub fn common_of(git_dir: &Path) -> std::path::PathBuf {
    std::fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .and_then(|text| std::fs::canonicalize(git_dir.join(text.trim())).ok())
        .map_or_else(|| git_dir.to_path_buf(), plain)
}

/// The worktree's top, canonical, and its git directory.
pub(crate) fn repo(root: &Path) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let root = std::fs::canonicalize(root).ok()?;
    for dir in root.ancestors() {
        let dot = dir.join(".git");
        if dot.is_dir() {
            return Some((dir.to_path_buf(), dot));
        }
        if let Ok(text) = std::fs::read_to_string(&dot) {
            let target = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
            let found = std::fs::canonicalize(dir.join(target)).ok()?;
            return Some((dir.to_path_buf(), found));
        }
    }
    None
}

/// Windows' `\\?\C:\...` form of a canonical path as `C:\...`: git and other
/// tools given the path can't read the verbatim form.
fn plain(path: std::path::PathBuf) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}").into();
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        _ => path,
    }
}

/// Whether `path`, relative to `root`, is in `rev`'s tree.
pub fn exists_at(root: &Path, rev: &str, path: &str) -> bool {
    git(root, &["cat-file", "-e", &format!("{rev}:./{path}")]).is_ok()
}

/// Whether `rev` names a commit in this repository.
pub fn rev_exists(root: &Path, rev: &str) -> bool {
    git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ],
    )
    .is_ok()
}

/// The commit HEAD and `rev` share.
pub fn merge_base(root: &Path, rev: &str) -> Result<String, String> {
    let out = git(root, &["merge-base", "HEAD", rev]).map_err(|e| match rev_exists(root, rev) {
        true => e,
        false => format!(
            "the base `{rev}` isn't in this repository: fetch it (`git fetch origin`), or point the rule that names it, such as `guard.migrations.base` or `[pr] base`, at a branch that is here"
        ),
    })?;
    Ok(String::from_utf8_lossy(&out).trim().to_string())
}

/// Every path in a revision's tree, relative to `root`; none before the first commit.
pub fn paths_at(root: &Path, rev: &str) -> std::collections::HashSet<String> {
    git(root, &["ls-tree", "-r", "-z", "--name-only", rev])
        .map(|out| nul_split(&out).into_iter().collect())
        .unwrap_or_default()
}

/// A file's text at HEAD; `./` makes the path relative to `root`, as the listings are.
pub fn at_head(root: &Path, path: &str) -> Option<String> {
    blob(root, &format!("HEAD:./{path}"))
}

/// A file's text in the index.
pub fn in_index(root: &Path, path: &str) -> Option<String> {
    blob(root, &format!(":./{path}"))
}

/// A blob's text, or none when it's missing or binary.
fn blob(root: &Path, spec: &str) -> Option<String> {
    text(git(root, &["cat-file", "blob", spec]).ok()?)
}

/// A file's bytes as text: a byte that isn't UTF-8 is replaced, never a
/// reason to leave the file unread, and UTF-16 is decoded by its mark. None
/// for binary data, told as git tells it, by a NUL near the start.
pub fn text(bytes: Vec<u8>) -> Option<String> {
    let wide = |pair: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| pair([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    };
    match bytes.get(..2) {
        Some([0xff, 0xfe]) => return wide(u16::from_le_bytes),
        Some([0xfe, 0xff]) => return wide(u16::from_be_bytes),
        _ => {}
    }
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return None;
    }
    Some(match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_that_is_not_utf_8_never_hides_the_rest_of_a_file() {
        assert_eq!(text(b"a\n\xffb\n".to_vec()).unwrap(), "a\n\u{fffd}b\n");
        assert_eq!(text(b"\xff\xfea\0\n\0".to_vec()).unwrap(), "a\n");
        assert_eq!(text(b"\xfe\xff\0a\0\n".to_vec()).unwrap(), "a\n");
        assert_eq!(text(b"\x89PNG\0\0".to_vec()), None);
        assert_eq!(text(Vec::new()).unwrap(), "");
    }

    #[test]
    fn a_verbatim_windows_path_is_given_back_plain() {
        let p = |s: &str| {
            plain(std::path::PathBuf::from(s))
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(p(r"\\?\C:\repo\.git"), r"C:\repo\.git");
        assert_eq!(p(r"\\?\UNC\server\share\.git"), r"\\server\share\.git");
        assert_eq!(p("/home/r/.git"), "/home/r/.git");
    }

    #[test]
    fn the_git_dir_is_found_from_a_subdirectory_and_through_a_gitdir_file() {
        let base = std::env::temp_dir().join(format!("fairlead-gitdir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("repo/.git/worktrees/w")).unwrap();
        std::fs::create_dir_all(base.join("repo/src/deep")).unwrap();
        std::fs::create_dir_all(base.join("wt/src")).unwrap();
        std::fs::write(base.join("wt/.git"), "gitdir: ../repo/.git/worktrees/w\n").unwrap();
        let real = |p: &str| plain(std::fs::canonicalize(base.join(p)).unwrap());
        assert_eq!(
            git_dir(&base.join("repo/src/deep")),
            Some(real("repo/.git"))
        );
        assert_eq!(
            git_dir(&base.join("wt/src")),
            Some(real("repo/.git/worktrees/w"))
        );
        assert_eq!(
            common_dir(&base.join("wt/src")),
            Some(real("repo/.git/worktrees/w")),
            "without a commondir file the worktree's own dir is all there is"
        );
        std::fs::write(base.join("repo/.git/worktrees/w/commondir"), "../..\n").unwrap();
        assert_eq!(common_dir(&base.join("wt/src")), Some(real("repo/.git")));
        assert_eq!(common_dir(&base.join("repo/src")), Some(real("repo/.git")));
        let _ = std::fs::remove_dir_all(&base);
    }
}
