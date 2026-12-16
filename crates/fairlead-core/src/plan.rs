//! The plan, version 1: a public contract with its own JSON Schema. New
//! fields are additive, so readers accept fields they don't know and optional
//! fields are left out when empty; anything else bumps `version`. It lives in
//! core so replay and receipts can read plans without the planner.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{CiStage, TestClass};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Added,
    Modified,
    Deleted,
    Renamed,
}

impl Status {
    pub const ALL: [Status; 4] = [
        Status::Added,
        Status::Modified,
        Status::Deleted,
        Status::Renamed,
    ];

    /// The name config and the plan JSON use, such as `modified`.
    pub fn name(self) -> &'static str {
        match self {
            Status::Added => "added",
            Status::Modified => "modified",
            Status::Deleted => "deleted",
            Status::Renamed => "renamed",
        }
    }

    pub fn from_name(name: &str) -> Option<Status> {
        Status::ALL.into_iter().find(|s| s.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    pub path: String,
    pub status: Status,
    /// For a rename, the old path; it counts as changed too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    pub version: u32,
    /// Stable for the same config, tree, base and changes.
    pub plan_id: String,
    pub fairlead_version: String,
    /// `sha256:` of the merged config.
    pub config_digest: String,
    /// The git tree id of HEAD when the working tree is clean, else
    /// `worktree:` and a hash of every file's path and blob id.
    pub tree_hash: String,
    /// The commit changes were measured from, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// HEAD's commit when the working tree matches it, else `worktree`.
    pub head: String,
    /// Everything is selected.
    pub all: bool,
    pub changed: Vec<Change>,
    /// Changed paths `plan.ignore` matched that nothing references.
    pub ignored: Vec<String>,
    pub tests: Vec<TestSelection>,
    pub checks: Vec<CheckSelection>,
    /// What to run, in order: each an argv in a working directory.
    pub invocations: Vec<Invocation>,
    /// Changed files nothing reaches, and what the plan did about each.
    pub unreached: Vec<UnreachedFile>,
    pub warnings: Vec<Warning>,
    /// Selected tests and checks a `[[quarantine]]` entry holds on the
    /// machine that made the plan: not provable here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quarantined: Vec<Quarantined>,
    /// The CI stage the plan was cut down to, when one applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<CiStage>,
    /// Runners and checks the stage leaves for a later one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deferred: Vec<Deferred>,
    /// Runners and checks that name their files although the plan runs
    /// everything, because their whole suite waits for a later stage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<String>,
    /// At merge, the pull request that passed the ready stage's steps on
    /// this exact tree, and the steps skipped for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reused: Option<Reused>,
    /// `ci plan --shards N`: the same invocations split across N jobs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shards: Option<Shards>,
}

/// The plan's invocations split across `count` jobs, each running one list
/// by `ci run --shard K/N`. The runners in `split` have their test files
/// divided between the lists; every other invocation is in the first list
/// only, so a matrix runs each exactly once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Shards {
    pub count: u32,
    /// What balanced the lists.
    pub by: ShardWeight,
    /// The runners whose test files were divided, by id.
    pub split: Vec<String>,
    /// One per shard, in order: `ci run --shard 1/N` runs the first.
    pub lists: Vec<Shard>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ShardWeight {
    /// Seconds per test file from `--durations`.
    Durations,
    /// One per test file.
    Files,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Shard {
    /// The divided runners' test files this shard runs.
    pub files: Vec<String>,
    /// Their summed weight: seconds by durations, or the file count.
    pub weight: f64,
    pub invocations: Vec<Invocation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reused {
    pub pull_request: u64,
    pub steps: Vec<String>,
}

/// A runner or check whose `from` stage is later than the plan's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Deferred {
    pub id: String,
    pub kind: InvocationKind,
    pub from: CiStage,
    /// Test files or checks it would have run, so "deferred" and "reached
    /// nothing" read differently.
    pub selected: usize,
    /// Why it waits: a later `from`, or a whole suite whose `all_from` is
    /// later than this plan's stage.
    #[serde(default, skip_serializing_if = "DeferWhy::is_stage")]
    pub why: DeferWhy,
    /// For a whole suite: how many of `selected` the change reaches. At
    /// `plan.whole_share` or more of the suite, it waits whole, and CI or a
    /// `done --full` here runs it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reached: usize,
    /// How many of `reached` the change reaches through a `[[graph.edges]]`
    /// rule, so a share no import explains names its cause.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub by_rule: usize,
    /// For a whole suite: how many of `reached` the change edits, which run
    /// in this plan while the rest of the suite waits.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub kept: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DeferWhy {
    #[default]
    Stage,
    /// The step runs here, but not its whole suite.
    Whole,
}

impl DeferWhy {
    pub fn is_stage(&self) -> bool {
        *self == DeferWhy::Stage
    }
}

impl Deferred {
    /// One line saying what waits and what a person can do about it.
    pub fn advice(&self) -> String {
        let what = match self.kind {
            InvocationKind::Runner => format!("{} test file(s)", self.selected),
            InvocationKind::Check => "its run over every file it matches".to_string(),
        };
        match self.why {
            DeferWhy::Stage => format!(
                "{} waits for the {} stage ({} selected)",
                self.id, self.from, self.selected
            ),
            DeferWhy::Whole if self.reached == 0 => format!(
                "{}: the whole suite runs at the {} stage; this plan leaves out {what}, and `fairlead done --full` runs them here",
                self.id, self.from
            ),
            DeferWhy::Whole => format!(
                "{}: this change reaches {} of {} test files ({}%){}, `plan.whole_share` or more, so {} waits for the {} stage; `fairlead done` owes it to CI under its budget, and `fairlead done --full` runs it here",
                self.id,
                self.reached,
                self.selected,
                self.reached * 100 / self.selected.max(1),
                match self.by_rule {
                    0 => String::new(),
                    n => format!(", {n} through a `[[graph.edges]]` rule"),
                },
                match self.kept {
                    0 => "the whole suite".to_string(),
                    n => format!("the rest of the suite (the {n} it edits run here)"),
                },
                self.from
            ),
        }
    }
}

/// A selected test or check held here. It runs in an invocation of its
/// own, and a failure whose output matches `signature` is not provable here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Quarantined {
    /// The test file, or the check id, as the invocation names it.
    pub target: String,
    pub kind: InvocationKind,
    /// What made the entry hold here: the OS and each condition it names.
    pub here: Vec<String>,
    pub signature: String,
    pub reason: String,
    pub proved_in: String,
    pub until: String,
}

impl Plan {
    /// The entry holding an invocation, if one does.
    pub fn quarantine_of(&self, invocation: &Invocation) -> Option<&Quarantined> {
        let target = invocation.quarantined.as_deref()?;
        self.quarantined
            .iter()
            .find(|q| q.kind == invocation.kind && q.target == target)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TestSelection {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    pub class: TestClass,
    pub reason: Reason,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckSelection {
    pub id: String,
    pub reason: Reason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum InvocationKind {
    Runner,
    Check,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Invocation {
    /// The runner or check id.
    pub id: String,
    pub kind: InvocationKind,
    /// Repo-relative working directory.
    pub cwd: String,
    pub argv: Vec<String>,
    /// The test file or check id this invocation runs alone because a
    /// `[[quarantine]]` entry holds it here; see `quarantined`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quarantined: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UnreachedFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// What was selected for it: `module`, `all`, or `none` under `warn`.
    pub selected: String,
}

/// The first reason a test or check was selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Reason {
    /// A changed path matched `plan.run_all`.
    RunAll {
        path: String,
        /// The kind of change that triggered it, when the matching entry
        /// names kinds with `on`; absent for an entry that matches any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        change: Option<Status>,
    },
    /// The test file itself changed.
    Changed,
    /// The test depends on a changed file: the chain runs from that file
    /// to the test, one edge per step.
    Import { chain: Vec<String> },
    /// An owner rule's `covers` matched a changed path.
    Owner {
        rule: usize,
        covers: String,
        changed: String,
    },
    /// Canary tests run in every plan.
    Canary,
    /// A changed file nothing reaches widened to this test.
    Unreached { path: String, policy: String },
    /// A check's `paths` matched this many changed files.
    Paths { matched: usize },
    /// A check watches a module the change affects.
    Modules { modules: Vec<String> },
    /// A check with no `paths` or `modules` runs in every plan.
    Always,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Warning {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub message: String,
}

/// The JSON Schema for plan version 1, keys sorted so it prints the same
/// whichever `serde_json` features the build unified.
pub fn json_schema() -> serde_json::Value {
    sorted(serde_json::to_value(schemars::schema_for!(Plan)).expect("schema serializes"))
}

pub(crate) fn sorted(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let ordered: std::collections::BTreeMap<String, serde_json::Value> =
                map.into_iter().map(|(k, v)| (k, sorted(v))).collect();
            serde_json::Value::Object(ordered.into_iter().collect())
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(sorted).collect())
        }
        other => other,
    }
}
