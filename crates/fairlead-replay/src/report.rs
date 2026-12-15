//! The replay report: recall over attributed failures, what else each
//! failure turned out to be, how much each plan selected, and each miss
//! with the rule that would have caught it.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use crate::run::{Failure, HitBy, Outcome, Replayed, Target};
use crate::window::Window;

#[derive(Debug, Clone, Serialize)]
pub struct Miss {
    pub run_id: u64,
    pub attempt: u32,
    /// `push` for a failure on the default branch the merge's plan left out,
    /// `schedule` for one a scheduled full run caught that no push's plan reached.
    pub event: String,
    pub pr: Option<u64>,
    pub head_sha: String,
    /// The CI job it failed in.
    pub job: String,
    pub target: String,
    pub changed: Vec<String>,
    /// An owner rule that would have selected it.
    pub fix: String,
    /// For a scheduled run's escape: the push it came in with, or the range.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub introduced: Option<String>,
}

/// Recall for the runs of one event, such as `merge_group`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct EventRecall {
    pub hits: usize,
    pub misses: usize,
    pub unconfirmed: usize,
    pub recall: Option<f64>,
    pub strict_recall: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub repo: String,
    pub from: String,
    pub until: String,
    pub runs: usize,
    pub hits: usize,
    /// Hits by how the target got into the plan.
    pub hits_selected: usize,
    pub hits_run_all: usize,
    pub hits_check: usize,
    pub misses: Vec<Miss>,
    /// Failures in a suite the plan left for a later stage, apart from
    /// misses: the plan says that stage runs them.
    pub deferred: usize,
    /// How many of them each waiting runner accounts for.
    pub deferred_by: BTreeMap<String, usize>,
    pub flaky: usize,
    pub unconfirmed: usize,
    pub unattributed: usize,
    pub unavailable: usize,
    pub errors: usize,
    /// Failed jobs no rule watches, by job name.
    pub unwatched: BTreeMap<String, usize>,
    pub ignored: usize,
    /// Hits and misses: the failures recall is measured on.
    pub judged: usize,
    /// Hits over hits and misses; `None` with nothing attributed.
    pub recall: Option<f64>,
    /// Recall with quarantined failures counted as what they would have been.
    pub raw_recall: Option<f64>,
    pub raw_judged: usize,
    pub quarantined: usize,
    pub quarantine: Vec<crate::quarantine::Entry>,
    /// Failures that came with the base branch, by base, job and test.
    pub inherited: usize,
    pub inherited_groups: Vec<crate::inherited::Group>,
    /// Failures of a runner-image change, by job, test and image.
    pub environment: usize,
    pub waves: Vec<crate::waves::Wave>,
    /// Failures set aside as recurring: the test failed alike across
    /// unrelated pull requests on different bases.
    pub recurring: usize,
    pub recurring_groups: Vec<crate::recurring::Group>,
    /// Hits over hits, misses and unconfirmed failures.
    pub strict_recall: Option<f64>,
    pub by_event: BTreeMap<String, EventRecall>,
    /// The attributed-failure gate from `replay.min_failures`.
    pub min_failures: u32,
    pub median_selected: Option<f64>,
    pub p90_selected: Option<f64>,
    pub run_all_share: Option<f64>,
    pub median_plan_seconds: Option<f64>,
    pub p90_plan_seconds: Option<f64>,
    /// Plans that selected every test, by what widened them.
    pub widened_by: BTreeMap<String, usize>,
    /// The first plan's time, with the parse cache cold.
    pub first_plan_seconds: Option<f64>,
    /// The same window replayed under the base branch's config.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comparison: Option<crate::compare::Comparison>,
}

fn ratio(hits: usize, of: usize) -> Option<f64> {
    (of > 0).then(|| hits as f64 / of as f64)
}

fn quantile(mut values: Vec<f64>, q: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let index = ((values.len() - 1) as f64 * q).round() as usize;
    Some(values[index])
}

pub fn dir_glob(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/**"),
        None => "**".into(),
    }
}

/// Whether a glob matches every path, as a root-level file's directory does.
pub fn matches_everything(glob: &str) -> bool {
    glob.trim_start_matches("./")
        .split('/')
        .all(|part| part == "**" || part == "*")
}

/// The owner rule that ties `test` to `changed`, or none when either sits
/// at the root: a rule there would select every test on every change.
pub fn owner_rule(test: &str, changed: &str) -> Option<String> {
    let (tests, covers) = (dir_glob(test), dir_glob(changed));
    (!matches_everything(&tests) && !matches_everything(&covers))
        .then(|| format!("[[tests.owners]] match = \"{tests}\", covers = [\"{covers}\"]"))
}

/// Why no owner rule is offered for a file at the repository root.
pub const ROOT_NO_RULE: &str =
    "no rule suggested: a file at the repository root would make a rule that selects every test";

/// On the default branch, a miss is a failure that got past the plan.
fn escape(event: &str) -> bool {
    event == "push" || event == crate::run::SCHEDULE
}

fn miss(f: &Failure) -> Miss {
    let target = match &f.target {
        Target::Test(p) => p.clone(),
        Target::Check(id) => format!("check {id}"),
        Target::Job => format!("job {}", f.job),
    };
    // A test or a document can't break another test, so neither is a cause
    // worth an owner rule.
    let cause = f
        .changed
        .iter()
        .find(|c| !crate::inherited::is_test_name(c) && !is_document(c));
    let fix = match (&f.target, cause) {
        (Target::Test(test), Some(changed)) => {
            owner_rule(test, changed).unwrap_or_else(|| ROOT_NO_RULE.into())
        }
        (Target::Check(_), Some(changed)) if matches_everything(&dir_glob(changed)) => {
            ROOT_NO_RULE.into()
        }
        (Target::Check(id), Some(changed)) => {
            format!("add \"{}\" to the paths of check {id}", dir_glob(changed))
        }
        (_, None) if !f.changed.is_empty() => {
            "no rule suggested: only tests or documents changed, so the test likelier failed on its own".into()
        }
        _ => "no rule suggested".into(),
    };
    Miss {
        run_id: f.run_id,
        attempt: f.attempt,
        event: f.event.clone(),
        pr: f.pr,
        head_sha: f.head_sha.clone(),
        job: f.job.clone(),
        target,
        changed: f.changed.clone(),
        fix,
        introduced: (f.event == crate::run::SCHEDULE && !f.detail.is_empty())
            .then(|| f.detail.clone()),
    }
}

fn is_document(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    [".md", ".mdx", ".txt", ".rst", ".adoc"]
        .iter()
        .any(|ext| name.ends_with(ext))
        || name == "license"
}

pub fn report(repo: &str, window: &Window, min_failures: u32, replayed: &Replayed) -> Report {
    let count = |o: Outcome| replayed.failures.iter().filter(|f| f.outcome == o).count();
    let hits = count(Outcome::Hit);
    let misses: Vec<Miss> = replayed
        .failures
        .iter()
        .filter(|f| f.outcome == Outcome::Miss)
        .map(miss)
        .collect();
    let judged = hits + misses.len();
    let ratios: Vec<f64> = replayed
        .plans
        .iter()
        .filter(|p| p.total > 0)
        .map(|p| {
            if p.all {
                1.0
            } else {
                p.selected as f64 / p.total as f64
            }
        })
        .collect();
    let plans = replayed.plans.len();
    let hit_by = |by: HitBy| {
        replayed
            .failures
            .iter()
            .filter(|f| f.outcome == Outcome::Hit && f.hit_by == Some(by))
            .count()
    };
    let mut deferred_by = BTreeMap::new();
    for f in (replayed.failures.iter()).filter(|f| f.outcome == Outcome::Deferred) {
        *deferred_by.entry(f.why.clone()).or_insert(0) += 1;
    }
    let mut unwatched = BTreeMap::new();
    for f in replayed
        .failures
        .iter()
        .filter(|f| f.outcome == Outcome::Unwatched)
    {
        *unwatched.entry(f.job.clone()).or_insert(0) += 1;
    }
    let mut by_event: BTreeMap<String, EventRecall> = BTreeMap::new();
    for f in &replayed.failures {
        let e = by_event.entry(f.event.clone()).or_default();
        match f.outcome {
            Outcome::Hit => e.hits += 1,
            Outcome::Miss => e.misses += 1,
            Outcome::Unconfirmed => e.unconfirmed += 1,
            _ => {}
        }
    }
    by_event.retain(|_, e| e.hits + e.misses + e.unconfirmed > 0);
    for e in by_event.values_mut() {
        e.recall = ratio(e.hits, e.hits + e.misses);
        e.strict_recall = ratio(e.hits, e.hits + e.misses + e.unconfirmed);
    }
    let unconfirmed = count(Outcome::Unconfirmed);
    let would = |o: Outcome| {
        replayed
            .failures
            .iter()
            .filter(|f| f.judged == Some(o))
            .count()
    };
    let raw_hits = hits + would(Outcome::Hit);
    let raw_judged = raw_hits + misses.len() + would(Outcome::Miss);
    let seconds: Vec<f64> = replayed.plans.iter().map(|p| p.seconds).collect();
    let mut widened_by = BTreeMap::new();
    for why in replayed.plans.iter().filter_map(|p| p.widened.clone()) {
        *widened_by.entry(why).or_insert(0) += 1;
    }
    Report {
        repo: repo.to_string(),
        from: window.from.clone(),
        until: window.until.clone(),
        runs: replayed.runs,
        hits,
        hits_selected: hit_by(HitBy::Selected),
        hits_run_all: hit_by(HitBy::RunAll),
        hits_check: hit_by(HitBy::Check),
        flaky: count(Outcome::Flaky),
        unconfirmed,
        unattributed: count(Outcome::Unattributed),
        unavailable: count(Outcome::Unavailable),
        errors: count(Outcome::Error),
        unwatched,
        ignored: count(Outcome::Ignored),
        judged,
        recall: ratio(hits, judged),
        raw_recall: ratio(raw_hits, raw_judged),
        raw_judged,
        quarantined: count(Outcome::Quarantined),
        quarantine: replayed.quarantine.clone(),
        inherited: count(Outcome::Inherited),
        inherited_groups: replayed.inherited.clone(),
        environment: count(Outcome::Environment),
        waves: replayed.waves.clone(),
        recurring: count(Outcome::Recurring),
        recurring_groups: replayed.recurring.clone(),
        strict_recall: ratio(hits, judged + unconfirmed),
        by_event,
        min_failures,
        median_selected: quantile(ratios.clone(), 0.5),
        p90_selected: quantile(ratios, 0.9),
        run_all_share: (plans > 0)
            .then(|| replayed.plans.iter().filter(|p| p.all).count() as f64 / plans as f64),
        median_plan_seconds: quantile(seconds.clone(), 0.5),
        p90_plan_seconds: quantile(seconds.clone(), 0.9),
        widened_by,
        first_plan_seconds: seconds.first().copied(),
        misses,
        deferred: count(Outcome::Deferred),
        deferred_by,
        comparison: None,
    }
}

fn pct(v: Option<f64>) -> String {
    v.map_or("-".into(), |v| format!("{:.1}%", v * 100.0))
}

fn secs(v: Option<f64>) -> String {
    v.map_or("-".into(), |s| format!("{s:.2} s"))
}

pub fn text(r: &Report) -> String {
    let mut out = String::new();
    let judged = r.hits + r.misses.len();
    let gate = if judged as u32 >= r.min_failures {
        "met"
    } else {
        "not met"
    };
    let _ = writeln!(out, "{} ({} to {})", r.repo, r.from, r.until);
    let _ = writeln!(
        out,
        "  runs {}  attributed failures {judged} (gate {}: {gate})  recall {}  strict recall {}",
        r.runs,
        r.min_failures,
        pct(r.recall),
        pct(r.strict_recall)
    );
    let unwatched: usize = r.unwatched.values().sum();
    if gate == "not met" && unwatched > judged {
        let _ = writeln!(
            out,
            "  {unwatched} failed jobs are named by no rule, so their failures are not counted: name them under `[[replay.failures]]`, or under `ignore` in `[replay]` when a job runs no test (listed below)"
        );
    }
    if !r.quarantine.is_empty()
        || !r.inherited_groups.is_empty()
        || !r.waves.is_empty()
        || !r.recurring_groups.is_empty()
    {
        let _ = writeln!(
            out,
            "  raw recall {} (n={})  adjusted {} (n={}), {} quarantined, {} inherited, {} environment, {} recurring",
            pct(r.raw_recall),
            r.raw_judged,
            pct(r.recall),
            r.judged,
            r.quarantined,
            r.inherited,
            r.environment,
            r.recurring
        );
        for g in &r.recurring_groups {
            let pulls: Vec<String> = g.pulls.iter().map(u64::to_string).collect();
            let _ = writeln!(
                out,
                "    recurring {}  [{}]  unrelated pull requests failed it alike: PRs {}; {} would-be hits, {} misses",
                g.path,
                g.job,
                pulls.join(", "),
                g.would_hit,
                g.would_miss
            );
            let _ = writeln!(
                out,
                "      if it's flaky: [[replay.quarantine]] path = \"{}\", job = \"^{}$\", reason = \"fails across unrelated pull requests\", until = \"YYYY-MM-DD\"",
                g.path,
                regex::escape(&g.job)
            );
        }
        for w in &r.waves {
            let pulls: Vec<String> = w.pulls.iter().map(u64::to_string).collect();
            let _ = writeln!(
                out,
                "    wave {}  [{}]  image {} -> {} from {}: PRs {}; {} would-be hits, {} misses",
                w.path,
                w.job,
                w.from,
                w.to,
                &w.since[..w.since.len().min(10)],
                pulls.join(", "),
                w.would_hit,
                w.would_miss
            );
        }
        for g in &r.inherited_groups {
            let evidence = match g.evidence {
                crate::inherited::Evidence::Base => "the base's own run failed it",
                crate::inherited::Evidence::Pulls => "unrelated pull requests failed it alike",
            };
            let pulls: Vec<String> = g.pulls.iter().map(u64::to_string).collect();
            let _ = writeln!(
                out,
                "    inherited {}  [{}]  base {}: {evidence}; PRs {}; {} would-be hits, {} misses; {}",
                g.path,
                g.job,
                &g.base_sha[..g.base_sha.len().min(10)],
                pulls.join(", "),
                g.would_hit,
                g.would_miss,
                if g.resolved { "fixed later" } else { "unresolved" }
            );
        }
        for q in &r.quarantine {
            let _ = writeln!(
                out,
                "    quarantine {}  [{}]  {}: {} absorbed ({} would-be hits, {} misses), {} pull requests, until {}",
                q.path,
                q.job,
                q.status.name(),
                q.absorbed,
                q.would_hit,
                q.would_miss,
                q.pulls,
                q.until
            );
            if !q.jobs.is_empty() {
                let _ = writeln!(out, "      in jobs: {}", q.jobs.join(", "));
            }
            if !q.other_jobs.is_empty() {
                let _ = writeln!(out, "      also failed in: {}", q.other_jobs.join(", "));
            }
        }
    }
    let _ = writeln!(
        out,
        "  hits {} (selected {}, run_all {}, checks {})  misses {}  deferred {}",
        r.hits,
        r.hits_selected,
        r.hits_run_all,
        r.hits_check,
        r.misses.len(),
        r.deferred
    );
    if r.deferred > 0 {
        let by: Vec<String> = (r.deferred_by.iter())
            .map(|(why, n)| format!("{n}: {why}"))
            .collect();
        let _ = writeln!(
            out,
            "  deferred, not counted in recall: the plan left their suite for a later stage ({})",
            by.join("; ")
        );
    }
    let _ = writeln!(
        out,
        "  flaky {}  unconfirmed {}  unattributed {}  unavailable {}  errors {}  ignored {}",
        r.flaky, r.unconfirmed, r.unattributed, r.unavailable, r.errors, r.ignored
    );
    for (event, e) in &r.by_event {
        let (label, missed) = match event.as_str() {
            "push" => ("push (after merge)", "escapes"),
            crate::run::SCHEDULE => ("schedule (full runs)", "escapes"),
            other => (other, "misses"),
        };
        let _ = writeln!(
            out,
            "  {label}: hits {}  {missed} {}  unconfirmed {}  recall {}  strict {}",
            e.hits,
            e.misses,
            e.unconfirmed,
            pct(e.recall),
            pct(e.strict_recall)
        );
    }
    let _ = writeln!(
        out,
        "  selected: median {}  p90 {}  run_all {}",
        pct(r.median_selected),
        pct(r.p90_selected),
        pct(r.run_all_share)
    );
    let _ = writeln!(
        out,
        "  plan time: first {}  median {}  p90 {}",
        secs(r.first_plan_seconds),
        secs(r.median_plan_seconds),
        secs(r.p90_plan_seconds)
    );
    if !r.widened_by.is_empty() {
        let mut by: Vec<(&String, &usize)> = r.widened_by.iter().collect();
        by.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let _ = writeln!(out, "  plans that selected everything, by cause:");
        for (why, n) in by.iter().take(10) {
            let _ = writeln!(out, "    {n:>4}  {why}");
        }
    }
    if !r.unwatched.is_empty() {
        let _ = writeln!(out, "  unwatched failed jobs (no rule names them):");
        for (job, n) in &r.unwatched {
            let _ = writeln!(out, "    {n:>4}  {job}");
        }
    }
    for m in &r.misses {
        let _ = writeln!(
            out,
            "\n  {}  run {} attempt {} (PR {})  {}  [{}]",
            if escape(&m.event) { "escape" } else { "miss" },
            m.run_id,
            m.attempt,
            m.pr.map_or("-".into(), |p| p.to_string()),
            m.target,
            m.job
        );
        let _ = writeln!(out, "        changed: {}", m.changed.join(", "));
        if let Some(introduced) = &m.introduced {
            let _ = writeln!(out, "        introduced: {introduced}");
        }
        let _ = writeln!(out, "        fix: {}", m.fix);
    }
    if let Some(c) = &r.comparison {
        out.push_str(&crate::compare::text(c));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missed(changed: &[&str]) -> Failure {
        Failure {
            run_id: 1,
            attempt: 1,
            event: "pull_request".into(),
            pr: Some(1),
            head_sha: "head".into(),
            base_sha: None,
            created_at: "2026-09-01T10:00:00Z".into(),
            job: "jvm".into(),
            target: Target::Test("okhttp/src/jvmTest/kotlin/okhttp3/CallTest.kt".into()),
            outcome: Outcome::Miss,
            hit_by: None,
            why: String::new(),
            judged: None,
            detail: String::new(),
            changed: changed.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn a_miss_after_only_tests_or_documents_changed_suggests_no_owner_rule() {
        let fix = miss(&missed(&[
            "okhttp-java-net-cookiejar/README.md",
            "okhttp/src/jvmTest/kotlin/okhttp3/FastFallbackTest.kt",
        ]))
        .fix;
        assert!(
            fix.starts_with("no rule suggested: only tests or documents"),
            "{fix}"
        );
    }

    #[test]
    fn a_root_level_test_or_change_suggests_no_rule_that_matches_everything() {
        let mut f = missed(&["build.gradle.kts"]);
        assert_eq!(miss(&f).fix, ROOT_NO_RULE);
        f.target = Target::Test("RootTest.kt".into());
        f.changed = vec!["okhttp/src/main/kotlin/okhttp3/Call.kt".into()];
        assert_eq!(miss(&f).fix, ROOT_NO_RULE);
        f.target = Target::Check("lint".into());
        f.changed = vec!["settings.gradle.kts".into()];
        assert_eq!(miss(&f).fix, ROOT_NO_RULE);
        assert!(matches_everything("**") && matches_everything("./**/*"));
        assert!(!matches_everything("src/**"));
    }

    #[test]
    fn the_owner_rule_names_the_changed_source_not_the_first_path() {
        let fix = miss(&missed(&[
            "okhttp-dnsoverhttps/src/test/java/okhttp3/DnsOverHttpsTest.java",
            "okhttp-dnsoverhttps/src/main/kotlin/okhttp3/dnsoverhttps/DnsOverHttps.kt",
        ]))
        .fix;
        assert!(
            fix.contains(
                "covers = [\"okhttp-dnsoverhttps/src/main/kotlin/okhttp3/dnsoverhttps/**\"]"
            ),
            "{fix}"
        );
    }
}
