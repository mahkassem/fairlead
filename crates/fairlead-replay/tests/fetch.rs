//! `replay fetch` against recorded API responses.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use fairlead_replay::fetch::{fetch, fetch_into, merge_queue_branch, Options, Stop};
use fairlead_replay::github::{Http, Reply};
use serde_json::{json, Value};

struct Recorded {
    responses: BTreeMap<String, Value>,
    /// Paths answered with this status instead.
    status: BTreeMap<String, u16>,
    /// Answers given once each, before the ones above, in order; a path of
    /// `log:<job id>` answers that job's log.
    once: Mutex<Vec<(String, Reply<Value>)>>,
    paused: Mutex<Vec<u64>>,
    /// Paths whose next request fails in transit, with curl's words.
    dropped: Mutex<Vec<(String, String)>>,
    logs: BTreeMap<u64, String>,
    asked: Mutex<Vec<String>>,
}

impl Http for Recorded {
    fn get_json(&self, path: &str) -> Result<Reply<Value>, String> {
        self.asked.lock().unwrap().push(path.to_string());
        let key = path.split('?').next().unwrap();
        let mut dropped = self.dropped.lock().unwrap();
        if let Some(i) = dropped.iter().position(|(p, _)| p == key) {
            return Err(dropped.remove(i).1);
        }
        drop(dropped);
        if let Some(reply) = self.take_once(key) {
            return Ok(reply);
        }
        // `<path>#<event>` answers a listing filtered to that event.
        if let Some(event) = path
            .split(['?', '&'])
            .find_map(|p| p.strip_prefix("event="))
        {
            if let Some(v) = self.responses.get(&format!("{key}#{event}")) {
                return Ok(Reply::new(200, v.clone()));
            }
        }
        if let Some(status) = self.status.get(key) {
            return Ok(Reply::new(*status, Value::Null));
        }
        Ok(self
            .responses
            .get(key)
            .map_or(Reply::new(404, Value::Null), |v| Reply::new(200, v.clone())))
    }

    fn get_log(&self, _repo: &str, job_id: u64) -> Result<Reply<Option<String>>, String> {
        self.asked.lock().unwrap().push(format!("log:{job_id}"));
        if let Some(reply) = self.take_once(&format!("log:{job_id}")) {
            return Ok(Reply {
                body: reply.body.as_str().map(str::to_string),
                status: reply.status,
                message: reply.message,
                retry_after: reply.retry_after,
                remaining: reply.remaining,
                reset: reply.reset,
            });
        }
        Ok(match self.logs.get(&job_id) {
            Some(log) => Reply::new(200, Some(log.clone())),
            None => Reply::new(404, None),
        })
    }

    fn pause(&self, seconds: u64) {
        self.paused.lock().unwrap().push(seconds);
    }
}

impl Recorded {
    fn take_once(&self, key: &str) -> Option<Reply<Value>> {
        let mut once = self.once.lock().unwrap();
        let i = once.iter().position(|(p, _)| p == key)?;
        Some(once.remove(i).1)
    }

    fn answer_once(&self, key: &str, reply: Reply<Value>) {
        self.once.lock().unwrap().push((key.to_string(), reply));
    }
}

fn api() -> Recorded {
    let mut responses = BTreeMap::new();
    let runs = |event: &str| {
        if event == "pull_request" {
            json!({ "total_count": 1, "workflow_runs": [
                { "id": 11, "name": "ci", "head_sha": "aaa", "head_branch": "feature", "run_attempt": 2, "created_at": "2026-09-20T10:00:00Z" }
            ]})
        } else {
            json!({ "total_count": 1, "workflow_runs": [
                { "id": 12, "name": "ci", "head_sha": "bbb", "head_branch": "gh-readonly-queue/main/pr-42-cafe1234", "run_attempt": 1, "created_at": "2026-09-21T10:00:00Z" }
            ]})
        }
    };
    responses.insert("/repos/o/r/actions/runs".into(), runs("pull_request"));
    responses.insert("/repos/o/r/actions/runs/11/attempts/1/jobs".into(), json!({ "jobs": [
        { "id": 101, "name": "test", "conclusion": "failure", "steps": [{ "name": "Run tests", "conclusion": "failure" }, { "name": "Setup", "conclusion": "success" }] },
        { "id": 102, "name": "lint", "conclusion": "success", "steps": [] }
    ]}));
    responses.insert(
        "/repos/o/r/actions/runs/11/attempts/2/jobs".into(),
        json!({ "jobs": [
            { "id": 103, "name": "test", "conclusion": "success", "steps": [] }
        ]}),
    );
    responses.insert(
        "/repos/o/r/actions/runs/12/attempts/1/jobs".into(),
        json!({ "jobs": [
            { "id": 104, "name": "test", "conclusion": "success", "steps": [] }
        ]}),
    );
    responses.insert("/repos/o/r/check-runs/101/annotations".into(), json!([
        { "path": "test/a.test.ts", "title": "a > works", "annotation_level": "failure" },
        { "path": ".github", "title": "Process completed with exit code 1.", "annotation_level": "failure" },
        { "path": "src/b.ts", "title": "unused", "annotation_level": "warning" }
    ]));
    responses.insert(
        "/repos/o/r/commits/aaa/pulls".into(),
        json!([{ "number": 7, "base": { "ref": "main" } }]),
    );
    let mut logs = BTreeMap::new();
    logs.insert(
        101,
        "setup\n FAIL  test/a.test.ts > a > works\nError: nope\n  at x\n  at y\ndone\n".to_string(),
    );
    Recorded {
        responses,
        status: BTreeMap::new(),
        once: Mutex::new(Vec::new()),
        paused: Mutex::new(Vec::new()),
        dropped: Mutex::new(Vec::new()),
        logs,
        asked: Mutex::new(Vec::new()),
    }
}

#[test]
fn every_attempt_is_a_row_with_its_failures_pull_request_and_base() {
    let http = api();
    let opts = opts(None);
    let (rows, stop) = fetch(&http, &opts, &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    // The runs listing ignores the event filter in this recording, so the
    // pull request run is listed under both events but recorded once.
    let mut keys: Vec<(u64, u32)> = rows.iter().map(|r| (r.run_id, r.attempt)).collect();
    let listed = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), listed, "{keys:?}");
    let first = rows
        .iter()
        .find(|r| r.run_id == 11 && r.attempt == 1)
        .unwrap();
    assert_eq!(first.conclusion, "failure");
    assert_eq!(first.pr, Some(7));
    let test = first.jobs.iter().find(|j| j.name == "test").unwrap();
    assert_eq!(test.failed_steps, ["Run tests"]);
    assert_eq!(test.annotations.len(), 1, "failure level only, no .github");
    assert_eq!(test.annotations[0].path, "test/a.test.ts");
    assert_eq!(
        test.log,
        [" FAIL  test/a.test.ts > a > works", "Error: nope", "  at x"]
    );
    let retry = rows
        .iter()
        .find(|r| r.run_id == 11 && r.attempt == 2)
        .unwrap();
    assert_eq!(retry.conclusion, "success");
}

#[test]
fn rows_already_recorded_are_skipped_before_their_jobs_are_fetched() {
    let http = api();
    let opts = opts(None);
    let seen: BTreeSet<(u64, u32)> = [(11, 1), (11, 2)].into_iter().collect();
    let (rows, _) = fetch(&http, &opts, &seen);
    assert!(rows.iter().all(|r| r.run_id != 11));
    assert!(http
        .asked
        .lock()
        .unwrap()
        .iter()
        .all(|p| !p.contains("/runs/11/attempts")));
}

#[test]
fn a_merge_queue_branch_names_its_pull_request_and_base() {
    assert_eq!(
        merge_queue_branch("gh-readonly-queue/main/pr-42-cafe1234"),
        Some((42, "cafe1234".into()))
    );
    assert_eq!(
        merge_queue_branch("gh-readonly-queue/release/v2/pr-7-abc"),
        Some((7, "abc".into()))
    );
    assert_eq!(merge_queue_branch("feature/x"), None);
}

fn opts(limit: Option<usize>) -> Options<'static> {
    Options {
        repo: "o/r",
        since: "2026-09-01",
        clone: None,
        limit,
        workflows: Vec::new(),
        until: Some("2026-09-30"),
        events: Vec::new(),
    }
}

#[test]
fn a_purged_check_run_reads_as_no_annotations() {
    let mut http = api();
    http.status
        .insert("/repos/o/r/check-runs/101/annotations".into(), 404);
    let (rows, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    let first = rows
        .iter()
        .find(|r| r.run_id == 11 && r.attempt == 1)
        .unwrap();
    let test = first.jobs.iter().find(|j| j.name == "test").unwrap();
    assert!(test.annotations.is_empty());
    assert_eq!(test.log.len(), 3, "the log is still read");
}

#[test]
fn a_rate_limit_stops_the_fetch_before_writing_a_row_without_its_pull_request() {
    let mut http = api();
    http.status
        .insert("/repos/o/r/commits/aaa/pulls".into(), 403);
    let (rows, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert!(matches!(stop, Stop::Error(e) if e.contains("403")));
    assert!(rows
        .iter()
        .all(|r| r.pr.is_some() || r.event == "merge_group"));
}

#[test]
fn a_limit_stops_after_that_many_attempts() {
    let (rows, stop) = fetch(&api(), &opts(Some(1)), &BTreeSet::new());
    assert_eq!(stop, Stop::Limit);
    assert_eq!(rows.len(), 1);
}

#[test]
fn the_window_is_listed_a_week_at_a_time() {
    let http = api();
    let _ = fetch(&http, &opts(None), &BTreeSet::new());
    let asked = http.asked.lock().unwrap();
    let ranges: BTreeSet<&str> = asked
        .iter()
        .filter(|p| p.contains("event=pull_request"))
        .filter_map(|p| p.split("created=").nth(1))
        .map(|rest| rest.split('&').next().unwrap())
        .collect();
    let expected: BTreeSet<&str> = [
        "2026-09-01..2026-09-07",
        "2026-09-08..2026-09-14",
        "2026-09-15..2026-09-21",
        "2026-09-22..2026-09-28",
        "2026-09-29..2026-09-30",
    ]
    .into_iter()
    .collect();
    assert_eq!(ranges, expected);
}

#[test]
fn only_named_workflows_are_recorded_and_a_cancelled_run_without_its_jobs() {
    let mut http = api();
    http.responses.insert(
        "/repos/o/r/actions/workflows/ci.yml/runs".into(),
        json!({ "total_count": 2, "workflow_runs": [
            { "id": 11, "name": "ci", "head_sha": "aaa", "head_branch": "feature", "run_attempt": 2, "created_at": "2026-09-20T10:00:00Z", "conclusion": "success" },
            { "id": 31, "name": "ci", "head_sha": "ccc", "head_branch": "feature", "run_attempt": 1, "created_at": "2026-09-20T11:00:00Z", "conclusion": "cancelled",
              "run_started_at": "2026-09-20T11:00:00Z", "updated_at": "2026-09-20T11:01:30Z" },
            { "id": 41, "name": "ci", "head_sha": "ddd", "head_branch": "feature", "run_attempt": 1, "created_at": "2026-09-20T12:00:00Z", "conclusion": "skipped" }
        ]}),
    );
    let mut o = opts(None);
    o.workflows = vec!["ci.yml".into()];
    let (rows, stop) = fetch(&http, &o, &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    let ids: BTreeSet<u64> = rows.iter().map(|r| r.run_id).collect();
    assert_eq!(ids, [11, 31].into_iter().collect());
    let cancelled = rows.iter().find(|r| r.run_id == 31).unwrap();
    assert!(cancelled.cancelled() && cancelled.jobs.is_empty());
    assert_eq!(cancelled.seconds, Some(90));
    let asked = http.asked.lock().unwrap();
    assert!(
        asked.iter().all(|p| !p.contains("/runs/31/attempts")),
        "a cancelled run's jobs aren't fetched"
    );
    assert!(
        asked
            .iter()
            .all(|p| !p.starts_with("/repos/o/r/actions/runs?")),
        "the repository-wide listing isn't used"
    );
    drop(asked);
    o.workflows = vec!["../x".into()];
    assert!(matches!(
        fetch(&http, &o, &BTreeSet::new()).1,
        Stop::Error(_)
    ));
}

#[test]
fn a_fork_pull_request_is_found_by_its_head_branch() {
    let mut http = api();
    http.responses.insert(
        "/repos/o/r/actions/runs".into(),
        json!({ "total_count": 1, "workflow_runs": [
            { "id": 41, "name": "ci", "head_sha": "fff", "head_branch": "fix-thing", "run_attempt": 1,
              "created_at": "2026-09-20T10:00:00Z", "conclusion": "success", "pull_requests": [],
              "head_repository": { "owner": { "login": "someone" } } }
        ]}),
    );
    http.responses.insert(
        "/repos/o/r/actions/runs/41/attempts/1/jobs".into(),
        json!({ "jobs": [{ "id": 401, "name": "test", "conclusion": "success", "steps": [] }] }),
    );
    http.responses.insert(
        "/repos/o/r/pulls".into(),
        json!([
            { "number": 10, "base": { "ref": "main" }, "head": { "sha": "fff" }, "created_at": "2026-09-21T00:00:00Z" },
            { "number": 8, "base": { "ref": "main" }, "head": { "sha": "older" }, "created_at": "2026-09-01T00:00:00Z" },
            { "number": 9, "base": { "ref": "release" }, "head": { "sha": "fff" }, "created_at": "2026-09-19T00:00:00Z" }
        ]),
    );
    let (rows, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    assert_eq!(
        rows.iter().find(|r| r.run_id == 41).unwrap().pr,
        Some(9),
        "not #10, opened after the run on a reused branch name"
    );
    let asked = http.asked.lock().unwrap();
    assert!(asked
        .iter()
        .any(|p| p.contains("/pulls?head=someone:fix-thing")));
}

fn limited() -> Reply<Value> {
    Reply {
        message: "You have exceeded a secondary rate limit. Please wait a few minutes.".into(),
        ..Reply::new(403, Value::Null)
    }
}

#[test]
fn a_secondary_rate_limit_is_waited_out_and_retried() {
    let http = api();
    http.answer_once("/repos/o/r/check-runs/101/annotations", limited());
    let (rows, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    assert_eq!(*http.paused.lock().unwrap(), [60]);
    let first = rows
        .iter()
        .find(|r| r.run_id == 11 && r.attempt == 1)
        .unwrap();
    assert_eq!(
        first.jobs[0].annotations.len(),
        1,
        "the retry's answer is used"
    );
}

#[test]
fn a_limit_that_persists_stops_after_three_waits_and_a_plain_refusal_at_once() {
    let http = api();
    for _ in 0..4 {
        http.answer_once("/repos/o/r/commits/aaa/pulls", limited());
    }
    let (_, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert!(matches!(stop, Stop::Error(e) if e.contains("403")));
    assert_eq!(*http.paused.lock().unwrap(), [60, 120, 180]);
    let mut plain = api();
    plain
        .status
        .insert("/repos/o/r/commits/aaa/pulls".into(), 403);
    let (_, stop) = fetch(&plain, &opts(None), &BTreeSet::new());
    assert!(matches!(stop, Stop::Error(_)));
    assert!(
        plain.paused.lock().unwrap().is_empty(),
        "no message, no wait"
    );
}

#[test]
fn a_server_error_is_retried_briefly_and_one_that_persists_stops_the_fetch() {
    let http = api();
    http.answer_once("/repos/o/r/commits/aaa/pulls", Reply::new(500, Value::Null));
    let (_, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    assert_eq!(*http.paused.lock().unwrap(), [5]);
    let http = api();
    for _ in 0..4 {
        http.answer_once("/repos/o/r/commits/aaa/pulls", Reply::new(502, Value::Null));
    }
    let (_, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert!(matches!(stop, Stop::Error(e) if e.contains("502")));
    assert_eq!(*http.paused.lock().unwrap(), [5, 10, 15]);
}

#[test]
fn each_lookup_is_one_request() {
    let http = api();
    let _ = fetch(&http, &opts(None), &BTreeSet::new());
    let asked = http.asked.lock().unwrap();
    let annotations = asked
        .iter()
        .filter(|p| p.contains("/check-runs/101/annotations"))
        .count();
    let pulls = asked
        .iter()
        .filter(|p| p.contains("/commits/aaa/pulls"))
        .count();
    assert_eq!((annotations, pulls), (1, 1), "{asked:?}");
}

#[test]
fn a_rate_limited_log_is_waited_for_not_recorded_empty() {
    let http = api();
    http.answer_once("log:101", limited());
    let (rows, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    let first = rows
        .iter()
        .find(|r| r.run_id == 11 && r.attempt == 1)
        .unwrap();
    assert_eq!(first.jobs[0].log.len(), 3, "the retry's log is kept");
    assert_eq!(*http.paused.lock().unwrap(), [60]);
    let refused = api();
    refused.answer_once("log:101", Reply::new(403, Value::Null));
    let (rows, stop) = fetch(&refused, &opts(None), &BTreeSet::new());
    assert!(matches!(stop, Stop::Error(e) if e.contains("log of job 101")));
    assert!(
        rows.iter().all(|r| !(r.run_id == 11 && r.attempt == 1)),
        "no row without its log"
    );
}

#[test]
fn retry_after_is_honoured_and_an_exhausted_budget_stops_at_once() {
    let http = api();
    http.answer_once(
        "/repos/o/r/commits/aaa/pulls",
        Reply {
            retry_after: Some(7),
            ..limited()
        },
    );
    let (_, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    assert_eq!(*http.paused.lock().unwrap(), [7]);
    let spent = api();
    spent.answer_once(
        "/repos/o/r/commits/aaa/pulls",
        Reply {
            remaining: Some(0),
            message: "API rate limit exceeded for installation".into(),
            ..Reply::new(403, Value::Null)
        },
    );
    let (_, stop) = fetch(&spent, &opts(None), &BTreeSet::new());
    assert!(matches!(stop, Stop::Error(e) if e.contains("API rate limit exceeded")));
    assert!(spent.paused.lock().unwrap().is_empty());
}

#[test]
fn a_push_on_the_default_branch_is_a_row_with_the_pull_request_that_merged_it() {
    let mut http = api();
    http.responses
        .insert("/repos/o/r".into(), json!({ "default_branch": "main" }));
    http.responses.insert(
        "/repos/o/r/actions/runs#push".into(),
        json!({ "total_count": 1, "workflow_runs": [
            { "id": 21, "name": "ci", "head_sha": "ccc", "head_branch": "main", "run_attempt": 1, "created_at": "2026-09-22T10:00:00Z" }
        ]}),
    );
    http.responses.insert(
        "/repos/o/r/actions/runs/21/attempts/1/jobs".into(),
        json!({ "jobs": [{ "id": 105, "name": "test", "conclusion": "success", "steps": [] }] }),
    );
    http.responses.insert(
        "/repos/o/r/commits/ccc/pulls".into(),
        json!([
            { "number": 9, "merge_commit_sha": "other", "base": { "ref": "main" } },
            { "number": 8, "merge_commit_sha": "ccc", "base": { "ref": "main" } }
        ]),
    );
    let opts = Options {
        events: vec!["push".into()],
        ..opts(None)
    };
    let (rows, stop) = fetch(&http, &opts, &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    let pushed: Vec<_> = rows.iter().filter(|r| r.event == "push").collect();
    assert_eq!(pushed.len(), 1, "{rows:?}");
    assert_eq!((pushed[0].run_id, pushed[0].pr), (21, Some(8)));
    assert_eq!(
        pushed[0].base_sha, None,
        "without a clone the replay finds the parent"
    );
    let asked = http.asked.lock().unwrap();
    assert!(
        asked.iter().any(|p| p.contains("event=push&branch=main")),
        "{asked:?}"
    );
    assert!(
        !asked.iter().any(|p| p.contains("event=pull_request")),
        "only the events asked for"
    );
}

#[test]
fn a_scheduled_run_on_the_default_branch_is_a_row_with_no_pull_request_or_base() {
    let mut http = api();
    http.responses
        .insert("/repos/o/r".into(), json!({ "default_branch": "main" }));
    http.responses.insert(
        "/repos/o/r/actions/runs#schedule".into(),
        json!({ "total_count": 1, "workflow_runs": [
            { "id": 31, "name": "nightly", "head_sha": "ddd", "head_branch": "main", "run_attempt": 1, "created_at": "2026-09-22T02:00:00Z" }
        ]}),
    );
    http.responses.insert(
        "/repos/o/r/actions/runs/31/attempts/1/jobs".into(),
        json!({ "jobs": [{ "id": 106, "name": "test", "conclusion": "success", "steps": [] }] }),
    );
    let opts = Options {
        events: vec!["schedule".into()],
        ..opts(None)
    };
    let (rows, stop) = fetch(&http, &opts, &BTreeSet::new());
    assert_eq!(stop, Stop::Complete);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].event, "schedule");
    assert_eq!((rows[0].pr, rows[0].base_sha.as_deref()), (None, None));
    let asked = http.asked.lock().unwrap();
    assert!(
        asked
            .iter()
            .any(|p| p.contains("event=schedule&branch=main")),
        "{asked:?}"
    );
    assert!(
        !asked.iter().any(|p| p.contains("/pulls")),
        "replay finds the base from the last green run: {asked:?}"
    );
}

#[test]
fn an_event_replay_does_not_record_stops_the_fetch() {
    let http = api();
    let opts = Options {
        events: vec!["workflow_dispatch".into()],
        ..opts(None)
    };
    let (rows, stop) = fetch(&http, &opts, &BTreeSet::new());
    assert!(rows.is_empty());
    assert!(matches!(stop, Stop::Error(e) if e.contains("`workflow_dispatch`")));
}

#[test]
fn a_token_that_cannot_read_annotations_records_the_runs_without_them() {
    let mut http = api();
    http.status
        .insert("/repos/o/r/check-runs/101/annotations".into(), 403);
    let (rows, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert_eq!(stop, Stop::Complete, "a missing checks scope isn't a stop");
    let first = rows
        .iter()
        .find(|r| r.run_id == 11 && r.attempt == 1)
        .unwrap();
    assert!(first.jobs[0].annotations.is_empty());
    assert!(
        !first.jobs[0].log.is_empty(),
        "the job's log is still fetched"
    );
    assert!(
        http.paused.lock().unwrap().is_empty(),
        "no wait for a refusal"
    );
}

#[test]
fn a_transfer_that_fails_is_retried_and_one_curl_never_ran_is_not() {
    let http = api();
    let jobs = "/repos/o/r/actions/runs/11/attempts/1/jobs";
    let timed_out = "curl https://api.github.com: curl: (28) Operation timed out";
    http.dropped
        .lock()
        .unwrap()
        .push((jobs.into(), timed_out.into()));
    let (rows, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert_eq!((rows.len(), stop), (2, Stop::Complete));
    assert_eq!(*http.paused.lock().unwrap(), [5]);
    let absent = api();
    absent
        .dropped
        .lock()
        .unwrap()
        .push((jobs.into(), "couldn't run curl: not found".into()));
    let (rows, stop) = fetch(&absent, &opts(None), &BTreeSet::new());
    assert!(rows.is_empty());
    assert!(matches!(stop, Stop::Error(e) if e.contains("couldn't run curl")));
    assert!(absent.paused.lock().unwrap().is_empty());
}

#[test]
fn an_exhausted_budget_says_when_it_refills_and_that_the_rows_are_kept() {
    let http = api();
    http.answer_once(
        "/repos/o/r/actions/runs/11/attempts/2/jobs",
        Reply {
            remaining: Some(0),
            // Five past two in the afternoon, UTC.
            reset: Some(1_790_085_900),
            message: "API rate limit exceeded for installation".into(),
            ..Reply::new(403, Value::Null)
        },
    );
    let (rows, stop) = fetch(&http, &opts(None), &BTreeSet::new());
    assert_eq!(rows.len(), 1, "the row read before the refusal comes back");
    let Stop::Error(e) = stop else {
        panic!("the fetch stops")
    };
    assert!(
        e.contains("hourly budget is spent, and refills at 14:05 UTC"),
        "{e}"
    );
    assert!(e.contains("the same command continues from them"), "{e}");
}

#[test]
fn each_row_is_handed_over_before_the_next_is_asked_for() {
    let http = api();
    let mut asked_at = Vec::new();
    let stop = fetch_into(&http, &opts(None), &BTreeSet::new(), &mut |row| {
        asked_at.push((row.run_id, row.attempt, http.asked.lock().unwrap().len()));
        Ok(())
    });
    assert_eq!(stop, Stop::Complete);
    assert_eq!(asked_at.len(), 2);
    assert!(asked_at[0].2 < asked_at[1].2, "{asked_at:?}");
    let full = api();
    let mut kept = 0;
    let stop = fetch_into(&full, &opts(None), &BTreeSet::new(), &mut |_| {
        kept += 1;
        Err("the disk is full".into())
    });
    assert_eq!((kept, stop), (1, Stop::Error("the disk is full".into())));
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

/// A folder of its own under the system's, removed when the test is done.
struct Folder(std::path::PathBuf);

impl Folder {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn clone_with_remote(name: &str, url: Option<&str>) -> Folder {
    let dir = std::env::temp_dir().join(format!("fairlead-fetch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    if let Some(url) = url {
        git(&dir, &["remote", "add", "origin", url]);
    }
    Folder(dir)
}

/// The remotes are on a port that refuses at once, so looking for the run's
/// head never leaves the machine.
#[test]
fn a_clone_of_another_repository_is_refused_before_a_row_is_read() {
    for url in [
        Some("https://x-access-token:secret@localhost:1/o/another.git"),
        None,
    ] {
        let clone = clone_with_remote("other", url);
        let http = api();
        let options = Options {
            clone: Some(clone.path()),
            ..opts(None)
        };
        let (rows, stop) = fetch(&http, &options, &BTreeSet::new());
        assert!(rows.is_empty());
        let Stop::Error(e) = stop else {
            panic!("the fetch stops")
        };
        assert!(e.contains("isn't a checkout of o/r"), "{e}");
        assert!(e.contains("it doesn't hold aaa, the head of run 11"), "{e}");
        assert!(!e.contains("secret"), "{e}");
        match url {
            Some(_) => assert!(e.contains("https://localhost:1/o/another.git"), "{e}"),
            None => assert!(e.contains("it has no remote"), "{e}"),
        }
        let asked = http.asked.lock().unwrap();
        assert!(asked.iter().all(|p| !p.contains("/jobs")), "{asked:?}");
    }
}

#[test]
fn a_clone_whose_remote_names_the_repository_is_read_in_any_spelling() {
    for url in [
        "https://github.com/O/R.git",
        "git@github.com:o/r.git",
        "https://github.com/o/r/",
        "ssh://git@github.com/o/r",
    ] {
        let clone = clone_with_remote("named", Some(url));
        let options = Options {
            clone: Some(clone.path()),
            ..opts(None)
        };
        let (rows, stop) = fetch(&api(), &options, &BTreeSet::new());
        assert_eq!((rows.len(), stop), (2, Stop::Complete), "{url}");
    }
    // `o/r` must end the path: `o/rr` and `oo/r` are other repositories.
    for url in ["https://localhost:1/oo/r.git", "https://localhost:1/o/rr"] {
        let clone = clone_with_remote("alike", Some(url));
        let options = Options {
            clone: Some(clone.path()),
            ..opts(None)
        };
        let (_, stop) = fetch(&api(), &options, &BTreeSet::new());
        assert!(matches!(stop, Stop::Error(_)), "{url}");
    }
}

#[test]
fn a_mirror_that_holds_the_run_head_is_read_whatever_its_remote_is_called() {
    let clone = clone_with_remote("mirror", Some("https://git.example.com/mirrors/thing.git"));
    let identity = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
    let commit = [
        &identity[..],
        &["commit", "-q", "--allow-empty", "-m", "one"],
    ]
    .concat();
    git(clone.path(), &commit);
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(clone.path())
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let head = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let mut http = api();
    http.responses.insert(
        "/repos/o/r/actions/runs".into(),
        json!({ "total_count": 1, "workflow_runs": [
            { "id": 11, "name": "ci", "head_sha": head, "head_branch": "feature", "run_attempt": 1, "created_at": "2026-09-20T10:00:00Z" }
        ]}),
    );
    let options = Options {
        clone: Some(clone.path()),
        ..opts(None)
    };
    let (rows, stop) = fetch(&http, &options, &BTreeSet::new());
    assert_eq!((rows.len(), stop), (1, Stop::Complete));
}

/// Run 11 and, five days later, run 13, listed oldest first as no week's
/// listing promises otherwise.
fn two_dates() -> Recorded {
    let mut http = api();
    http.responses.insert(
        "/repos/o/r/actions/runs".into(),
        json!({ "total_count": 2, "workflow_runs": [
            { "id": 11, "name": "ci", "head_sha": "aaa", "head_branch": "feature", "run_attempt": 1, "created_at": "2026-09-20T10:00:00Z" },
            { "id": 13, "name": "ci", "head_sha": "ccc", "head_branch": "other", "run_attempt": 1, "created_at": "2026-09-25T10:00:00Z" }
        ]}),
    );
    http.responses.insert(
        "/repos/o/r/actions/runs/13/attempts/1/jobs".into(),
        json!({ "jobs": [{ "id": 105, "name": "test", "conclusion": "success", "steps": [] }] }),
    );
    http.responses.insert(
        "/repos/o/r/commits/ccc/pulls".into(),
        json!([{ "number": 9, "base": { "ref": "main" } }]),
    );
    http
}

#[test]
fn a_capped_fetch_takes_the_newest_runs_first_and_the_next_goes_further_back() {
    let only_prs = |limit| Options {
        events: vec!["pull_request".into()],
        ..opts(Some(limit))
    };
    let (first, stop) = fetch(&two_dates(), &only_prs(1), &BTreeSet::new());
    assert_eq!(stop, Stop::Limit);
    assert_eq!(first.iter().map(|r| r.run_id).collect::<Vec<_>>(), [13]);
    let seen: BTreeSet<(u64, u32)> = first.iter().map(|r| (r.run_id, r.attempt)).collect();
    let (next, _) = fetch(&two_dates(), &only_prs(1), &seen);
    assert_eq!(next.iter().map(|r| r.run_id).collect::<Vec<_>>(), [11]);
}
