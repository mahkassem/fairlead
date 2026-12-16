//! `fairlead doctor --score`: how ready a repository is, as points on a
//! fixed rubric. Each item asks for evidence that the part works, not only
//! that it's configured, so one line of config can't buy its points, and the
//! rubric is versioned so a score before and after a change compare.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use fairlead_core::config::{self, LoadOptions, Loaded, Profile};
use serde::Serialize;
use serde_json::Value;

use crate::knowledge::lesson::{self, days};
use crate::{graph_cmd, hooks_cmd, test_bench};

pub const RUBRIC: u32 = 2;
/// Where `--replay` looks when not given a report.
pub const REPLAY_REPORT: &str = ".fairlead/replay.json";
const FRESH_DAYS: i64 = 30;
const FIRING_DAYS: i64 = 7;
const RECALL_BAR: f64 = 0.95;

#[derive(Args, Clone, Default)]
pub struct DoctorArgs {
    /// Score readiness on the rubric instead of describing the setup.
    #[arg(long)]
    pub score: bool,
    /// Print the score as JSON.
    #[arg(long, requires = "score")]
    pub json: bool,
    /// Exit 1 when the score is below this, for CI.
    #[arg(long, value_name = "N", requires = "score")]
    pub min: Option<u32>,
    /// A `replay run --json-out` report; defaults to .fairlead/replay.json.
    #[arg(long, value_name = "FILE", requires = "score")]
    pub replay: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct Item {
    pub id: &'static str,
    pub points: u32,
    pub max: u32,
    /// What was found, in a few words.
    pub evidence: String,
    /// The one thing that earns the missing points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// An item the profile doesn't use, left out of the score.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub na: bool,
}

#[derive(Debug, Serialize)]
pub struct Score {
    pub rubric: u32,
    /// Out of 100: the points earned over the points the profile can earn.
    pub score: u32,
    #[serde(skip_serializing_if = "Profile::is_full")]
    pub profile: Profile,
    pub items: Vec<Item>,
}

fn item(id: &'static str, max: u32, earned: u32, evidence: String, fix: &str) -> Item {
    Item {
        id,
        points: earned.min(max),
        max,
        evidence,
        fix: (earned < max).then(|| fix.to_string()),
        na: false,
    }
}

/// An item the guard-only profile has nothing to score for.
fn not_used(id: &'static str, max: u32) -> Item {
    Item {
        id,
        points: 0,
        max,
        evidence: "the guard profile plans no tests".into(),
        fix: None,
        na: true,
    }
}

fn pass(id: &'static str, max: u32, ok: bool, evidence: String, fix: &str) -> Item {
    item(id, max, if ok { max } else { 0 }, evidence, fix)
}

/// Days from `date` (the first ten characters of a timestamp) to `today`.
fn age(date: &str, today: i64) -> Option<i64> {
    days(date.get(..10)?).map(|d| today - d)
}

/// The newest event at `stage` with `decision`, as its age in days.
fn newest(events: &[Value], stage: &str, decision: &str, today: i64) -> Option<i64> {
    events
        .iter()
        .filter(|e| e["stage"] == stage && e["decision"] == decision)
        .filter_map(|e| age(e["at"].as_str()?, today))
        .min()
}

fn config_item(loaded: &Result<Loaded, config::ConfigError>) -> Item {
    let (ok, evidence) = match loaded {
        Ok(l) if l.files.is_empty() => (false, "no fairlead.toml; defaults apply".to_string()),
        Ok(l) if l.problems.is_empty() => (true, format!("{}, no problems", name(&l.files[0]))),
        Ok(l) => (false, format!("{} problems", l.problems.len())),
        Err(e) => (false, format!("invalid: {e}")),
    };
    pass(
        "config",
        10,
        ok,
        evidence,
        "run `fairlead init`, then fix what `fairlead config check` reports",
    )
}

fn name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Whether a runner runs `bun test`, which gives 5 of the runner points to `bench`.
fn has_bun_runner(loaded: &Loaded) -> bool {
    loaded
        .config
        .tests
        .runners
        .items()
        .iter()
        .any(|r| test_bench::is_bun_test(&r.command))
}

fn runners_item(root: &Path, loaded: &Loaded, max: u32) -> Item {
    let runners = loaded.config.tests.runners.items().len();
    let tree = fairlead_lang::tree::Tree::scan(root);
    let problems = fairlead_tests::testfiles::runner_problems(&tree, &loaded.config)
        .unwrap_or_else(|e| vec![e]);
    let evidence = match (runners, problems.len()) {
        (0, _) => "no test runner".to_string(),
        (n, 0) => format!("{n} runner(s), every test file has exactly one"),
        (_, p) => format!("{p} test file(s) without exactly one runner"),
    };
    pass(
        "runners",
        max,
        runners > 0 && problems.is_empty(),
        evidence,
        "give every test file exactly one runner; `fairlead config check` lists them",
    )
}

/// A `bun test` runner in the mode `fairlead test bench` last found fastest.
fn bench_item(root: &Path, loaded: &Loaded) -> Item {
    let fix = "run `fairlead test bench` and give the runner the mode it recommends";
    let Some(b) = test_bench::load(root) else {
        return pass(
            "bench",
            5,
            false,
            "no `fairlead test bench` result".into(),
            fix,
        );
    };
    let runners = loaded.config.tests.runners.items();
    let Some(runner) = runners.iter().find(|r| r.id == b.runner) else {
        let evidence = format!("the measured runner `{}` isn't configured", b.runner);
        return pass("bench", 5, false, evidence, fix);
    };
    let configured = test_bench::Mode::of(&runner.command);
    let mean = |m: test_bench::Mode| {
        b.modes
            .iter()
            .find(|t| t.mode == m)
            .map_or("-".to_string(), |t| test_bench::secs(t.mean_seconds))
    };
    let (ok, evidence) = match b.recommended {
        None if !test_bench::parallel_available(&b.bun) => {
            (true, format!("Bun {} has one test mode to run", b.bun))
        }
        None => (false, format!("nothing recommended: {}", b.reason)),
        Some(m) if m == configured => (
            true,
            format!("runs `{}`, the recommended mode ({})", m.label(), mean(m)),
        ),
        Some(m) => (
            false,
            format!(
                "runs `{}` ({}); `{}` measured {}",
                configured.label(),
                mean(configured),
                m.label(),
                mean(m)
            ),
        ),
    };
    pass("bench", 5, ok, evidence, fix)
}

/// Agents the repository shows, each scored by whether its hooks are in.
fn hooks_item(root: &Path, loaded: &Loaded) -> Item {
    let lines = hooks_cmd::describe(root, &loaded.config);
    let installed = |agent: &str| {
        lines
            .iter()
            .any(|l| l.starts_with(&format!("{agent} hook: installed")))
    };
    let mut agents: Vec<&str> = [("codex", ".codex"), ("gemini", ".gemini")]
        .into_iter()
        .filter(|(_, dir)| root.join(dir).is_dir())
        .map(|(a, _)| a)
        .collect();
    agents.insert(0, "claude");
    let done: Vec<&str> = agents.iter().copied().filter(|a| installed(a)).collect();
    let earned = (10 * done.len() / agents.len()) as u32;
    item(
        "hooks",
        10,
        earned,
        format!(
            "{} of {} agents: {}",
            done.len(),
            agents.len(),
            agents.join(", ")
        ),
        "run `fairlead hooks install` (with --codex or --gemini for those agents)",
    )
}

fn done_item(events: &[Value], today: i64) -> Item {
    let last = newest(events, "done", "pass", today);
    pass(
        "done",
        10,
        last.is_some_and(|d| d <= FRESH_DAYS),
        match last {
            Some(d) => format!("last passed {d} day(s) ago"),
            None => "no passing `fairlead done` recorded".to_string(),
        },
        "run `fairlead done` and let it pass",
    )
}

fn workflows(root: &Path) -> Vec<String> {
    std::fs::read_dir(root.join(".github/workflows"))
        .into_iter()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path()).ok())
        .collect()
}

/// Whether a workflow runs Fairlead: the CI plan or the action, or the
/// guard for the guard profile, which has no plan to stage.
pub fn ci_runs(root: &Path, profile: Profile) -> bool {
    workflows(root).iter().any(|text| match profile {
        Profile::Guard => {
            text.contains("fairlead guard check") || text.contains("command: guard check")
        }
        Profile::Full => {
            text.contains(crate::ci_workflow::MARKER)
                || text.contains("fairlead ci ")
                || text.contains("mahkassem/fairlead@")
        }
    })
}

/// Whether a workflow runs the merge check, which collects what the gate owes.
pub fn ci_settles(root: &Path) -> bool {
    workflows(root)
        .iter()
        .any(|text| text.contains("ci settle"))
}

/// Whether every workflow that settles names its job by the pull request's
/// state, so a draft's result never stands for a ready pull request's.
pub fn settle_named_by_stage(root: &Path) -> bool {
    workflows(root)
        .iter()
        .filter(|text| text.contains("ci settle"))
        .all(|text| text.contains("pull_request.draft"))
}

/// The guard profile has no plan to stage, so a workflow running the guard
/// earns the whole item.
fn guard_ci_item(root: &Path) -> Item {
    let runs = ci_runs(root, Profile::Guard);
    pass(
        "ci",
        10,
        runs,
        if runs {
            "a workflow runs `fairlead guard check`".to_string()
        } else {
            "no workflow runs `fairlead guard check`".to_string()
        },
        "run `fairlead guard check` (and `fairlead pr check`) in a workflow",
    )
}

fn ci_item(root: &Path, loaded: &Loaded) -> Item {
    if loaded.config.profile == Profile::Guard {
        return guard_ci_item(root);
    }
    let planned = ci_runs(root, Profile::Full);
    let staged = loaded.config.stages.is_some();
    let earned = u32::from(planned) * 5 + u32::from(planned && staged) * 5;
    item(
        "ci",
        10,
        earned,
        match (planned, staged) {
            (false, _) => "no workflow runs `fairlead ci`".to_string(),
            (true, false) => "a workflow runs `fairlead ci`, without stages".to_string(),
            (true, true) => "a workflow runs `fairlead ci` with stages".to_string(),
        },
        "run `fairlead ci workflow --write`, with `[stages]` in the config",
    )
}

/// The two replay items: a fresh dataset that met its gate, and recall
/// paired with selection, so a plan that runs everything can't score.
fn replay_items(report: Option<&Value>, today: i64) -> [Item; 2] {
    let fix_fresh =
        "run `fairlead replay fetch` and `fairlead replay run --json-out .fairlead/replay.json`";
    let Some(r) = report else {
        let none = || "no replay report".to_string();
        return [
            pass("replay", 15, false, none(), fix_fresh),
            pass("recall", 15, false, none(), fix_fresh),
        ];
    };
    let judged = r["judged"].as_u64().unwrap_or(0);
    let gate = r["min_failures"].as_u64().unwrap_or(u64::MAX);
    let old = r["until"].as_str().and_then(|u| age(u, today));
    let fresh = old.is_some_and(|d| d <= FRESH_DAYS) && judged >= gate;
    let recall = r["recall"].as_f64();
    let median = r["median_selected"].as_f64();
    let pct = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{:.1}%", v * 100.0));
    [
        pass(
            "replay",
            15,
            fresh,
            format!(
                "window ends {} day(s) ago, {judged} failures judged against a gate of {gate}",
                old.map_or("?".to_string(), |d| d.to_string())
            ),
            fix_fresh,
        ),
        pass(
            "recall",
            15,
            fresh && recall.is_some_and(|v| v >= RECALL_BAR) && median.is_some_and(|m| m < 1.0),
            format!("recall {}, median selected {}", pct(recall), pct(median)),
            "raise recall to 95% with a fresh report, while the median plan selects less than everything",
        ),
    ]
}

fn firing_item(events: &[Value], today: i64) -> Item {
    let last = ["allow", "deny", "warn"]
        .iter()
        .filter_map(|d| newest(events, "write", d, today))
        .min();
    pass(
        "firing",
        5,
        last.is_some_and(|d| d <= FIRING_DAYS),
        match last {
            Some(d) => format!("last write checked {d} day(s) ago"),
            None => "no write checked by the hook".to_string(),
        },
        "install the hooks and let an agent write through them",
    )
}

fn skills_item(root: &Path, loaded: &Loaded) -> Item {
    let routed: Vec<String> = loaded
        .config
        .skills
        .routes
        .items()
        .iter()
        .map(|r| r.skill.clone())
        .collect();
    let generated = crate::knowledge::sync::generated(root);
    let tree = fairlead_lang::tree::Tree::scan(root);
    let unrouted: Vec<&String> = tree
        .files
        .iter()
        .filter(|f| f.ends_with("/SKILL.md") || f.as_str() == "SKILL.md")
        .filter(|f| !routed.contains(f) && !generated.contains(f))
        .collect();
    pass(
        "skills",
        5,
        !routed.is_empty() && unrouted.is_empty(),
        match (routed.len(), unrouted.first()) {
            (0, _) => "no routed skill".to_string(),
            (n, None) => format!("{n} routed, none left out"),
            (_, Some(f)) => format!("{} unrouted, such as {f}", unrouted.len()),
        },
        "route every SKILL.md with `[[skills.routes]]`",
    )
}

fn lessons_item(root: &Path, loaded: &Loaded) -> Item {
    let (lessons, _) = lesson::load(root, &loaded.config.memory);
    let today = lesson::today();
    let due = lessons.iter().filter(|l| l.due(&today)).count();
    pass(
        "lessons",
        5,
        !lessons.is_empty() && due == 0,
        format!("{} lesson(s), {due} due for review", lessons.len()),
        "keep at least one lesson with `fairlead learn`, and review the due ones",
    )
}

pub fn score(dir: &Path, opts: &LoadOptions, replay: Option<&Path>) -> Score {
    let loaded = config::load(dir, opts);
    let root = match &loaded {
        Ok(l) if !l.files.is_empty() => l.root.clone(),
        _ => graph_cmd::repo_root(dir),
    };
    let today = days(&lesson::today()).unwrap_or(0);
    let events: Vec<Value> = fairlead_guard::events::EventLog::open(&root)
        .map(|log| log.read())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let path = replay
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.join(REPLAY_REPORT));
    let report: Option<Value> = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let mut items = vec![config_item(&loaded)];
    let Ok(l) = &loaded else {
        return finish(items, events, report, today);
    };
    if l.config.profile == Profile::Guard {
        items.push(not_used("runners", 15));
        items.push(hooks_item(&root, l));
        items.push(done_item(&events, today));
        items.push(ci_item(&root, l));
        items.push(not_used("replay", 15));
        items.push(not_used("recall", 15));
        items.push(firing_item(&events, today));
        items.push(skills_item(&root, l));
        items.push(lessons_item(&root, l));
        let mut s = total(items);
        s.profile = Profile::Guard;
        return s;
    }
    if has_bun_runner(l) {
        items.push(runners_item(&root, l, 10));
        items.push(bench_item(&root, l));
    } else {
        items.push(runners_item(&root, l, 15));
    }
    items.push(hooks_item(&root, l));
    items.push(done_item(&events, today));
    items.push(ci_item(&root, l));
    items.extend(replay_items(report.as_ref(), today));
    items.push(firing_item(&events, today));
    items.push(skills_item(&root, l));
    items.push(lessons_item(&root, l));
    total(items)
}

/// Scores what can be scored without a config that loads.
fn finish(mut items: Vec<Item>, events: Vec<Value>, report: Option<Value>, today: i64) -> Score {
    let invalid = || "the config doesn't load".to_string();
    let fix = "fix the config first";
    items.push(pass("runners", 15, false, invalid(), fix));
    items.push(pass("hooks", 10, false, invalid(), fix));
    items.push(done_item(&events, today));
    items.push(pass("ci", 10, false, invalid(), fix));
    items.extend(replay_items(report.as_ref(), today));
    items.push(firing_item(&events, today));
    items.push(pass("skills", 5, false, invalid(), fix));
    items.push(pass("lessons", 5, false, invalid(), fix));
    total(items)
}

/// Points out of 100. Items a profile doesn't use leave the rubric, and the
/// rest scale up to 100, so `--min` means the same bar for every profile.
fn total(items: Vec<Item>) -> Score {
    let earned: u32 = items.iter().map(|i| i.points).sum();
    let max: u32 = items.iter().filter(|i| !i.na).map(|i| i.max).sum();
    let score = if max == 100 || max == 0 {
        earned
    } else {
        (f64::from(earned) * 100.0 / f64::from(max)).round() as u32
    };
    Score {
        rubric: RUBRIC,
        score,
        profile: Profile::Full,
        items,
    }
}

pub fn render(s: &Score) -> String {
    let mut out = format!("readiness {}/100 (rubric {})\n", s.score, s.rubric);
    let unused = s.items.iter().filter(|i| i.na).count();
    if unused > 0 {
        let earned: u32 = s.items.iter().map(|i| i.points).sum();
        let max: u32 = s.items.iter().filter(|i| !i.na).map(|i| i.max).sum();
        out.push_str(&format!(
            "  guard profile: {earned}/{max} on the {} items it uses, scaled to 100\n",
            s.items.len() - unused
        ));
    }
    for i in &s.items {
        if i.na {
            out.push_str(&format!("  [-]   n/a {:<8} {}\n", i.id, i.evidence));
            continue;
        }
        out.push_str(&format!(
            "  [{}] {:>2}/{:<2} {:<8} {}\n",
            if i.points == i.max { "x" } else { " " },
            i.points,
            i.max,
            i.id,
            i.evidence
        ));
    }
    // Items sharing a fix, such as the two replay items, are one step.
    // Setup comes before measuring it, in the order it's done: a replay
    // says little about a repository whose hooks, gate or CI aren't in place.
    const SETUP: [&str; 5] = ["config", "runners", "hooks", "done", "ci"];
    let mut fixes: Vec<(usize, u32, &str)> = Vec::new();
    for i in &s.items {
        let Some(fix) = i.fix.as_deref() else {
            continue;
        };
        let rank = SETUP
            .iter()
            .position(|id| *id == i.id)
            .unwrap_or(SETUP.len());
        match fixes.iter_mut().find(|(_, _, f)| *f == fix) {
            Some((_, gain, _)) => *gain += i.max - i.points,
            None => fixes.push((rank, i.max - i.points, fix)),
        }
    }
    fixes.sort_by_key(|(rank, gain, _)| (*rank, std::cmp::Reverse(*gain)));
    if !fixes.is_empty() {
        out.push_str("next:\n");
        for (_, gain, fix) in fixes.iter().take(3) {
            out.push_str(&format!("  +{gain:<2} {fix}\n"));
        }
    }
    out
}

pub fn run(args: &DoctorArgs, dir: &Path, opts: &LoadOptions) -> ExitCode {
    let s = score(dir, opts, args.replay.as_deref());
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&s).expect("score prints")
        );
    } else {
        print!("{}", render(&s));
    }
    match args.min {
        Some(min) if s.score < min => ExitCode::from(1),
        _ => ExitCode::SUCCESS,
    }
}
