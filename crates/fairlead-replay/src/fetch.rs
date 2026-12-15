//! `replay fetch`: every completed pull request and merge queue run in the
//! window, and with `push` or `schedule` the default branch's push or
//! scheduled runs, each attempt as
//! its own row, so a job that failed and then passed
//! on a re-run is visible as flaky. Failed jobs keep their failure-level
//! annotations and log excerpts; rows already recorded are skipped before
//! any of their jobs are fetched, so weekly runs stay incremental.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::dataset::{log_excerpt, Annotation, Job, Row};
use crate::github::{Http, Reply};
use crate::window::add_days;

const PER_PAGE: usize = 100;
/// GitHub stops adding annotations past a per-step limit; a job with this
/// many may be missing some.
const ANNOTATION_CAP: usize = 10;
/// How many runs pass between two lines of progress.
const EVERY: usize = 25;
/// The events recorded unless others are asked for.
pub const EVENTS: [&str; 2] = ["pull_request", "merge_group"];
/// Every event a row can come from.
pub const KNOWN_EVENTS: [&str; 4] = ["pull_request", "merge_group", "push", "schedule"];

pub struct Options<'a> {
    pub repo: &'a str,
    /// The first day to list, `YYYY-MM-DD`.
    pub since: &'a str,
    /// A clone to fetch each head into and read base commits from.
    pub clone: Option<&'a Path>,
    /// Stop after this many run attempts, for a partial fetch.
    pub limit: Option<usize>,
    /// Only runs of these workflows, by file name or id; every workflow when empty.
    pub workflows: Vec<String>,
    /// The last day to list; the listing runs to the present without one.
    pub until: Option<&'a str>,
    /// The events to record, from `KNOWN_EVENTS`; `EVENTS` when empty.
    pub events: Vec<String>,
}

/// Why a fetch stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// Every run in the window is recorded.
    Complete,
    /// `limit` new attempts were recorded; more remain.
    Limit,
    /// The API refused or failed; the rows so far are still good.
    Error(String),
}

/// Retries after GitHub's secondary rate limit, which refuses bursts with a
/// 403 or 429 however much of the hourly budget is left. An exhausted
/// hourly budget (`X-RateLimit-Remaining: 0`) resets up to an hour later, so
/// it stops the fetch instead. A 5xx is GitHub failing, usually for a
/// moment, so it's retried after a short wait too.
const RETRIES: u32 = 3;
const SERVER_ERROR_WAIT: u64 = 5;

fn with_retry<T>(
    http: &dyn Http,
    what: &str,
    call: impl FnMut() -> Result<Reply<T>, String>,
) -> Result<Reply<T>, String> {
    with_retry_or_refused(http, what, false, call)
}

/// `with_retry`, but with `refused_ok` a plain refusal (a 403 that isn't a
/// rate limit, such as a token without the scope) comes back as the reply.
fn with_retry_or_refused<T>(
    http: &dyn Http,
    what: &str,
    refused_ok: bool,
    mut call: impl FnMut() -> Result<Reply<T>, String>,
) -> Result<Reply<T>, String> {
    let mut attempt = 0;
    loop {
        let reply = match call() {
            Ok(reply) => reply,
            // curl ran and the transfer failed: a timeout or a dropped connection.
            Err(e) if e.contains("curl: (") && attempt < RETRIES => {
                attempt += 1;
                let wait = SERVER_ERROR_WAIT * u64::from(attempt);
                eprintln!("fetch: {what} did not arrive ({e}); retrying in {wait} s");
                http.pause(wait);
                continue;
            }
            Err(e) => return Err(e),
        };
        if matches!(reply.status, 500 | 502 | 503 | 504) && attempt < RETRIES {
            attempt += 1;
            let wait = SERVER_ERROR_WAIT * u64::from(attempt);
            eprintln!(
                "fetch: GitHub answered {} for {what}; retrying in {wait} s",
                reply.status
            );
            http.pause(wait);
            continue;
        }
        if !matches!(reply.status, 403 | 429) {
            return Ok(reply);
        }
        let limited = reply.message.to_ascii_lowercase().contains("rate limit");
        if refused_ok && !limited && reply.status == 403 {
            return Ok(reply);
        }
        let why = if reply.message.is_empty() {
            "no message"
        } else {
            &reply.message
        };
        if limited && reply.remaining == Some(0) {
            return Err(format!(
                "GitHub refused {what} with {} ({why}): this token's hourly budget is spent{}. Rows so far are kept, and the same command continues from them",
                reply.status,
                reply.reset.map(resets_at).unwrap_or_default()
            ));
        }
        if !limited || attempt >= RETRIES {
            return Err(format!(
                "GitHub refused {what} with {} ({why}); rows so far are kept",
                reply.status
            ));
        }
        attempt += 1;
        let wait = reply.retry_after.unwrap_or(60 * u64::from(attempt));
        eprintln!(
            "fetch: GitHub limited {what} ({}); waiting {wait} s",
            reply.message
        );
        http.pause(wait);
    }
}

/// `, and refills at 14:05 UTC`, from the reset header's seconds since the epoch.
fn resets_at(epoch: u64) -> String {
    let minutes = epoch % 86_400 / 60;
    format!(
        ", and refills at {:02}:{:02} UTC",
        minutes / 60,
        minutes % 60
    )
}

fn request(http: &dyn Http, path: &str, gone_ok: bool) -> Result<Value, String> {
    let reply = with_retry(http, path, || http.get_json(path))?;
    match reply.status {
        200 => Ok(reply.body),
        404 | 410 if gone_ok => Ok(Value::Null),
        status => Err(format!("GitHub answered {status} for {path}")),
    }
}

/// The JSON at `path`, retried through rate limits and server errors.
pub fn get(http: &dyn Http, path: &str) -> Result<Value, String> {
    request(http, path, false)
}

/// Like `get`, but a resource GitHub no longer has (404, 410) reads as `null`.
pub fn get_gone_ok(http: &dyn Http, path: &str) -> Result<Value, String> {
    request(http, path, true)
}

static ANNOTATIONS_REFUSED: std::sync::Once = std::sync::Once::new();

/// A job's annotations, or none when the token can't read them: they sharpen
/// which test failed, but the run, its jobs and its log are worth a row anyway.
fn annotations(http: &dyn Http, path: &str) -> Result<Vec<Value>, String> {
    let reply = with_retry_or_refused(http, path, true, || http.get_json(path))?;
    match reply.status {
        200 => Ok(reply.body.as_array().cloned().unwrap_or_default()),
        404 | 410 => Ok(Vec::new()),
        403 => {
            ANNOTATIONS_REFUSED.call_once(|| {
                eprintln!(
                    "fetch: GitHub refused check run annotations ({}); fetching without them. The token needs `checks: read`",
                    reply.message
                );
            });
            Ok(Vec::new())
        }
        status => Err(format!("GitHub answered {status} for {path}")),
    }
}

fn str_of<'v>(v: &'v Value, key: &str) -> &'v str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn git(clone: &Path, args: &[&str]) -> Option<String> {
    let (key, value) = crate::git::NO_LAZY_FETCH;
    let out = Command::new("git")
        .env(key, value)
        // A fetch from a remote that wants a login fails; it never asks.
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("-C")
        .arg(clone)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// `gh-readonly-queue/<base>/pr-<N>-<base sha>`: the queue's PR and base.
pub fn merge_queue_branch(branch: &str) -> Option<(u64, String)> {
    let rest = branch.strip_prefix("gh-readonly-queue/")?;
    let (_, tail) = rest.rsplit_once("/pr-")?;
    let (number, sha) = tail.split_once('-')?;
    Some((number.parse().ok()?, sha.to_string()))
}

fn number_and_base(pull: &Value) -> Option<(u64, String)> {
    Some((
        pull.get("number")?.as_u64()?,
        pull.get("base")?.get("ref")?.as_str()?.to_string(),
    ))
}

/// The pull request a run's head belongs to, and its base branch: from the
/// run, from the commit's pulls, or, for a fork, which neither names, from
/// the pulls whose head is the fork's branch. A refusal (rate limit) is an
/// error, so the row isn't written without it.
fn pull_for(http: &dyn Http, repo: &str, run: &Value) -> Result<Option<(u64, String)>, String> {
    let sha = str_of(run, "head_sha");
    if let Some(found) = run
        .get("pull_requests")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(number_and_base)
    {
        return Ok(Some(found));
    }
    let pulls = get_gone_ok(http, &format!("/repos/{repo}/commits/{sha}/pulls"))?;
    if let Some(found) = pulls
        .as_array()
        .and_then(|a| a.first())
        .and_then(number_and_base)
    {
        return Ok(Some(found));
    }
    let owner = run
        .get("head_repository")
        .and_then(|r| r.get("owner"))
        .map_or("", |o| str_of(o, "login"));
    let branch = str_of(run, "head_branch");
    let plain = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c))
    };
    if !plain(owner) || !plain(branch) {
        return Ok(None);
    }
    let by_head = get_gone_ok(
        http,
        &format!("/repos/{repo}/pulls?head={owner}:{branch}&state=all&per_page=10"),
    )?;
    // A fork's branch name can be reused; a pull request opened after the run
    // can't be the one it ran for.
    let started = str_of(run, "created_at");
    let candidates: Vec<Value> = by_head
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| started.is_empty() || str_of(p, "created_at") <= started)
        .collect();
    let exact = candidates
        .iter()
        .find(|p| p.get("head").map_or("", |h| str_of(h, "sha")) == sha);
    Ok(exact.or(candidates.first()).and_then(number_and_base))
}

/// The repository's default branch, the base when no pull request is found.
fn default_branch(http: &dyn Http, repo: &str) -> Result<Option<String>, String> {
    let body = get_gone_ok(http, &format!("/repos/{repo}"))?;
    Ok(Some(str_of(&body, "default_branch").to_string()).filter(|b| !b.is_empty()))
}

/// Answers already fetched, so each costs one request per fetch.
#[derive(Default)]
struct Lookups {
    pulls: BTreeMap<String, Option<(u64, String)>>,
    default_branch: Option<Option<String>>,
}

impl Lookups {
    fn branch(&mut self, http: &dyn Http, repo: &str) -> Result<Option<String>, String> {
        if let Some(cached) = &self.default_branch {
            return Ok(cached.clone());
        }
        let branch = default_branch(http, repo)?;
        self.default_branch = Some(branch.clone());
        Ok(branch)
    }
}

fn plain_ref(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c))
}

/// A push's pull request, the one that merged it when the commit has
/// several, and its base: the pushed commit's first parent, the branch as
/// it stood before the merge.
fn push_pull_and_base(
    http: &dyn Http,
    opts: &Options,
    sha: &str,
    lookups: &mut Lookups,
) -> Result<(Option<u64>, Option<String>), String> {
    let pr = match lookups.pulls.get(sha) {
        Some(found) => found.as_ref().map(|(n, _)| *n),
        None => {
            let pulls = get_gone_ok(http, &format!("/repos/{}/commits/{sha}/pulls", opts.repo))?;
            let pulls = pulls.as_array().cloned().unwrap_or_default();
            let found = pulls
                .iter()
                .find(|p| str_of(p, "merge_commit_sha") == sha)
                .or(pulls.first())
                .and_then(number_and_base);
            lookups.pulls.insert(sha.to_string(), found.clone());
            found.map(|(n, _)| n)
        }
    };
    let base = opts.clone.and_then(|clone| {
        let _ = git(clone, &["fetch", "-q", "origin", "--end-of-options", sha]);
        git(clone, &["rev-parse", "--verify", "-q", &format!("{sha}^1")]).filter(|s| !s.is_empty())
    });
    Ok((pr, base))
}

/// The base branch's first-parent commit when the run started.
/// Whether a remote URL names `repo`, as `owner/name` with or without `.git`.
fn names(url: &str, repo: &str) -> bool {
    let url = url.trim_end_matches('/').to_ascii_lowercase();
    let url = url.strip_suffix(".git").unwrap_or(&url);
    let repo = repo.to_ascii_lowercase();
    url.strip_suffix(&repo)
        .is_some_and(|rest| rest.ends_with('/') || rest.ends_with(':'))
}

/// Refuses a clone of some other repository: every base would be read from
/// the wrong history, and nothing downstream could tell. A clone no remote
/// of which names the repository still passes when it holds the first run's
/// head, as a mirror or a renamed repository does.
fn clone_is_of(opts: &Options, run: &Value) -> Result<(), String> {
    let Some(clone) = opts.clone else {
        return Ok(());
    };
    let remotes = git(clone, &["remote", "-v"]).unwrap_or_default();
    let urls: BTreeSet<&str> = remotes
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .collect();
    if urls.iter().any(|url| names(url, opts.repo)) {
        return Ok(());
    }
    let sha = str_of(run, "head_sha");
    let held = !sha.is_empty()
        && (git(clone, &["cat-file", "-e", &format!("{sha}^{{commit}}")]).is_some()
            || git(clone, &["fetch", "-q", "origin", "--end-of-options", sha]).is_some());
    if held {
        return Ok(());
    }
    let found = match urls.is_empty() {
        true => "it has no remote".to_string(),
        false => format!(
            "its remotes are {}",
            urls.iter()
                .copied()
                .map(without_login)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    Err(format!(
        "`{}` isn't a checkout of {}: {found}, and it doesn't hold {}, the head of run {}. Base commits would be read from the wrong history; pass that repository's checkout to `--clone`",
        clone.display(),
        opts.repo,
        sha.get(..9).unwrap_or(sha),
        run.get("id").and_then(Value::as_u64).unwrap_or(0)
    ))
}

/// A remote URL without the `user:token@` some carry.
fn without_login(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('@') {
            Some((login, host)) if !login.contains('/') => format!("{scheme}://{host}"),
            _ => url.to_string(),
        },
        None => url.to_string(),
    }
}

fn base_at(clone: &Path, branch: &str, created_at: &str) -> Option<String> {
    git(
        clone,
        &["fetch", "-q", "origin", "--end-of-options", branch],
    )?;
    git(
        clone,
        &[
            "rev-list",
            "-1",
            "--first-parent",
            &format!("--before={created_at}"),
            &format!("origin/{branch}"),
        ],
    )
    .filter(|s| !s.is_empty())
}

/// A job as the dataset keeps it: a failed one with its failing steps,
/// annotations and log excerpt, fetched with up to three requests.
pub fn job_of(http: &dyn Http, repo: &str, job: &Value) -> Result<Job, String> {
    let conclusion = str_of(job, "conclusion").to_string();
    let mut out = Job {
        name: str_of(job, "name").to_string(),
        conclusion,
        failed_steps: Vec::new(),
        annotations: Vec::new(),
        annotations_capped: false,
        log: Vec::new(),
        image: None,
        seconds: crate::window::seconds_between(
            str_of(job, "started_at"),
            str_of(job, "completed_at"),
        ),
    };
    if !out.failed() {
        return Ok(out);
    }
    out.failed_steps = job
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|s| str_of(s, "conclusion") == "failure")
        .map(|s| str_of(s, "name").to_string())
        .collect();
    let id = job.get("id").and_then(Value::as_u64).unwrap_or(0);
    let notes = annotations(
        http,
        &format!("/repos/{repo}/check-runs/{id}/annotations?per_page=50"),
    )?;
    out.annotations_capped = notes.len() >= ANNOTATION_CAP;
    out.annotations = notes
        .iter()
        .filter(|n| {
            str_of(n, "annotation_level") == "failure" && !str_of(n, "path").starts_with(".github")
        })
        .map(|n| Annotation {
            path: str_of(n, "path").to_string(),
            title: str_of(n, "title").to_string(),
        })
        .collect();
    let log = with_retry(http, &format!("the log of job {id}"), || {
        http.get_log(repo, id)
    })?;
    if let Some(log) = log.body {
        out.log = log_excerpt(&log);
        out.image = crate::dataset::runner_image(&log);
    }
    Ok(out)
}

/// Runs of the named workflows, or of every workflow when none is named.
/// Listing per workflow spends no requests on the others.
fn runs(http: &dyn Http, opts: &Options, event: &str, branch: &str) -> Result<Vec<Value>, String> {
    let filter = if branch.is_empty() {
        format!("event={event}")
    } else {
        format!("event={event}&branch={branch}")
    };
    if opts.workflows.is_empty() {
        return runs_at(
            http,
            opts,
            &filter,
            &format!("/repos/{}/actions/runs", opts.repo),
        );
    }
    let mut all = Vec::new();
    for workflow in &opts.workflows {
        if workflow.is_empty()
            || !workflow
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        {
            return Err(format!("`{workflow}` isn't a workflow file name or id"));
        }
        let at = format!("/repos/{}/actions/workflows/{workflow}/runs", opts.repo);
        all.extend(runs_at(http, opts, &filter, &at)?);
    }
    Ok(all)
}

/// One listing query returns at most 1,000 runs, so the window is listed a
/// week at a time.
fn runs_at(http: &dyn Http, opts: &Options, filter: &str, at: &str) -> Result<Vec<Value>, String> {
    let mut all = Vec::new();
    let mut from = opts.since.to_string();
    loop {
        let to = add_days(&from, 6).ok_or_else(|| format!("`{from}` isn't a date"))?;
        let last = opts.until.is_some_and(|u| to.as_str() >= u);
        let created = match (last, opts.until) {
            (true, Some(until)) => format!("{from}..{until}"),
            _ => format!("{from}..{to}"),
        };
        for page in 1.. {
            let path = format!(
                "{at}?{filter}&status=completed&created={created}&per_page={PER_PAGE}&page={page}"
            );
            let body = get(http, &path)?;
            let batch = body
                .get("workflow_runs")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let total = body.get("total_count").and_then(Value::as_u64).unwrap_or(0) as usize;
            let done = batch.len() < PER_PAGE || page * PER_PAGE >= total;
            all.extend(batch.into_iter().filter(wanted));
            if done {
                break;
            }
        }
        if last || opts.until.is_none() && to.as_str() >= today().as_str() {
            break;
        }
        from = add_days(&to, 1).expect("a date plus one day");
    }
    Ok(all)
}

/// A run worth a row: not a first attempt that was skipped, which ran
/// nothing. A cancelled one is kept, without its jobs, so reruns and
/// cancellations can be counted.
fn wanted(run: &Value) -> bool {
    let first = run.get("run_attempt").and_then(Value::as_u64).unwrap_or(1) == 1;
    !(first && str_of(run, "conclusion") == "skipped")
}

/// The latest attempt of a run that was cancelled: it's recorded with no
/// jobs, which costs no request and gives replay nothing to judge.
fn cancelled_last(run: &Value, attempt: u32) -> bool {
    let last = run.get("run_attempt").and_then(Value::as_u64).unwrap_or(1) as u32;
    attempt == last && str_of(run, "conclusion") == "cancelled"
}

/// Today in UTC, from the system clock.
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    add_days("1970-01-01", (secs / 86_400) as i64).expect("a valid epoch date")
}

/// New rows for the runs in the window; `seen` holds (run, attempt) pairs
/// already recorded. On an API error the rows gathered so far come back
/// with it, so a partial fetch is never lost.
pub fn fetch(http: &dyn Http, opts: &Options, seen: &BTreeSet<(u64, u32)>) -> (Vec<Row>, Stop) {
    let mut rows = Vec::new();
    let stop = fetch_into(http, opts, seen, &mut |row| {
        rows.push(row);
        Ok(())
    });
    (rows, stop)
}

/// `fetch`, handing each row to `keep` as soon as it is read, so a fetch
/// that is killed has lost nothing it had finished.
pub fn fetch_into(
    http: &dyn Http,
    opts: &Options,
    seen: &BTreeSet<(u64, u32)>,
    keep: &mut dyn FnMut(Row) -> Result<(), String>,
) -> Stop {
    let mut kept = 0usize;
    let mut clone_checked = false;
    let mut seen = seen.clone();
    let mut lookups = Lookups::default();
    let events: Vec<&str> = if opts.events.is_empty() {
        EVENTS.to_vec()
    } else {
        opts.events.iter().map(String::as_str).collect()
    };
    let mut listed: Vec<(&str, Value)> = Vec::new();
    for event in events {
        if !KNOWN_EVENTS.contains(&event) {
            return Stop::Error(format!(
                "`{event}` isn't an event replay records; use {}",
                KNOWN_EVENTS.join(", ")
            ));
        }
        // Only the default branch's pushes and schedules: that's where a
        // merged change lands.
        let branch = if event == "push" || event == "schedule" {
            match lookups.branch(http, opts.repo) {
                Ok(Some(b)) if plain_ref(&b) => b,
                Ok(_) => {
                    return Stop::Error(format!(
                        "the repository has no default branch to read `{event}` runs from"
                    ))
                }
                Err(e) => return Stop::Error(e),
            }
        } else {
            String::new()
        };
        match runs(http, opts, event, &branch) {
            Ok(runs) => listed.extend(runs.into_iter().map(|r| (event, r))),
            Err(e) => return Stop::Error(e),
        }
    }
    // Newest first, across events: a fetch cut short by `--limit`, the time
    // or the budget has the recent runs, and the next one goes further back.
    listed.sort_by(|a, b| str_of(&b.1, "created_at").cmp(str_of(&a.1, "created_at")));
    let total = listed.len();
    for (at, (event, run)) in listed.into_iter().enumerate() {
        // A long fetch is silent otherwise, and a wait reads as a hang.
        if at > 0 && at % EVERY == 0 {
            eprintln!("fetch: {at} of {total} runs read, newest first");
        }
        let id = run.get("id").and_then(Value::as_u64).unwrap_or(0);
        let attempts = run.get("run_attempt").and_then(Value::as_u64).unwrap_or(1) as u32;
        for attempt in 1..=attempts {
            // A run can shift onto the next page while listing.
            if !seen.insert((id, attempt)) {
                continue;
            }
            if opts.limit.is_some_and(|l| kept >= l) {
                return Stop::Limit;
            }
            if !clone_checked {
                clone_checked = true;
                if let Err(e) = clone_is_of(opts, &run) {
                    return Stop::Error(e);
                }
            }
            let row = match row_of(http, opts, &run, event, attempt, &mut lookups) {
                Ok(row) => row,
                Err(e) => return Stop::Error(e),
            };
            if let Err(e) = keep(row) {
                return Stop::Error(e);
            }
            kept += 1;
        }
    }
    Stop::Complete
}

/// Every job of one attempt of a run, failed ones with what extraction reads.
pub fn jobs_of(http: &dyn Http, repo: &str, run_id: u64, attempt: u32) -> Result<Vec<Job>, String> {
    let body = get(
        http,
        &format!("/repos/{repo}/actions/runs/{run_id}/attempts/{attempt}/jobs?per_page={PER_PAGE}"),
    )?;
    body.get("jobs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|j| job_of(http, repo, j))
        .collect()
}

fn row_of(
    http: &dyn Http,
    opts: &Options,
    run: &Value,
    event: &str,
    attempt: u32,
    lookups: &mut Lookups,
) -> Result<Row, String> {
    let id = run.get("id").and_then(Value::as_u64).unwrap_or(0);
    let head_sha = str_of(run, "head_sha").to_string();
    let created_at = str_of(run, "created_at").to_string();
    let cancelled = cancelled_last(run, attempt);
    let jobs = if cancelled {
        Vec::new()
    } else {
        jobs_of(http, opts.repo, id, attempt)?
    };
    // A scheduled run's base is the last green one, which replay finds.
    let (pr, base_sha) = if event == "schedule" {
        (None, None)
    } else if event == "push" {
        push_pull_and_base(http, opts, &head_sha, lookups)?
    } else if event == "merge_group" {
        merge_queue_branch(str_of(run, "head_branch"))
            .map_or((None, None), |(n, sha)| (Some(n), Some(sha)))
    } else {
        let found = match lookups.pulls.get(&head_sha) {
            Some(found) => found.clone(),
            None => {
                let found = pull_for(http, opts.repo, run)?;
                lookups.pulls.insert(head_sha.clone(), found.clone());
                found
            }
        };
        let branch = match &found {
            Some((_, branch)) => Some(branch.clone()),
            None if opts.clone.is_none() => None,
            None => lookups.branch(http, opts.repo)?,
        };
        let base = branch
            .zip(opts.clone)
            .and_then(|(branch, clone)| base_at(clone, &branch, &created_at));
        (found.map(|(n, _)| n), base)
    };
    if let Some(clone) = opts.clone {
        let _ = git(
            clone,
            &["fetch", "-q", "origin", "--end-of-options", &head_sha],
        );
    }
    let conclusion = if cancelled {
        "cancelled"
    } else if jobs.iter().any(Job::failed) {
        "failure"
    } else {
        "success"
    };
    // Only the latest attempt's times are the run's own.
    let last = run.get("run_attempt").and_then(Value::as_u64).unwrap_or(1) as u32;
    let seconds = (attempt == last)
        .then(|| {
            crate::window::seconds_between(str_of(run, "run_started_at"), str_of(run, "updated_at"))
        })
        .flatten();
    Ok(Row {
        repo: opts.repo.to_string(),
        run_id: id,
        attempt,
        event: event.to_string(),
        workflow: str_of(run, "name").to_string(),
        pr,
        head_sha,
        base_sha,
        created_at,
        conclusion: conclusion.to_string(),
        seconds,
        jobs,
    })
}
