//! A failure in a suite the plan left for a later stage is deferred, not a
//! miss: recall leaves it out, and the report says which runner waits.

use std::path::PathBuf;

use fairlead_core::config::Config;
use fairlead_replay::compare::moved;
use fairlead_replay::git::Worktree;
use fairlead_replay::report::{report, text};
use fairlead_replay::run::{replay, Outcome, Replayed, Replayer, Sources};
use fairlead_replay::window::Window;

mod common;
use common::{commit, git, job, row, write};

/// The unit suite runs whole only at the full stage, so a change that
/// selects everything leaves it waiting.
const WAITS: &str = r#"
[graph]
cache = false

[[tests.runners]]
id = "unit"
match = ["test/**"]
command = ["vitest", "run", "{files}"]
all_from = "full"

[[replay.failures]]
runner = "unit"
extractor = "vitest"
job = "^test$"
"#;

struct Repo {
    dir: PathBuf,
    base: String,
    manifest: String,
    source: String,
}

/// A base, a change to the root manifest (which selects everything), and a
/// change to the one source file one of five tests imports.
fn repo(name: &str) -> Repo {
    let dir = std::env::temp_dir().join(format!("fairlead-deferred-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    write(&dir, "package.json", "{ \"name\": \"root\" }\n");
    write(&dir, "src/a.ts", "export const a = 1;\n");
    write(&dir, "test/a.test.ts", "import { a } from '../src/a';\n");
    // Enough other tests that a change reaching only `a` is a selection.
    for other in ["b", "c", "d", "e"] {
        write(
            &dir,
            &format!("test/{other}.test.ts"),
            "it('stands alone', () => {});\n",
        );
    }
    let base = commit(&dir, "base");
    write(
        &dir,
        "package.json",
        "{ \"name\": \"root\", \"private\": true }\n",
    );
    let manifest = commit(&dir, "change the root manifest");
    git(&dir, &["checkout", "-q", "-b", "pr2", &base]);
    write(&dir, "src/a.ts", "export const a = 2;\n");
    let source = commit(&dir, "change a");
    git(&dir, &["checkout", "-q", "main"]);
    Repo {
        dir,
        base,
        manifest,
        source,
    }
}

fn replayed(repo: &Repo, config: &str, name: &str) -> Replayed {
    let config: Config = toml::from_str(config).unwrap();
    let fail = vec![job("test", "failure", &[" FAIL  test/a.test.ts > a works"])];
    let rows = vec![
        row(1, 1, 13, &repo.manifest, &repo.base, 10, fail.clone()),
        row(2, 1, 14, &repo.source, &repo.base, 10, fail),
    ];
    let wt = std::env::temp_dir().join(format!(
        "fairlead-deferred-{name}-wt-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&wt);
    let replayer = Replayer {
        clone: &repo.dir,
        worktree: Worktree::open(&repo.dir, &wt, &repo.base).unwrap(),
        config: &config,
        sources: Sources::new(&config).unwrap(),
    };
    replay(&replayer, &rows, &Window::ending("2026-09-11", 7).unwrap())
}

#[test]
fn a_failure_in_a_suite_left_whole_for_a_later_stage_is_deferred_not_missed() {
    let repo = repo("whole");
    let out = replayed(&repo, WAITS, "whole");
    let outcomes: Vec<Outcome> = out.failures.iter().map(|f| f.outcome).collect();
    assert_eq!(
        outcomes,
        [Outcome::Deferred, Outcome::Hit],
        "{:?}",
        out.failures
    );
    assert_eq!(out.failures[0].why, "`unit` waits for the full stage");
    let r = report(
        "example/repo",
        &Window::ending("2026-09-11", 7).unwrap(),
        1,
        &out,
    );
    assert_eq!((r.hits, r.misses.len(), r.deferred), (1, 0, 1));
    assert_eq!(
        r.recall,
        Some(1.0),
        "a deferred failure is left out of recall"
    );
    let said = text(&r);
    assert!(said.contains("misses 0  deferred 1"), "{said}");
    assert!(
        said.contains("deferred, not counted in recall: the plan left their suite for a later stage (1: `unit` waits for the full stage)"),
        "{said}"
    );
    assert!(
        !said.contains("fix:"),
        "no owner rule is suggested for it: {said}"
    );
}

#[test]
fn a_config_that_stops_deferring_moves_the_failure_from_deferred_to_hit() {
    let repo = repo("moves");
    let before = replayed(&repo, WAITS, "moves-before");
    let after = replayed(
        &repo,
        &WAITS.replace("all_from = \"full\"\n", ""),
        "moves-after",
    );
    let m = moved(&before, &after);
    assert_eq!(m.len(), 1, "{m:?}");
    assert_eq!((m[0].from.as_str(), m[0].to.as_str()), ("deferred", "hit"));
}
