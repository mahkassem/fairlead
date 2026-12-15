//! Replaying recorded failures: each failed run's commit is checked out and
//! planned from the merge base of its base and head, and every failing test
//! file and check it names is classed against that plan.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

use fairlead_core::config::Config;
use fairlead_core::plan::{Plan, Reason};
use fairlead_lang::build;
use fairlead_tests::{git as plan_git, plan, render, Input};
use regex::Regex;

use crate::attribute::{attribute, Attribution, Repo};
use crate::dataset::{Job, Row};
use crate::extract::{extract, Extractor};
use crate::git::{
    first_parent, first_parent_before, first_parent_range, has_commit, merge_base, patch_id,
    tree_of, Worktree,
};
use crate::window::Window;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    /// In the plan.
    Hit,
    /// Not in the plan, and nothing explains it away.
    Miss,
    /// Not in the plan because its runner waits for a later stage, by its
    /// `from` or, for a whole suite, its `all_from`: that stage owes it.
    Deferred,
    /// Another attempt of the same run passed the same job, or the job
    /// failed on a timeout with no assertion failing.
    Flaky,
    /// A later run of the same change (a re-run or a rebase) passed the job.
    Unconfirmed,
    /// The job failed, but no test file or check could be named.
    Unattributed,
    /// The commit, or the history to its merge base, can't be fetched.
    Unavailable,
    /// The planner refused the commit, such as a test with no runner.
    Error,
    /// No `[[replay.failures]]` or `[[replay.checks]]` entry names the job.
    Unwatched,
    /// `replay.ignore` names the job.
    Ignored,
    /// A `[[replay.quarantine]]` entry declares the test flaky in this job.
    Quarantined,
    /// The failure came with the base branch: unrelated pull requests on the
    /// same base failed it alike, or the base's own push run did.
    Inherited,
    /// The job failed alike across unrelated pull requests once its runner
    /// image changed: the image, not the change, is the likelier cause.
    Environment,
    /// The test failed in the job across unrelated pull requests on different
    /// bases, none touching it: the test is the likelier cause, often flaky.
    Recurring,
}

/// How a hit's target came to be in the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HitBy {
    Selected,
    RunAll,
    Check,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Test(String),
    Check(String),
    Job,
}

#[derive(Debug, Clone)]
pub struct Failure {
    pub run_id: u64,
    pub attempt: u32,
    pub event: String,
    pub pr: Option<u64>,
    pub head_sha: String,
    /// The row's recorded base, and when it ran.
    pub base_sha: Option<String>,
    pub created_at: String,
    pub job: String,
    pub target: Target,
    pub outcome: Outcome,
    pub hit_by: Option<HitBy>,
    /// For a hit, why the plan had it, as `plan --explain` words it; for a
    /// deferred failure, which runner waits and for which stage.
    pub why: String,
    /// What a quarantined or inherited failure would have been.
    pub judged: Option<Outcome>,
    /// Why it couldn't be judged; for a scheduled run's escape, where it came in.
    pub detail: String,
    /// The changed paths of the plan it was judged against.
    pub changed: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Planned {
    pub run_id: u64,
    pub selected: usize,
    pub total: usize,
    pub all: bool,
    pub seconds: f64,
    /// Why the plan selected every test, when it did: a coarse path.
    pub widened: Option<String>,
}

#[derive(Debug, Default)]
pub struct Replayed {
    pub failures: Vec<Failure>,
    pub plans: Vec<Planned>,
    pub runs: usize,
    pub quarantine: Vec<crate::quarantine::Entry>,
    pub inherited: Vec<crate::inherited::Group>,
    pub waves: Vec<crate::waves::Wave>,
    pub recurring: Vec<crate::recurring::Group>,
}

/// A `[[replay.failures]]` or `[[replay.checks]]` entry, compiled.
pub struct Sources {
    failures: Vec<(Regex, Extractor)>,
    checks: Vec<(Regex, Regex, String)>,
    ignore: Vec<Regex>,
    ignore_steps: Vec<Regex>,
    quarantine: Vec<(fairlead_core::config::Quarantine, Regex)>,
}

impl Sources {
    pub fn new(config: &Config) -> Result<Sources, String> {
        let any = || Regex::new("").expect("empty regex");
        let compile = |p: &Option<String>| {
            p.as_deref()
                .map(Regex::new)
                .transpose()
                .map_err(|e| e.to_string())
        };
        let failures = config
            .replay
            .failures
            .items()
            .iter()
            .map(|f| {
                Ok((
                    compile(&f.job)?.unwrap_or_else(any),
                    Extractor::named(&f.extractor, f.pattern.as_deref())?,
                ))
            })
            .collect::<Result<_, String>>()?;
        let checks = config
            .replay
            .checks
            .items()
            .iter()
            .map(|c| {
                let job = compile(&c.job)?.unwrap_or_else(any);
                let step = Regex::new(&c.step).map_err(|e| e.to_string())?;
                Ok((job, step, c.check.clone()))
            })
            .collect::<Result<_, String>>()?;
        let ignore = config
            .replay
            .ignore
            .items()
            .iter()
            .map(|p| Regex::new(p).map_err(|e| e.to_string()))
            .collect::<Result<_, String>>()?;
        let ignore_steps = config
            .replay
            .ignore_steps
            .items()
            .iter()
            .map(|p| Regex::new(p).map_err(|e| e.to_string()))
            .collect::<Result<_, String>>()?;
        let quarantine = config
            .replay
            .quarantine
            .items()
            .iter()
            .map(|q| Ok((q.clone(), Regex::new(&q.job).map_err(|e| e.to_string())?)))
            .collect::<Result<_, String>>()?;
        Ok(Sources {
            failures,
            checks,
            ignore,
            ignore_steps,
            quarantine,
        })
    }

    fn ignores(&self, job: &Job) -> bool {
        let before_tests = !job.failed_steps.is_empty()
            && !self.ignore_steps.is_empty()
            && job
                .failed_steps
                .iter()
                .all(|s| self.ignore_steps.iter().any(|re| re.is_match(s)));
        before_tests || self.ignore.iter().any(|re| re.is_match(&job.name))
    }

    fn watches(&self, job: &Job) -> bool {
        self.failures.iter().any(|(re, _)| re.is_match(&job.name))
            || self.checks.iter().any(|(re, _, _)| re.is_match(&job.name))
    }
}

/// What a failed job names: test files, checks, or nothing it can place.
fn targets(
    job: &Job,
    sources: &Sources,
    repo: &Repo,
    tests: &BTreeSet<String>,
    read: &dyn Fn(&str) -> Option<String>,
) -> Vec<Target> {
    let mut found: Vec<Target> = Vec::new();
    let mut push = |t: Target| {
        if !found.contains(&t) {
            found.push(t);
        }
    };
    for (job_re, extractor) in &sources.failures {
        if !job_re.is_match(&job.name) {
            continue;
        }
        for note in &job.annotations {
            if tests.contains(&note.path) {
                push(Target::Test(note.path.clone()));
            }
        }
        for printed in extract(extractor, &job.log.join("\n")) {
            if let Attribution::File(file) = attribute(&printed, repo, read) {
                if tests.contains(&file) {
                    push(Target::Test(file));
                }
            }
        }
    }
    for (job_re, step_re, check) in &sources.checks {
        if job_re.is_match(&job.name) && job.failed_steps.iter().any(|s| step_re.is_match(s)) {
            push(Target::Check(check.clone()));
        }
    }
    if found.is_empty() {
        found.push(Target::Job);
    }
    found
}

fn in_plan(plan: &Plan, target: &Target) -> Option<HitBy> {
    match target {
        // A plan that selects everything also lists every test, but for a
        // suite whose whole run waits for a later stage.
        Target::Test(path) if plan.all && (!waits_whole(plan) || listed(plan, path)) => {
            Some(HitBy::RunAll)
        }
        Target::Test(path) if plan.tests.iter().any(|t| &t.path == path) => Some(HitBy::Selected),
        Target::Check(id) if plan.checks.iter().any(|c| &c.id == id) => Some(HitBy::Check),
        _ => None,
    }
}

/// For a test the plan left out, the runner that waits and the stage it
/// waits for, when its runner is one the plan defers.
fn waits_for(plan: &Plan, runners: &BTreeMap<String, String>, target: &Target) -> Option<String> {
    let Target::Test(path) = target else {
        return None;
    };
    let runner = runners.get(path)?;
    let d = (plan.deferred.iter())
        .find(|d| &d.id == runner && d.kind == fairlead_core::plan::InvocationKind::Runner)?;
    Some(format!("`{runner}` waits for the {} stage", d.from))
}

fn waits_whole(plan: &Plan) -> bool {
    plan.deferred
        .iter()
        .any(|d| !d.why.is_stage() && d.kind == fairlead_core::plan::InvocationKind::Runner)
}

fn listed(plan: &Plan, path: &str) -> bool {
    plan.tests.iter().any(|t| t.path == path)
}

/// A plan at a commit, with the test files the tree had and the runner
/// each belongs to.
struct PlanAt {
    plan: Plan,
    tests: BTreeSet<String>,
    runners: BTreeMap<String, String>,
    seconds: f64,
}

/// The files and workspace packages at the checked-out commit.
struct Snapshot {
    files: Vec<String>,
    packages: Vec<(String, String)>,
}

pub struct Replayer<'a> {
    pub clone: &'a Path,
    pub worktree: Worktree,
    pub config: &'a Config,
    pub sources: Sources,
}

impl Replayer<'_> {
    /// The plan for `base..head` with `head` checked out.
    fn plan_between(&self, base: &str, head: &str) -> Result<PlanAt, String> {
        self.worktree.checkout(head)?;
        let started = Instant::now();
        let mut scan = build(&self.worktree.path, self.config).map_err(|e| e.to_string())?;
        let changes = plan_git::changes(&self.worktree.path, base)?;
        let modules = fairlead_tests::modules::Modules::discover(
            &scan.tree,
            &scan.packages,
            &self.config.modules,
        )?;
        let found = fairlead_tests::testfiles::discover(&scan.tree, self.config, &modules)?.tests;
        let runners: BTreeMap<String, String> = (found.iter())
            .filter_map(|t| {
                let runner = self.config.tests.runners.items().get(t.runner?)?;
                Some((t.path.clone(), runner.id.clone()))
            })
            .collect();
        let tests: BTreeSet<String> = found.into_iter().map(|t| t.path).collect();
        let input = Input {
            base_files: fairlead_tests::planner::base_files(&self.worktree.path, base, &changes),
            everything: None,
            full_suites: false,
            stage: None,
            changes,
            base: Some(base.to_string()),
            head: head.to_string(),
            config_digest: fairlead_tests::digest::config_digest(self.config),
            tree_hash: tree_of(self.clone, head).unwrap_or_default(),
        };
        let plan = plan(&mut scan, self.config, input)?;
        Ok(PlanAt {
            plan,
            tests,
            runners,
            seconds: started.elapsed().as_secs_f64(),
        })
    }

    fn snapshot(&self) -> Snapshot {
        let tree = fairlead_lang::tree::Tree::scan(&self.worktree.path);
        let packages = fairlead_lang::workspace::discover(&tree)
            .into_iter()
            .map(|p| (p.name, p.dir))
            .collect();
        Snapshot {
            files: tree.files,
            packages,
        }
    }
}

/// The run-all path or unreached file that widened a plan to every test,
/// as `kind path-group`: a top directory for nested paths, else the file.
fn widened_by(plan: &Plan, total: usize) -> Option<String> {
    if !plan.all && plan.tests.len() < total {
        return None;
    }
    let group = |path: &str| match path.split_once('/') {
        Some((top, _)) => format!("{top}/**"),
        None => path.to_string(),
    };
    plan.tests.iter().find_map(|t| match &t.reason {
        Reason::RunAll { path, .. } => Some(format!("run-all {}", group(path))),
        Reason::Unreached { path, .. } => Some(format!("unreached {}", group(path))),
        _ => None,
    })
}

/// Why a hit's target is in the plan: the selection's reason, or what
/// widened the plan to everything.
fn why_hit(plan: &Plan, target: &Target, by: HitBy, widened: &Option<String>) -> String {
    match (by, target) {
        (HitBy::RunAll, _) => match widened {
            Some(cause) => format!("the plan selects everything ({cause})"),
            None => "the plan selects everything".into(),
        },
        (HitBy::Selected, Target::Test(path)) => plan
            .tests
            .iter()
            .find(|t| &t.path == path)
            .map(|t| format!("selected: {}", render::reason(&t.reason)))
            .unwrap_or_default(),
        (HitBy::Check, Target::Check(id)) => plan
            .checks
            .iter()
            .find(|c| &c.id == id)
            .map(|c| format!("check: {}", render::reason(&c.reason)))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn changed_paths(plan: &Plan) -> Vec<String> {
    plan.changed
        .iter()
        .flat_map(|c| std::iter::once(c.path.clone()).chain(c.from.clone()))
        .collect()
}

/// Where a replay has got to, after each failed run it planned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub planned: usize,
    /// Failed runs in the window, the ones there are to plan.
    pub runs: usize,
    /// Hits and misses so far.
    pub judged: usize,
    pub misses: usize,
    pub run_id: u64,
    /// How long this run took to plan and judge.
    pub seconds: f64,
}

pub fn replay(replayer: &Replayer, rows: &[Row], window: &Window) -> Replayed {
    replay_with(replayer, rows, window, &mut |_| {})
}

/// `replay`, calling `progress` after each failed run is planned and judged.
pub fn replay_with(
    replayer: &Replayer,
    rows: &[Row],
    window: &Window,
    progress: &mut dyn FnMut(&Progress),
) -> Replayed {
    let mut out = Replayed::default();
    let mut rows: Vec<&Row> = rows
        .iter()
        .filter(|r| window.contains(&r.created_at))
        .collect();
    rows.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    let failed: Vec<&Row> = rows
        .iter()
        .copied()
        .filter(|r| r.jobs.iter().any(Job::failed))
        .collect();
    for row in &failed {
        out.runs += 1;
        let started = Instant::now();
        replay_row(replayer, row, &rows, &mut out);
        let count = |o: Outcome| out.failures.iter().filter(|f| f.outcome == o).count();
        progress(&Progress {
            planned: out.runs,
            runs: failed.len(),
            judged: count(Outcome::Hit) + count(Outcome::Miss),
            misses: count(Outcome::Miss),
            run_id: row.run_id,
            seconds: started.elapsed().as_secs_f64(),
        });
    }
    out.quarantine = crate::quarantine::apply(
        &replayer.sources.quarantine,
        &mut out.failures,
        &window.until,
    );
    // An entry someone declared explains a failure better than an inference,
    // so only what quarantine leaves can be inherited.
    out.inherited = crate::inherited::apply(&mut out.failures, &rows);
    out.waves = crate::waves::apply(&mut out.failures, &rows);
    out.recurring = crate::recurring::apply(&mut out.failures);
    out
}

fn record(
    out: &mut Replayed,
    row: &Row,
    job: &str,
    target: Target,
    outcome: Outcome,
    detail: impl Into<String>,
    changed: &[String],
) {
    out.failures.push(Failure {
        run_id: row.run_id,
        attempt: row.attempt,
        event: row.event.clone(),
        pr: row.pr,
        head_sha: row.head_sha.clone(),
        base_sha: row.base_sha.clone(),
        created_at: row.created_at.clone(),
        job: job.to_string(),
        target,
        outcome,
        hit_by: None,
        why: String::new(),
        judged: None,
        detail: detail.into(),
        changed: changed.to_vec(),
    });
}

fn replay_row(r: &Replayer, row: &Row, all: &[&Row], out: &mut Replayed) {
    let mut failed: Vec<&Job> = Vec::new();
    for job in row.jobs.iter().filter(|j| j.failed()) {
        if r.sources.ignores(job) {
            record(out, row, &job.name, Target::Job, Outcome::Ignored, "", &[]);
        } else if !r.sources.watches(job) {
            record(
                out,
                row,
                &job.name,
                Target::Job,
                Outcome::Unwatched,
                "",
                &[],
            );
        } else {
            failed.push(job);
        }
    }
    if failed.is_empty() {
        return;
    }
    if !has_commit(r.clone, &row.head_sha) {
        return unavailable(out, row, &failed, "head commit not in the clone");
    }
    if row.event == SCHEDULE {
        return replay_scheduled(r, row, failed, all, out);
    }
    let Some(base) = base_of(r, row).and_then(|b| merge_base(r.clone, &b, &row.head_sha)) else {
        return unavailable(out, row, &failed, "no merge base with the recorded base");
    };
    judge(r, row, &base, failed, all, out);
}

/// The event of a scheduled run, which runs everything where pushes run the plan.
pub const SCHEDULE: &str = "schedule";

fn unavailable(out: &mut Replayed, row: &Row, jobs: &[&Job], why: &str) {
    for job in jobs {
        record(
            out,
            row,
            &job.name,
            Target::Job,
            Outcome::Unavailable,
            why,
            &[],
        );
    }
}

/// A scheduled run is judged, job by job, against the newest earlier
/// scheduled run of its workflow that passed the job: the pushes between
/// the two ran only what their plans selected, so a failing test the change
/// since then doesn't reach got past them.
fn replay_scheduled(r: &Replayer, row: &Row, failed: Vec<&Job>, all: &[&Row], out: &mut Replayed) {
    let mut by_green: std::collections::BTreeMap<String, Vec<&Job>> = Default::default();
    for job in failed {
        match last_green(row, job, all) {
            Some(green) => by_green
                .entry(green.head_sha.clone())
                .or_default()
                .push(job),
            None => unavailable(
                out,
                row,
                &[job],
                "no earlier scheduled run in the window passed the job",
            ),
        }
    }
    for (green, jobs) in by_green {
        if !has_commit(r.clone, &green) {
            unavailable(
                out,
                row,
                &jobs,
                "the last green run's commit isn't in the clone",
            );
            continue;
        }
        if tree_of(r.clone, &green) == tree_of(r.clone, &row.head_sha) {
            for job in &jobs {
                record(
                    out,
                    row,
                    &job.name,
                    Target::Job,
                    Outcome::Unconfirmed,
                    "an earlier scheduled run passed it on the same tree",
                    &[],
                );
            }
            continue;
        }
        let Some(base) = merge_base(r.clone, &green, &row.head_sha) else {
            unavailable(out, row, &jobs, "no merge base with the last green run");
            continue;
        };
        let pushes = first_parent_range(r.clone, &base, &row.head_sha).unwrap_or_default();
        let start = out.failures.len();
        judge(r, row, &base, jobs, all, out);
        let came_in = introduced(&pushes, &base, &row.head_sha, all);
        for f in &mut out.failures[start..] {
            if f.outcome == Outcome::Miss {
                f.detail = came_in.clone();
            }
        }
    }
}

/// The newest earlier run of the same event and workflow that passed `job`.
pub fn last_green<'a>(row: &Row, job: &Job, all: &[&'a Row]) -> Option<&'a Row> {
    all.iter()
        .copied()
        .filter(|o| {
            o.event == row.event
                && o.workflow == row.workflow
                && o.created_at < row.created_at
                && o.jobs
                    .iter()
                    .any(|j| j.name == job.name && j.conclusion == "success")
        })
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
}

/// Where an escape came in: the one push since the last green run, with
/// the pull request its recorded push run names, or else the range.
fn introduced(pushes: &[String], base: &str, head: &str, all: &[&Row]) -> String {
    let short = |sha: &str| sha.chars().take(9).collect::<String>();
    match pushes {
        [one] => {
            let pr = all
                .iter()
                .find(|r| r.event == "push" && &r.head_sha == one)
                .and_then(|r| r.pr);
            format!(
                "push {}{}",
                short(one),
                pr.map_or(String::new(), |p| format!(" (PR {p})"))
            )
        }
        _ => format!(
            "one of {} pushes in {}..{}",
            pushes.len(),
            short(base),
            short(head)
        ),
    }
}

/// Plans `base..head` at the row's commit and classes each failed job's
/// targets against it.
fn judge(r: &Replayer, row: &Row, base: &str, failed: Vec<&Job>, all: &[&Row], out: &mut Replayed) {
    let PlanAt {
        plan,
        tests,
        runners,
        seconds,
    } = match r.plan_between(base, &row.head_sha) {
        Ok(p) => p,
        Err(e) => {
            for job in &failed {
                record(
                    out,
                    row,
                    &job.name,
                    Target::Job,
                    Outcome::Error,
                    e.clone(),
                    &[],
                );
            }
            return;
        }
    };
    let widened = widened_by(&plan, tests.len());
    out.plans.push(Planned {
        run_id: row.run_id,
        selected: plan.tests.len(),
        total: tests.len(),
        all: plan.all,
        seconds,
        widened: widened.clone(),
    });
    let changed = changed_paths(&plan);
    let snapshot = r.snapshot();
    let repo = Repo {
        files: &snapshot.files,
        packages: &snapshot.packages,
    };
    let root = r.worktree.path.clone();
    let read = move |f: &str| std::fs::read_to_string(root.join(f)).ok();
    // Attribution reads the worktree, so every job is attributed before
    // anything else can touch it.
    let named: Vec<(&Job, Vec<Target>)> = failed
        .into_iter()
        .map(|job| (job, targets(job, &r.sources, &repo, &tests, &read)))
        .collect();
    for (job, found) in named {
        let flaky = passed_on_another_attempt(row, job, all)
            || crate::signals::timed_out_without_assertion(&job.log);
        let mut retried = None;
        for target in found {
            let hit_by = in_plan(&plan, &target);
            let waits = hit_by
                .is_none()
                .then(|| waits_for(&plan, &runners, &target))
                .flatten();
            let outcome = if target == Target::Job {
                Outcome::Unattributed
            } else if flaky {
                Outcome::Flaky
            } else if hit_by.is_some() {
                Outcome::Hit
            } else if waits.is_some() {
                Outcome::Deferred
            } else if *retried
                .get_or_insert_with(|| passed_with_same_change(r, row, base, job, all))
            {
                Outcome::Unconfirmed
            } else {
                Outcome::Miss
            };
            let why = hit_by.map(|by| why_hit(&plan, &target, by, &widened));
            record(out, row, &job.name, target, outcome, "", &changed);
            let last = out.failures.last_mut().expect("just recorded");
            match outcome {
                Outcome::Hit => {
                    last.hit_by = hit_by;
                    last.why = why.unwrap_or_default();
                }
                Outcome::Deferred => last.why = waits.unwrap_or_default(),
                _ => {}
            }
        }
    }
}

/// The recorded base, or for a row without one: a push's first parent, the
/// diff its pull request's plan saw at merge time; else (the pull request
/// wasn't found) the default branch as it stood when the run started.
fn base_of(r: &Replayer, row: &Row) -> Option<String> {
    if let Some(base) = &row.base_sha {
        return Some(base.clone());
    }
    if row.event == "push" {
        return first_parent(r.clone, &row.head_sha);
    }
    first_parent_before(r.clone, "refs/remotes/origin/HEAD", &row.created_at)
}

/// Another attempt of the same run passed `job`: the same tree failed and
/// then passed, so the failure isn't the change's.
pub fn passed_on_another_attempt(row: &Row, job: &Job, all: &[&Row]) -> bool {
    all.iter().any(|other| {
        other.run_id == row.run_id
            && other.attempt != row.attempt
            && other
                .jobs
                .iter()
                .any(|j| j.name == job.name && j.conclusion == "success")
    })
}

/// A later run of the same pull request passed the job with the same change:
/// the same head, or a head whose diff from its merge base has the same
/// patch id (a rebase). The change can't be what failed.
fn passed_with_same_change(r: &Replayer, row: &Row, base: &str, job: &Job, all: &[&Row]) -> bool {
    if row.event == "push" || row.event == SCHEDULE {
        return passed_on_same_tree(r, row, job, all);
    }
    let Some(pr) = row.pr else {
        return false;
    };
    let mut ours: Option<Option<String>> = None;
    all.iter().any(|other| {
        let passed = other.pr == Some(pr)
            && other.created_at > row.created_at
            && other
                .jobs
                .iter()
                .any(|j| j.name == job.name && j.conclusion == "success");
        if !passed {
            return false;
        }
        if other.head_sha == row.head_sha {
            return true;
        }
        let theirs = base_of(r, other)
            .and_then(|b| merge_base(r.clone, &b, &other.head_sha))
            .and_then(|mb| patch_id(r.clone, &mb, &other.head_sha));
        let ours = ours.get_or_insert_with(|| patch_id(r.clone, base, &row.head_sha));
        theirs.is_some() && &theirs == ours
    })
}

/// A later run of the same event on the same tree passed the job, so the
/// tree can't be what failed: a revert and reland, or a re-run the history
/// recorded as a new run.
fn passed_on_same_tree(r: &Replayer, row: &Row, job: &Job, all: &[&Row]) -> bool {
    let mut ours: Option<Option<String>> = None;
    all.iter().any(|other| {
        let passed = other.event == row.event
            && other.run_id != row.run_id
            && other.created_at > row.created_at
            && other
                .jobs
                .iter()
                .any(|j| j.name == job.name && j.conclusion == "success");
        if !passed {
            return false;
        }
        let ours = ours.get_or_insert_with(|| tree_of(r.clone, &row.head_sha));
        ours.is_some() && &tree_of(r.clone, &other.head_sha) == ours
    })
}
