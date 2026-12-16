# Test plan

`fairlead plan` works out which tests and checks the changes since a base commit can affect, and says why each one is in. It gates on recall: a plan must include every test the change can break. Selecting fewer tests is the goal, never the rule.

```sh
fairlead plan                      # changes since the merge base with `[pr] base` or the default branch
fairlead plan --base main --json   # the plan as JSON (schema below)
fairlead plan --files src/a.ts     # plan for these files or directories, no git needed
fairlead test --explain test/a.test.ts   # why a test or check is in, or isn't
fairlead plan --head HEAD~3        # a past commit's plan, without checking it out
fairlead test bench                # which Bun test mode is fastest on these tests
```

## What changed

The working tree is always the head: in CI that's the checked-out commit. The base is the merge base of `--base` (default: `origin/HEAD`, then `origin/main`, `origin/master`, `main`, `master`) and `HEAD`. If there's no merge base, as in a shallow clone, the plan fails with exit code 2 rather than planning nothing; fetch more history (`fetch-depth: 0`) or pass `--files`.

*Since 0.18.0:* without `--base`, a project with [`[pr] base`](pr.md) plans from its merge base with that branch, its remote-tracking ref (`origin/develop`) when fetched, else the local branch, before the default branch: a branch cut from `develop` doesn't count `develop`'s own commits as its change. This is what `plan`, `done`, `next`, `receipt`, `brief` and the Stop hook compare with, so the commits a branch already holds count as much as the edits not yet committed, and untracked files count too. With none of those branches, as in a repository whose only branch is `trunk` with no remote, the plan says so in one line on stderr and covers what changed since HEAD, where it used to stop.

## Planning a past commit

*Since 0.13.0:* `fairlead plan --head REV` plans the changes of commit `REV` without checking it out, so a loop over history needs no script ([#225](https://github.com/mahkassem/fairlead/issues/225)). `--json` and `--out` work with it, and `fairlead test --head REV --explain FILE` explains that plan.

```sh
for c in $(git rev-list --first-parent -10 origin/main); do
  fairlead plan --head "$c" --json > "plan-$c.json"
done
```

- **What it compares.** Without `--base`, the head is measured from its merge base with the default branch (as `plan` finds it), or from its first parent when the head is already on that branch, as each commit of a loop over the default branch is. A root commit has no parent, so it needs `--base`. With `--base`, its merge base with `REV`. Both revisions are read in your checkout, so `--base HEAD~4` means your `HEAD`, not the head's.
- **Where it plans.** Fairlead adds a detached worktree of `REV` under the system temp directory (`git worktree add --detach`), scans it with the `fairlead.toml` committed at `REV`, and removes it afterwards, on an error too. The plan's paths are repository-relative as always, never the temporary directory's. Your working tree, dirty or not, plays no part. Git hooks don't run in that worktree, so a `post-checkout` hook installs nothing there.
- **Interrupted.** A run stopped by Ctrl-C leaves its worktree behind, named `fairlead-head-<pid>-…`. The next `plan --head` in the repository removes every such worktree whose process is gone (on Windows, once it is an hour old), then runs `git worktree prune`; `git worktree remove --force <path>` removes one at once.
- **Fast.** The parse cache is keyed by each file's content, so the temporary worktree reads and adds to your checkout's cache instead of starting cold, and an old commit's files don't push out the current ones. After its first commit, a loop over history parses only the files each commit changed; adding and removing the worktree is a git checkout, which grows with the repository's size.
- **Submodules and Git LFS.** Submodules aren't checked out in the temporary worktree, so their files aren't in the graph; a changed submodule is one changed path, as `git diff` names it, which is what `plan` sees in a checkout without `git submodule update`. Git LFS files are left as pointer files (`GIT_LFS_SKIP_SMUDGE=1`), so nothing is downloaded; they keep their paths, which is all the plan reads of a binary file.
- **Not with** `--files`, which names its own changes, or in a [workspace](workspace.md) folder or with `--repo`: run it inside the one repository. `ci plan --head` is different: it checks that the head is the checked-out commit.

## How a plan is built

1. **Changed paths.** `git diff --name-status --find-renames` from the base to the working tree, plus untracked files. A rename counts both paths; its old path counts as deleted. *Since 0.15.2:* an untracked folder holding a `CACHEDIR.TAG` file with the signature the [Cache Directory Tagging spec](https://bford.info/cachedir/) defines is a tool's cache: its files never join the changed paths, the graph or the tree hash `fairlead done` records, so a build tool writing into one doesn't make a pass stale.
2. **Run everything.** A changed path matching `plan.run_all` selects every test and check. *Since 0.13.0:* an entry can name the kinds of change that run everything, so a new file there goes through the graph: see [Run everything by kind of change](#run-everything-by-kind-of-change). The defaults are lockfiles, root manifests, tsconfig files, test-runner and task-runner config, and CI workflows. With `plan.lockfile = "scope"` (opt-in for now), a root `pnpm-lock.yaml` is the exception when it can be read: see [Lockfile changes](#lockfile-changes). *Since 0.8.0:* a change that only moves dependency versions, an edit to Fairlead's own config and a workflow that runs only by hand or on a schedule are exceptions too: see [Changes that don't run everything](#changes-that-dont-run-everything).
3. **Ignored paths.** A changed path matching `plan.ignore` still selects every test it reaches through the files that depend on it. When it reaches none, it's listed under `ignored` and selects nothing, where it would otherwise fall to `tests.unreached`. That holds for source files too, imported or not: a unit test's fake, or a dev tool's code, reaches no end-to-end spec. A changed test file is never ignored. So a layer that plans a different kind of test (say `--env e2e`) can list the unit tests, their fakes and dev tools here. The defaults are root Markdown, the changesets tool's folder (`.changeset/**`), `docs/**`, READMEs, changelogs and licences.
4. **Deleted files.** A deleted file goes back into the graph as a phantom, joined to every import that now fails but would resolve to it, every path literal that names it, and its package, so whatever depended on it still counts.
5. **Package manifests.** A changed `<package>/package.json` counts as every file in that package changing.
6. **The walk.** From every changed file to everything that depends on it, over [import graph](graph.md) edges. A file with a non-literal dynamic import, a local import that doesn't resolve, or a tsconfig that couldn't be applied depends on every file in its module; at the root, on every file. That takes in a file that isn't source too, and `test --explain` says so for such a hop, with the two ways to keep build output out: `.gitignore`, or a `CACHEDIR.TAG` in its folder.
7. **Tests** (below), **unreached files**, then **checks** and the **invocations** that run them.


## Run everything by kind of change

*Since 0.13.0:* a `plan.run_all` entry is a glob, which runs everything whatever kind of change reaches a matching path, or a table that names the kinds:

```toml
[plan]
run_all = [
  "ci/**",
  { paths = "migrations/**", on = ["modified", "deleted", "renamed"] },
]
```

`paths` is a glob or a list of globs, and `on` lists some of `added`, `modified`, `deleted` and `renamed`. Only a change of a listed kind runs everything; any other change to a matching path goes through the graph like any other file. Above, editing, deleting or renaming a migration that has already run runs everything, while a new migration selects only the tests that depend on it, through an import or a [`graph.edges`](graph.md#edges-the-imports-dont-show) rule such as `{ from = "test/db/**", to = ["migrations/**"] }`. Without such a rule the new file reaches no test and falls to `tests.unreached`.

- A rename is `renamed`, and it matches on its old path or its new one, so moving a file into or out of `migrations/` both count. It isn't also `added` at the new path or `deleted` at the old one.
- A copy counts as `added`, as it always has.
- `fairlead plan --files` doesn't ask git, so each path it is given is `modified`, or `deleted` when it's missing.
- Entries are tried in order and the first that matches decides, so a plain glob earlier in the list runs everything for every kind.
- The reason names the kind that triggered the entry: `run_all (modified): migrations/0001_users.sql` in `fairlead plan` and `--explain`, `"change": "modified"` beside `path` in the plan JSON, and ``a `plan.run_all` path changed (modified)`` in the CI report. A plain glob's reason is unchanged.
- Kind-limited entries merge like any other: they append to the defaults, a pack may set them, and `{ replace = [...] }` takes a mix of both forms.
- `fairlead config check` rejects a kind it doesn't know, an empty or missing `on`, and an empty `paths`, and `fairlead plan` refuses such a config.

## Lockfile changes

With `plan.lockfile = "scope"`, a changed root `pnpm-lock.yaml` (lockfile versions 6 to 9) is compared with the base's. Each workspace package whose own entry changed, or that depends, in the base or the head lockfile, on a package whose entry changed, counts as if its `package.json` changed: every file in it starts the walk, and checks and owner rules watching that manifest see it. A package nested inside an affected one is affected too, since Node resolution walks up.

It still selects everything when:

- `plan.lockfile = "all"`, the default until the [benchmarks](benchmarks.md) have more evidence;
- there's no base (as with `--files`);
- pnpm hoists packages into a shared `node_modules` (`node-linker=hoisted`, `shamefully-hoist` or a `public-hoist-pattern` in `.npmrc` or `pnpm-workspace.yaml`);
- the root package's dependencies changed, since every package sees them;
- an affected entry isn't a workspace package in the head tree;
- anything outside `importers`, `packages`, `snapshots` and `catalogs` changed, such as `overrides`, `patchedDependencies` or `settings`;
- or the lockfile doesn't parse, has no importers (a single-project lockfile), or names a package it doesn't list.

A lockfile change that reaches no package selects nothing and says so in a `lockfile-scoped-to-nothing` warning.

Other lockfiles (`package-lock.json`, `yarn.lock`, `bun.lockb`) always select everything, and so does a `bun.lock` change that's more than versions moving (below).

## Changes that don't run everything

*Since 0.8.0:* three kinds of change match `plan.run_all` or reach no test, yet can't change what a test does. Each says what it did in a warning, so `fairlead plan` and `--explain` aren't silent about it.

**Dependency versions moving** (`version-bump-scoped`). A root or workspace `package.json`, or the root `bun.lock`, whose change only moves versions selects the files that import the moved packages, and the tests that reach those, instead of everything. Only moving versions means the parsed JSON differs only in the version strings of `dependencies`, `devDependencies`, `peerDependencies` and `optionalDependencies` entries, and in the package's own `version`; for `bun.lock`, only in package entries' resolved versions, integrity and dependency versions, and in each workspace's dependency versions. A package that depends on a moved one, by name in the base or the head `bun.lock`, counts as moved too, since it loads the new version. The import graph keeps every bare import from outside the repository, whether it resolved into `node_modules` or the package isn't installed, so an import names the package even without an install. A test's chain starts at `package.json (left-pad)`. A package nothing imports, such as a command-line devDependency, selects nothing, and a package's own `version` alone selects nothing either.

It still selects what it did before (everything for the root files, the whole package for a workspace manifest) when:

- the change does more than move versions: a script, `workspaces`, `overrides`, a package added or removed, a version that becomes a `workspace:`, `file:`, `npm:` or git specifier, and anything that doesn't parse;
- there's no base text (as with `--files`), the file was added, deleted or renamed, or there's no `bun.lock` at the head (npm, yarn and pnpm projects);
- a moved package, or one depending on it, is how a `[[tests.runners]]` command runs, by its name or a command it installs (`version-bump-runs-everything`);
- a file matching `plan.run_all`, such as `vitest.config.ts`, imports one (`version-bump-runs-everything`);
- or one is named in text where no import shows it: a file matching `plan.run_all` (other than a `package.json` or a lockfile) or the `scripts` of the root or a changed `package.json` holds its name, or a command it installs, as a whole word, bounded by quotes, `/`, whitespace, a shell or list separator or either end. That catches a `preset: 'ts-jest'`, a plugin list, `"types": ["vitest/globals"]` and a CLI a script runs; the warning names the file. A devDependency named only in the manifest and the lockfile still selects nothing.

**Fairlead's own config** (`fairlead-config`). `fairlead.toml`, `fairlead.yaml` or a layer such as `fairlead.ci.toml`, at the root, selects nothing by itself: the plan is made with the new config. It used to fall to `tests.unreached`, since no test imports it. A config file you list in `plan.run_all` still selects everything. *Since 0.15.2:* nor does it reach tests through a file that reads it by name, such as a script holding the string `../fairlead.toml`: the config changes what Fairlead plans, not what that file does, and the warning says so. A `[[checks]]` entry whose `paths` match the config file still runs.

**A workflow run only by hand or on a schedule** (`workflow-dispatch-only`). A `.github/workflows/*.yml` or `*.yaml` file whose only triggers are `workflow_dispatch` and `schedule` can't change a pull request's or a push's run, so it selects nothing by itself. The `on:` key is read at the head and at the base (a deleted file only at the base, an added one only at the head). If either side has any other trigger, `workflow_call` and `workflow_run` included, or doesn't parse, or the base text is missing, it selects everything as before.

Checks and owner rules whose `paths` match one of these files still see it change.

## Modules

A module is a unit a plan can widen to: each workspace package (`modules.discover = ["workspaces"]`), and each directory a `modules.define` pattern matches, named by its `{name}`. A file belongs to the deepest module above it; a file in none is at the root.

## Tests and classes

Test files are those matching `tests.match` and not `tests.exclude`. When runners are configured, each test must match exactly one `[[tests.runners]]`; `fairlead config check` lists any that match none or two, and a plan refuses to run with them. A test's class is set by the first `[[tests.classes]]` rule that matches, `unit` by default.

| Class | Selected when |
| --- | --- |
| `unit` | it changed, it depends on a changed file, or an owner rule claims it |
| `own` | it changed, or an owner rule claims it |
| `demand` | it changed (never under `run_all`) |
| `canary` | every plan |

An owner rule selects tests that don't import what they test. A changed path matching one of its `covers` selects the tests its `match` names, with any `{name}` the change captured filled in, so a change under `services/api/src/` picks `services/api/test/` and not every service's tests:

```toml
[[tests.owners]]
match = "services/{name}/test/integration/**"
covers = ["services/{name}/src/**"]
```

A path an owner rule covers still selects everything when it matches `plan.run_all`, unless the rule sets `overrides_run_all = true`. Then it selects that rule's tests, plus whatever depends on it. That fits a fixture project's runner config, which `**/vitest.config.*` matches but only one suite's tests load:

```toml
[[tests.owners]]
match = "test/{suite}/**"
covers = ["test/{suite}/**/fixtures/**", "test/{suite}/vitest.config.*"]
overrides_run_all = true
```

Don't set it for a file something outside the rule's tests reads, such as a config another package's config imports or a script names with `--config`. When the rule claims no test for the path, it runs everything as before.

## Whole suites at a later stage

*Since 0.15.0:* a slow suite, such as end-to-end, browser or a full API suite, doesn't have to run whole on every pull request. A runner or check with `all_from` names the earliest [CI stage](ci.md#stages) at which its whole suite runs; before it, the step runs only what the change reaches:

```toml
[[tests.runners]]
id = "e2e"
match = ["e2e/**"]
command = ["npx", "playwright", "test", "{files}"]
all_from = "full"   # the whole suite runs on the schedule, or by hand
```

At an earlier stage, and in a local `fairlead plan` or `fairlead done`, which count as `ready`:

- **A change that reaches some of the suite** runs those specs by name, even when a `plan.run_all` path makes the rest of the plan run everything. A lockfile bump plus an edit to `src/cart.ts` runs every unit test and the specs that import the cart, not the whole end-to-end suite.
- **A change that reaches none of it**, such as a lockfile bump alone, runs none of it.
- **A change that reaches `plan.whole_share` (0.5) or more of the suite** waits whole too, since naming most of a suite costs what running it does. The plan says how much it reaches. *Since 0.19.0:* `fairlead done` runs what fits [its budget](done.md#the-budget) and owes the rest to CI; with no budget it asks for a run here with `--full` before merging (below). *Since 0.22.0:* only a step that sets `all_from` itself waits whole this way (one that waits only because of [the phase](#the-projects-phase) runs what the change reaches, however much), and the test files the change edits still run, by name, unless they alone are `plan.whole_share` or more of the suite or the runner's command takes no `{files}`.

What waits is listed in the plan's `deferred` with `"why": "whole"`, the stage, how many test files it leaves out, and `reached` when the change reaches most of it. *Since 0.15.2:* `by_rule` counts the reached files whose chain from the change takes a `[[graph.edges]]` hop, and the line names it, since no import explains such a share. `fairlead test --explain` on one of those specs says it's reached but waits with its suite, prints the chain with the `[[graph.edges]] rule` hop, and the same line; before, it said the spec wasn't selected because no changed file was among its dependencies. `fairlead plan`, `ci plan`, the CI report and the brief each print one line for it:

```text
e2e: the whole suite runs at the full stage; this plan leaves out 41 test file(s), and `fairlead done --full` runs them here
e2e: this change reaches 31 of 44 test files (70%), 12 through a `[[graph.edges]]` rule, `plan.whole_share` or more, so the whole suite waits for the full stage; `fairlead done` owes it to CI under its budget, and `fairlead done --full` runs it here
e2e: this change reaches 31 of 44 test files (70%), `plan.whole_share` or more, so the rest of the suite (the 2 it edits run here) waits for the full stage; `fairlead done` owes it to CI under its budget, and `fairlead done --full` runs it here
```

*Since 0.22.0:* the entry's `kept` counts the edited files that run, and `fairlead ci settle` counts only the rest as waiting.

`fairlead plan --full` and `fairlead done --full` plan every whole suite as before. At the full stage (a scheduled or manual run, or a pull request carrying `stages.full_label`) everything runs, and `fairlead ci workflow --write` adds a schedule to the workflow once any step waits for it: `stages.nightly`, weekdays at 19:17 UTC unless you set another cron line. `fairlead doctor` says when nothing scheduled runs `fairlead ci plan`.

The trade-off: a change the import graph can't follow, such as a dependency bump that breaks the browser suite, merges without that suite having run, and the scheduled run finds it within a day. [Replay](replay.md) measures how often that happens on your history. A plan made when a graph provider failed runs every suite whole, since there's nothing to narrow by.

### The project's phase

`phase` says where the project is in its life, so a team doesn't set `all_from` on every step:

| `phase` | Steps with no `all_from` | `fairlead done` when a change reaches most of a waiting suite |
| --- | --- | --- |
| `early`: nothing is deployed | every whole suite waits for the full stage; a pull request runs what the change reaches | passes; the scheduled run proves it |
| `testing`: testers use it, nothing is live | every whole suite waits for the full stage; a pull request runs what the change reaches | passes the steps it ran, records `deferred`, and `done --check` stays false until a `done --full` passes on the same tree, since testers use the deployed build |
| `live`, or not set | run as each step says | as for `testing` |

*Since 0.19.0:* the table's last column is the gate with no budget (`done.budget_seconds = 0`). Under [the budget](done.md#the-budget), which is the default, no suite holds the gate in any phase, and the phase only says when a debt is due: by the nightly run in `early`, before merge otherwise. With no budget, in `testing`, a deferred suite holds the gate until `fairlead done --full` passes on the tree; when nobody outside the team uses a deployed build, `early` is the phase to set. *Since 0.15.2:* `done`, `done --check`, `next` and the Stop hook say so whenever a suite holds the gate: which suite waits, the phase that holds it, what the change reaches of it (and how many through a `[[graph.edges]]` rule), and the ways forward, naming the scheduled workflow that runs the full stage when one exists:

```text
done: passed, 5 steps; not finished: e2e waits: `phase = "testing"` holds a change that reaches most of a waiting suite (120 of 120 test files, 120 through a `[[graph.edges]]` rule) until `fairlead done --full` passes on this tree, because testers use the deployed build. Run `fairlead done --full` here, or, if nobody outside the team uses a deployed build, set `phase = "early"` and let the scheduled run (nightly.yml) prove it.
```

A step's own `all_from` wins over the phase: `all_from = "ready"` keeps a fast unit suite whole on every pull request in an early project. *Since 0.22.0:* the phase alone never makes a suite wait whole, so a change that reaches most of a fast unit suite runs those tests rather than none, and only a step with its own `all_from` reaches the table's last column. Set `all_from = "full"` on a slow suite to keep it waiting whole. The brief prints the phase and what it asks of the change, and `fairlead doctor` reads the workflows for a deploy to people (a `production` environment, `helm upgrade`, `kubectl apply` and the like) and says when it disagrees with `phase`. It never changes the config.

## Unreached files

A changed file that isn't a test and has no test anywhere among the files depending on it is *unreached* (a deleted test file and a package manifest aren't, since there's nothing left to run for one and the other already stands for its package): something the graph can't see uses it, like a setup file named only in a runner config. It's always listed under `unreached` with a warning, so you can write the owner rule that covers it. Unless one already claims a test for it, `tests.unreached` decides what it selects. An owner rule whose `match` names no test file in this config, as can happen when a layer replaces `tests.match`, doesn't count as covering the path, and `config check` warns about it:

| `tests.unreached` | Selects |
| --- | --- |
| `module` (default) | its module's tests; everything when it's at the root or its module has no tests |
| `all` | everything |
| `warn` | nothing |

## Checks

A `[[checks]]` entry is selected when its `paths` match a changed file (deleted files included, since removing a file can break a typecheck), when its `modules` include one the change reaches, or in every plan when it names neither. `{files}` in its command expands to the changed files its `paths` match, deleted ones left out; with `files = "matched"`, or under `run_all`, to every file they match.

## Invocations

The plan lists what to run as `invocations`, each an argv and a working directory. `{files}` expands to one argument per file.

- A runner with `invoke = "once"` gets one invocation with every selected test.
- A runner with `invoke = "per-module"` gets one per module holding selected tests, in `cwd` with `{module}` (the module's root) and `{module.id}` (its name) filled in, with files relative to that directory.
- Under `run_all` or a widening to everything, `{files}` expands to nothing, so each runner runs its whole suite, per module for per-module runners. *Since 0.7.1:* a runner with `all_command` runs that instead of `command`, for a tool that, given no files, finds more tests than the runner's `match` claims ([Configuration](config.md)). *Since 0.12.0:* a runner whose working directory holds another runner's tests names its own instead, since the tool would load the others too, as `bun test` loads Playwright specs; a runner with `all_command` still runs that ([#210](https://github.com/mahkassem/fairlead/issues/210)).
- Each selected check follows the runners.
- A test or check a `[[quarantine]]` entry holds on this machine runs alone, after the rest (below).

## Tests that lie on one platform

*Since 0.7.0:* some tests fail on one machine whatever the change. A test that splits a file on `\n` fails on a Windows checkout with `core.autocrlf=true`, since every line keeps its `\r`. A test that runs a process in `new URL(..., import.meta.url).pathname` fails with `ENOENT` on Windows, where that path is `/C:/...`, and wherever the checkout's path has a space, which it spells `%20`. Each one looks like a regression until someone diagnoses it by hand, and the next agent on that machine starts cold and pays the same again. A `[[quarantine]]` entry records the diagnosis once:

```toml
[[quarantine]]
path = "test/headings.test.ts"       # a test file, or `check = "<id>"` for a [[checks]] entry
when = ["autocrlf"]                  # conditions detected here, all of which must hold
signature = "has no heading"         # a regex over the failure's output
reason = "it splits docs/decisions.md on LF only, so a CRLF checkout keeps a CR on every heading"
proved_in = "CI on Linux"
until = "2026-12-31"

[[quarantine]]
path = "test/tracked-files.test.ts"
os = "windows"                       # windows, macos or linux
signature = "spawnSync git ENOENT"
reason = "it runs git in a file URL's pathname, which is /C:/... on Windows"
proved_in = "CI on Linux"
until = "2026-12-31"
```

An entry holds where its `os` matches and every condition in `when` is detected, and only until its `until` date. The conditions are detected, never declared: `autocrlf` when git's `core.autocrlf` is true for the repository, and `space-in-path` when the repository's path has a space in it. An entry needs an `os`, a `when` or both, so it can't hold everywhere. Elsewhere it does nothing, so the same plan on Linux runs the test as usual.

Where an entry holds:

- `fairlead plan` lists the test or check under *not provable here*, with what made the entry hold, its evidence, where it is proved instead and its date. The plan JSON lists it in `quarantined`, and the invocation that runs it carries its name in `quarantined`.
- It still runs, alone, so its failure can be read by itself. Its runner's other tests run together without it, and are named one by one even in a plan that runs everything. *Since 0.7.1:* in a plan that runs everything, a runner with `exclude_arg` keeps its whole run (its `all_command`, or `command` with no files) and adds the fragment once per held test file, relative to the invocation's working directory, so the tool still finds the rest. A runner without it names its other tests, which drops any the tool would find that `match` doesn't claim and can make a long command line, so the plan warns `quarantine-narrowed-everything`. A runner whose command has no `{files}` can't run one test alone, so the plan warns `quarantine-not-separable` and the test runs with the rest.
- `fairlead done` and `fairlead ci run` don't count a failure whose output matches `signature`. They report it as not provable here, so the agent can say so in the pull request instead of diagnosing it again or skipping it quietly. A failure with any other output is real, and counts. An entry excuses one failure: when the held file's output names more than one failed test, read the way replay reads that runner (Vitest, Jest, bun, pytest, PHPUnit, Pest or `go test`), the run counts. A runner whose output Fairlead can't read is judged by `signature` alone.
- The machine that runs a plan checks the entry again: a plan made where an entry holds excuses nothing on a machine where its OS or conditions don't hold.
- After `until`, the entry stops holding. The plan warns `quarantine-expired`, and a failure counts again.

`fairlead test --explain` says the same for one test, or why an entry doesn't hold here. `fairlead config check` names the conditions it detects on the machine and whether each entry holds, and `fairlead doctor` names the conditions.

`[[replay.quarantine]]` is a different tool: it keeps a test that flakes in named CI jobs out of replay's recall ([Replay](replay.md#quarantine)).

## Reasons

Every test and check carries the reason that put it in first: `run-all`, `changed`, `import` with the chain from the change to the test, `owner`, `canary`, `unreached`, and for checks `paths`, `modules` or `always`. `fairlead test --explain` prints the chain for a selected test, and for one that isn't selected, why not. *Since 0.9.0:* each hop that isn't a plain import names its kind, such as `(type import)`, `(path literal)` or `(coverage)`, and a hop the walk adds conservatively says why it's there:

```
$ fairlead test --explain test/pricing.test.ts
test/pricing.test.ts is selected (unit):
src/a.ts
  -> src/api.ts  (unresolved import `./gen/missing`, so it depends on its whole module)
  -> src/types.ts  (type import)
  -> test/pricing.test.ts  (type import)
```

The other conservative hops read `a dynamic import with no literal path` or `its tsconfig couldn't be applied`, and a workspace import that resolved to no file names the specifier and the package it's kept as a dependency on. `graph why` names each edge's kind the same way.

## Measuring Bun's test modes

*Since 0.14.0:* `fairlead test bench` times the three ways Bun 1.4.4 runs a suite on the repository's own tests and recommends one, with its numbers ([#237](https://github.com/mahkassem/fairlead/issues/237)). Which is fastest depends on the suite, so it's measured rather than assumed.

```sh
fairlead test bench                # the first runner whose command is `bun test`
fairlead test bench --runner unit  # another one
fairlead test bench --runs 3       # each mode three times (default 2)
fairlead test bench --json         # the result as JSON
```

It runs the runner's command with its test files (every class but `demand`, as when everything runs) in each mode, with a JUnit report so each file's result is read:

| Mode | Where it loses |
|---|---|
| `bun test` | one file after another; the slowest on every suite measured |
| `bun test --parallel` | one process per file: slower than serial on a suite of many small files (8.5 s against 3.1 s on one) |
| `bun test --parallel --no-isolate` | fastest on every suite measured (3.1 s serial to 2.6 s, 88 s to 38.5 s), but files that share a worker see each other's leftovers |

Each mode runs twice, or `--runs N` times. A file that fails in one run and passes in another is reported as order-dependent, with the runs it failed in; every repository measured turned up at least one when it moved to `--parallel`. A file that fails in every run is broken, not order-dependent, and doesn't count against a mode. The recommendation is the fastest mode by mean time that no order-dependent file failed in and whose runs all wrote their report, with the faster modes it passed over and why. The configured mode stays when it ran clean and is within 0.25 s or 10% of the fastest, since two runs on a busy machine differ by more than that. A flaky test looks the same as an order-dependent one here; run the bench again, or with more runs, to tell them apart.

When a check's command runs `tsc`, the bench also times it against `bun check` with the same `-p` and `-b`, and reports both times and whether each passed. It recommends nothing there: `bun check` went from 62.7 s to 1.8 s against a cold `tsc -b` on one monorepo, while on another repository the measure was 35 to 52 s against 1.4 s for an incremental `tsc`, so it wins mainly on a cold CI checkout. `bun check` follows TypeScript 7, so a difference in pass or fail is worth reading before switching.

Below Bun 1.4.4 (from `bun --version`), there's no `--parallel` or `bun check`: the bench runs nothing and recommends nothing. A runner that runs per module isn't measured.

The last result goes to `.fairlead/test-bench.json`. [`doctor --score`](score.md) reads it, [`insights --suggest`](insights.md) offers the recommended command with the times, and `fairlead migrate` points a runner still on plain `bun test` here. Timings belong to the machine they ran on: commit the file if CI should score it, or run the bench in CI.

## Plan JSON, version 1

`fairlead plan --json` prints the plan; `--out PATH` also writes it. Write it outside the working tree, or ignore it in git, or the next plan counts it as a change. The shape is a public contract with a version field: new fields are additive, so a reader must accept fields it doesn't know, and optional fields are left out when empty; anything else bumps the version. The schema is committed as [`plan-v1.schema.json`](plan-v1.schema.json) and printed by `fairlead plan --schema`.

- `plan_id`: stable for the same Fairlead version, config, tree, base and changes.
- `config_digest`: `sha256:` of the merged config.
- `tree_hash`: `HEAD`'s git tree id when the working tree is clean, else `worktree:` and a hash of every file's path and blob id.
- `head`: `HEAD`'s commit when the working tree is clean, else `worktree`.
- `base`, `all`, `changed`, `ignored`, `tests`, `checks`, `invocations`, `unreached` and `warnings` as described above.
- `quarantined`: the selected tests and checks a `[[quarantine]]` entry holds on the machine that made the plan, left out when there are none. Each has its `target` (the test file or check id), `kind`, what made it hold (`here`), `signature`, `reason`, `proved_in` and `until`.
