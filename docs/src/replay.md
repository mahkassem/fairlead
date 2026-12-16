# Replay

Replay is how Fairlead proves a plan's recall: it takes real CI failures from a repository's history, plans each failing commit again, and counts every failing test file or check the plan would have left out. It runs in two phases, so the report can always be reproduced from committed data.

```sh
fairlead replay fetch --repo owner/name --since 2026-07-01 --workflow ci.yml --data bench/data/owner_name.jsonl --clone ../name
fairlead replay run --data bench/data/owner_name.jsonl --clone ../name --config bench/owner_name.toml --fetch-missing
```

## `replay fetch`

Lists every completed `pull_request` and `merge_group` run since `--since`, a week at a time since one listing returns at most 1,000 runs, and records one row per run attempt, passing or failing, so a job that failed and then passed on a re-run shows up as flaky. `--workflow FILE` (repeatable; a workflow's file name, such as `ci.yml`, or its id) lists only those workflows' runs, so other workflows cost no requests, and a first attempt that was skipped is left out: it ran nothing, and each recorded attempt costs an API request. *Since 0.18.0:* a run that was cancelled is recorded as a row with `"conclusion": "cancelled"` and no jobs, which costs no request, and each run and job carries `seconds` from its timestamps, so [`insights --speed`](insights.md#speed) can count reruns, cancellations and CI time. Rows fetched before have neither, and read as before. It needs `curl` and a token in `GITHUB_TOKEN` or `GH_TOKEN`; *since 0.21.1,* with neither set it uses the one `gh auth token` prints, a refusal with no token at all says that none was sent (GitHub answers 404 for a private repository asked about without one), and every 25 runs it prints how far it is. In GitHub Actions the workflow's own token can read other public repositories' runs and logs. A workflow that sets `permissions:` grants `contents: read`, `actions: read`, `pull-requests: read` (the pull request each run belongs to) and `checks: read` (annotations). Without `checks: read`, the fetch warns once and records runs without annotations; without the others it stops at the first refusal, keeping the rows so far.

`--event push` also records the default branch's completed push runs. Once pull requests run only the planned tests, a pull request run can't show a miss, since only the plan ran; the evidence is on the default branch, which usually still runs everything after a merge. A test that fails there and that the merged change's plan left out got past the plan: an escape.

*Since 0.9.0:* `--event schedule` records the default branch's completed scheduled runs, for a project whose pushes run the plan too and whose full suite runs on a schedule (a stage-`full` nightly, say). There, an escape is a test the nightly caught that no push's plan reached. See [Scheduled runs](#scheduled-runs).

- **Failed jobs keep the extractor's input,** not its output: failure-level annotations (GitHub's `.github` exit-code note left out) and the log lines around each `FAIL`, `●` or bun `(fail)`, with the bun file header each failure sits under, each PHPUnit failure or Pest `FAILED` line with the stack frames after it and each `⨯` line under a `FAIL` header, under `go test -v` the lines a failed test logged before its `--- FAIL`, and Surefire's `<<< ERROR!` lines and closing lists, the Gradle task header each `FAILED` line sits under, Gradle's failed-task lines and Kotlin and Java compile errors. Logs expire after 90 days; the dataset keeps enough to re-extract with a better extractor later.
- **Each row records its pull request and base.** For a pull request run, the pull request comes from the run, the commit's associated pulls, or, for a fork, the pulls whose head is the fork's branch; the base is the base branch's first-parent commit when the run started, or the default branch's when no pull request is found. For a merge queue run, both come from the queue branch's name (`gh-readonly-queue/<base>/pr-<N>-<sha>`). For a push, the pull request is the one the commit's associated pulls say merged it (the first one when none does, none for a direct commit), and the base is the pushed commit's first parent, the branch before the merge; without `--clone` it's left for `replay run` to read. A scheduled run records neither: its base is the last green scheduled run, which `replay run` finds among the rows.
- **With `--clone`,** each run's head commit is fetched into the clone, so it's there when `replay run` needs it. Each row's base commit is read from the clone too, so *since 0.21.2* a clone of some other repository is refused before a row is read: a remote of it has to name `--repo` (in any spelling of the URL), or it has to hold the first listed run's head, as a mirror does. Before that, such a fetch recorded bases from the wrong history and said nothing.
- **Rows already in the dataset are skipped** before any of their jobs are fetched, so a weekly fetch is incremental. `--limit N` stops after N new attempts. *Since 0.22.0:* runs are recorded newest first, across every event asked for, so a fetch cut short by `--limit`, a job's time limit or the API budget holds the most recent runs, and the next fetch skips them and goes further back. Before, it went oldest first and a capped weekly fetch never reached the runs of the last weeks. The progress line reads `fetch: 25 of 2522 runs read, newest first`.
- **GitHub's secondary rate limit,** which refuses bursts with a 403 or 429 however much of the hourly budget is left, is waited out, for API calls and log downloads alike: up to three retries, after the `Retry-After` GitHub sends or one, two and three minutes. Each wait prints a line. A 500, 502, 503 or 504 is GitHub failing for a moment and is retried too, after 5, 10 and 15 seconds. An exhausted hourly budget (`X-RateLimit-Remaining: 0`), any other refusal, or a server error that persists stops the fetch with GitHub's message; the rows fetched so far are kept. *Since 0.21.2:* a transfer that fails in transit (curl's timeout, a dropped connection) is retried the same way, where it used to stop the fetch, and a spent hourly budget says when it refills (`refills at 14:05 UTC`).
- **The last line says how it ended:** `fetch complete`, `fetch partial` (the limit was reached; run it again to continue), or `fetch stopped` with the API's error and exit code 2. The rows gathered so far are written in every case, and a report from a partial dataset shouldn't be read as the whole window. *Since 0.21.2:* each row is written as soon as it's read, not when the fetch ends, so one that is interrupted or killed by a job's time limit has kept what it finished; part of a row left by a kill is dropped on the next read and fetched again. In a scheduled workflow, save the dataset in a step that runs `if: always()`, so a fetch that ran out of time or budget still moves the next one forward.
- **The token never reaches curl's arguments,** only its standard input, and a redirect to log storage is followed without it.

The dataset is JSON lines, appended and never rewritten.

## `replay run`

With `--fetch-missing`, the recorded heads and bases the clone lacks are fetched first. *Since 0.21.2:* a clone that holds none of the recorded heads, after that fetch, stops the replay with exit code 2 and the repository the dataset was recorded for: it is a checkout of another repository, and a report from it would be every run unavailable. `--json-out PATH` writes the JSON report as well as printing the text one. While it works it prints progress on stderr, as plain lines a CI log keeps: every 25 planned runs and at least once a minute (`412 of 806 runs planned · 93 failures judged · 3 misses · 10 min, about 10 min left`), and a line for any run that takes over 10 seconds to plan and judge. `--quiet` turns that off; the report on stdout and in `--json-out` is the same either way. For each failed row in the window, replay checks out the head commit into a worktree beside the clone (created once and reused, so the [parse cache](graph.md) carries over), plans the change from the merge base of the recorded base (or, for a row without one, the clone's default branch as it stood when the run started) and the head, and classes every failure the row names:

| Outcome | Meaning |
| --- | --- |
| hit | the test file or check is in the plan, or the plan selects everything |
| miss | it isn't, and nothing below explains it; recall is hits over hits and misses |
| deferred | *Since 0.22.0:* it isn't, because its runner waits for a later stage: by its `from`, or by its `all_from` when the plan selects everything or reaches most of the suite. That stage owes it, so recall leaves it out, no owner rule is suggested for it, and the report names each waiting runner and how many failures it accounts for. Before 0.22.0 these were misses |
| flaky | another attempt of the same run passed the same job, or, *Since 0.18.0:* the job's failure is a timeout with no assertion failing; decided before hit, so a flaky failure never raises recall |
| unconfirmed | a later run of the same change passed the job: the same head again, or the same patch rebased onto a newer base (equal `git patch-id`) |
| unattributed | the job failed, but no test file or check could be named from its annotations or log |
| unavailable | the head commit, or the history to its merge base, isn't in the clone |
| error | the planner refused the commit, such as a test file no runner matches |
| unwatched | no `[[replay.failures]]` or `[[replay.checks]]` entry names the job; listed by job name so a gap in the config can't raise recall |
| quarantined | a `[[replay.quarantine]]` entry declares the test flaky in this job (below) |
| environment | the job failed alike across unrelated pull requests once its runner image changed (below) |
| inherited | the failure came with the base branch: the base's own push run failed the test in the job, or three or more unrelated pull requests on the same base did (below) |
| recurring | the test failed in the job across three or more unrelated pull requests on different bases, none of them touching it (below) |
| ignored | `replay.ignore` names the job, such as one that only aggregates others, or it failed only in steps `replay.ignore_steps` names, such as an install |

Recall is hits over hits and misses. Strict recall also counts unconfirmed failures as misses. A run where most failures are deferred is one whose plans wait for the nightly run by design (`all_from`, or the early phase): what matters there is whether that run catches them, which the `schedule (full runs)` line shows when scheduled runs are recorded.

Failing test files come from annotations and from the log, through the extractors named in `[[replay.failures]]`: `vitest`, `jest`, `bun`, `phpunit` and `pest` (since 0.10, each reads both formats: PHPUnit's own, and Collision's, which Pest, Laravel's `php artisan test` and PHPUnit under Collision's printer print; a `FAILED` line cut to the terminal's width takes its class from the `FAIL` header the test was listed under), `go` (`go test`, plain or `-v`, and gotestsum), `pytest` (its `FAILED` and `ERROR` summary lines, `-v` and xdist output, and modules that failed to import), `maven` and `gradle` (since 0.7.0, below), or `regex` with a pattern that has a named `file` group (and optionally `project` and `title`). PHPUnit and Pest name a failing test by its class, so the test file is the stack frame or `at` path whose file name is the class's, and otherwise the class name as a path: an error thrown in the code under test doesn't pass for the test file. A path on the runner, such as `/home/runner/work/app/app/tests/Unit/FooTest.php`, is matched by its longest tail that is a file in the repository. `go test` names a failed test's file without its directory, so it's printed under the package's import path, `/example.com/app/cart/cart_test.go`, and matched the same way, or, when the module sits in a subfolder, by the longest tail of two segments or more that ends exactly one file. The file is the one the test logged, else a test file in its panic, else a compile error in a test file. *Since 0.11.0:* a package whose tests didn't build (`FAIL <package> [build failed]`) with none of these is attributed to its first test file, since `go test` runs a package whole and every test file of it has the same reach; a `[setup failed]` package, a module download that failed, is the environment's. Any other failure with none of these is unattributed. A printed path is matched to a file at that commit: as it stands, under the named project or package, by a unique suffix, or among the suffix matches by the one whose source contains the failing test's title. Anything still ambiguous is unattributed. Failing checks come from `[[replay.checks]]`, which map a job and step name to a check id.

*Since 0.7.0:* `maven` reads Maven's Surefire and Failsafe, and `gradle` reads Gradle's test output, plain or with GitHub's timestamps. Both name a failing test by its class, so the class becomes a path and the file is the Java or Kotlin one whose path ends with it, under any module's source root: `com.acme.FooTest` is `…/com/acme/FooTest.java` or `.kt`. A nested class, `Outer$Inner` or `Outer.Inner`, is its outer class's file. Kotlin may leave a package's leading folders out, so failing that, a shorter tail counts for a file that declares the class's package.

- **Maven:** each failed test's `[ERROR] com.acme.FooTest.method -- Time elapsed: … <<< FAILURE!` (or `<<< ERROR!`; `method(com.acme.FooTest)` before Surefire 3), and a class whose `Tests run: … <<< FAILURE! -- in com.acme.FooTest` line names no test, such as one that failed in `@BeforeAll`. The closing `[ERROR] Failures:` and `Errors:` lists repeat these by simple name, so an entry counts only for a class nothing above named. Flaky tests, which Surefire prints as warnings, don't count.
- **Gradle:** `FooTest > method() FAILED`, with the class's simple name under JUnit 5 and its qualified name under JUnit 4, and the nested class or parameterized case between them (`FooTest > Nested > method() > [1] a FAILED`). The project is the one in the `> Task :module:test` header the line sits under, which Gradle's grouped output prints again whenever another task's output follows, so `--parallel` builds attribute too. When several modules hold a class of that name, the one under the project's folder is the file, and after that the one holding the test's name. A task whose `There were failing tests` report follows no `FAILED` line, as under `--quiet`, is unattributed. A task that compiles tests, such as `compileTestKotlin` or `compileTestJava`, fails on the file that doesn't compile: its `e: file.kt:44:13` or `File.java:31: error:` line names the test file. A compile error in main code is no test's failure, so it stays unattributed.

The window is the `replay.window_days` days ending at the newest recorded run, or at `--until`, so the same dataset always gives the same report. The report says whether `replay.min_failures` attributed failures were reached.

```toml
[replay]
window_days = 90
min_failures = 30
ignore = ["^all-green$"]

[[replay.failures]]
runner = "vitest"
extractor = "vitest"
job = "^test"

[[replay.checks]]
job = "^lint$"
step = "^Typecheck$"
check = "typecheck"
```

## Comparing with the base branch's config

*Since 0.13.0:* when the config being replayed differs from the base branch's, `replay run` replays the window under both and reports them side by side, so a config change shows which failures it moves without two runs and a diff by hand.

- **The base branch's config** is the one committed at the clone's default branch head: `origin/HEAD` where the clone has it, else the commit its `HEAD` names. It's found as the planner finds one at the repository's root (`fairlead.toml`, `.yaml` or `.yml`) and loaded as CI loads it: packs and `extends` resolve from that commit's tree, and no local file or `FAIRLEAD_*` variable layers over it. `--compare-with PATH` names another config file instead.
- **"Differs" means the loaded config, not the bytes.** The two are compared by the digest a plan carries, which leaves out the sections that never change a plan (`guard`, `hooks`, `brief` and the like); pack names and the `fairlead` version floor are left out too, since a pack's rules count through the merge. A reformatted file, or a pack's rule written inline, compares alike, and the report says so in one line instead of replaying again.
- **With no config committed there,** or one that doesn't load or has problems, there's no comparison, and a line under the report says why. `--no-compare` turns the comparison off, and the report is then exactly what it was before.
- **What's shared:** the dataset, the window (from the config being replayed, so both sides judge the same failures) and the worktree, whose [parse cache](graph.md) is warm by the second pass. Each failed run is still planned once per config, so a comparison roughly doubles planning time.

The text report ends with a table of recall, strict recall, failures judged, misses and the share of tests selected under each config, then each failure that moved, hit to miss or miss to hit, with its run, pull request, test, commit and the reason each side gave:

```text
  compared with fairlead.toml at origin/HEAD (8f9fd014a):
                          base      this
    recall               91.3%     87.0%
    ...
    moved: 2 hit to miss, 1 miss to hit

    hit -> miss  run 412 attempt 1 (PR 88)  test/orders.test.ts  [unit]  at d60806b7b
        base: selected: 3 hops from src/loader.ts
        this: not in the plan
```

A miss that a later run of the same change passed counts as a miss here, as strict recall counts it. In `--json` and `--json-out`, the same is a `comparison` object beside the existing fields: `status` (`compared`, `same`, `no_base` or `unusable`), `note`, `base_config`, `base_commit`, `base` and `this` with each side's numbers, and `moved`.

## Inherited failures

A pull request can fail a test only because its base branch already did. Replay groups failures by base commit, job and test file, and calls a group inherited when either holds:

- **The base's own run failed it.** A push run recorded with `--event push` whose commit is the base failed the same test in the same job. That's direct proof, so one pull request is enough.
- **Unrelated pull requests failed it alike.** Pull requests on the same base failed it, and three or more of them changed no file in common with each other. A stack of related changes shares a cause, so it counts once.

Either way, a pull request that changed the test, or a file beside it that isn't another test (a fixture, a helper), stays out of the group: its own change may be what broke it. Hits and misses are grouped alike, so the rule can't be chosen to raise recall. An inherited failure keeps what it would have been; it's left out of adjusted recall and the `min_failures` gate and counted in raw recall, as quarantined ones are. The report lists each group with its base, job, test, pull requests and evidence, and says "fixed later" when a later run on another base passed the job, else "unresolved".

## Runner image waves

When a floating runner label such as `ubuntu-latest` moves to a new image, a job can fail on every pull request for days until someone fixes it, whatever each one changed. `replay fetch` records each failed job's runner image and version from its log's "Runner Image" header, and `replay run` calls a group of failures a wave when all of these hold:

- the same test failed in the same job on an image version that job's failures hadn't run on before;
- within 7 days of that version first appearing;
- in three or more pull requests that changed no file in common, none of them touching the test or a non-test file beside it;
- and the test hadn't failed in that job on an older image, so it isn't an ordinary regression that happens to share the dates.

Wave failures get the outcome `environment`: kept out of adjusted recall and counted in raw recall, hits and misses alike, like inherited ones. The report lists each wave with its job, test, old and new image, when the new one appeared, and its pull requests. Only failed jobs' logs are read, so an image is known only from failures, and datasets fetched before this have none.

## Recurring failures

A flaky test fails now and then whatever a pull request changed. Replay calls a failure flaky only when another attempt of the same run passed the job, so a test that fails again on its re-run, or never gets one, would count against a plan that had no reason to select it. *Since 0.10.0*, `replay run` sets such failures aside when all of these hold:

- the same test failed in the same job for three or more pull requests that changed no file in common;
- none of them touched the test, or a file beside it that isn't another test, so none of their changes is a likely cause;
- and the failures weren't already explained as quarantined, inherited or a runner image wave.

These failures get the outcome `recurring`. As with inherited and wave failures, hits and misses alike are kept out of adjusted recall and counted in raw recall, so setting them aside can't be used to raise recall. The report lists each test with its job and pull requests, and a `[[replay.quarantine]]` entry to add if a person confirms the test is flaky. A real gap in the graph that unrelated changes keep hitting looks the same, so read the list before adding the entries; raw recall still counts them.

A test file is recognised by its name: `x.test.ts`, `x.spec.ts`, `test_x.py`, `x_test.py`, `x_test.go`, and `XTest` or `XTests` in Java, Kotlin and PHP.

## Quarantine

*Since 0.18.0:* [`fairlead ci ledger`](ci.md#is-this-red-mine-fairlead-ci-ledger) proposes an entry for each test it finds flaky in a live run, and `insights --suggest` lists those proposals beside replay's recurring tests. Neither writes one.

A test that fails in one CI job whatever changes, such as a platform-specific flake, measures that job rather than the planner. A `[[replay.quarantine]]` entry declares it:

```toml
[[replay.quarantine]]
path = "test/typecheck.test.ts"     # one test file
job = "^unit, windows$"             # the jobs it fails in, as a regex
reason = "Fails only on Windows: 60 failures across 36 pull requests; the job passed 356 times."
until = "2026-12-31"                # it stops applying after this day
```

Every failure is still planned and judged. While an entry applies, its matching hits, misses and unconfirmed failures become `quarantined`, and the report says what each would have been. It applies only while the dataset bears it out: the test failed in at least three distinct pull requests in the window, and never in a job the entry doesn't name. Otherwise it's reported `unverified`, with the other jobs named. After `until` it's `expired`, and when the test didn't fail in the window, or only flakily, it's `stale`, a sign the entry can go. `until` is compared with the end of the window, the dataset's newest run unless `--until` says otherwise, not with today, so a replay gives the same answer whenever it runs. The report names the jobs each entry absorbed failures in, which shows a regex that reaches further than meant. The report gives recall both ways, with the number of failures each is measured on: raw (quarantined failures counted as what they would have been) and adjusted (left out). Quarantined failures don't count toward `replay.min_failures`.

## Scheduled runs

*Since 0.9.0:* a failing scheduled run at commit C is judged job by job. For each failed job, P is the newest earlier scheduled run of the same workflow in the window where that job passed, the same "last green" `ci plan --since-green` uses. The run is planned from P to C, so the plan covers every push in between, and each failing test is classed against it:

| Outcome | When |
| --- | --- |
| hit | the plan from P to C selects it: a push's change reaches it |
| escape | the plan leaves it out, so no push in P..C ran it |
| unconfirmed | a later scheduled run passed the job on the same tree, or P's tree is C's (nothing changed, so the change can't be what failed) |
| unavailable | no earlier scheduled run in the window passed the job, or P's commit isn't in the clone |

An escape names where it came in: the push, and the pull request its recorded push run names, when P..C holds exactly one push; otherwise the range and how many pushes it holds. Scheduled runs have their own report line, `schedule (full runs)`, with their misses counted as escapes, and each escape lists an `introduced` line.

To record them, add `--event schedule` to `replay fetch` (beside `--event push` if the pushes' runs are wanted too, which also lets an escape name its pull request). The window has to reach back to a green night: a job that has failed every night since the window began is unavailable until one passes.

## The report

Per repository: runs replayed, attributed failures against the gate, recall and strict recall (overall and per event, since merge queue runs usually run everything and are the better evidence), hits by how they were selected (by the plan, because the plan selected everything, or as a check), the other outcomes, unwatched jobs by name (*since 0.21.2,* when the gate isn't met and more failed jobs are unwatched than failures were attributed, a line under the totals says so first: the rules name jobs the workflow no longer has), the median and 90th-percentile share of test files selected, the share of plans that selected everything, and the first (cold), median and 90th-percentile planning time. Each miss lists its job (*since 0.10.0*), the changed files and an owner rule that would have caught it, built from the first changed file that isn't a test or a document (*since 0.10.0*). When only tests or documents changed, no rule is suggested: another test or a README can't break the test, so it likelier failed on its own. *Since 0.18.0:* nor when the test or the changed file sits at the repository root, whose rule would match `**` and select every test on every change; `ci run --judge` follows the same rule. Push runs have their own line, `push (after merge)`, and scheduled runs theirs, `schedule (full runs)` (*since 0.9.0*), with their misses counted as escapes; for a repository whose pull requests run the plan, that line is the recall that matters, and for one whose pushes run the plan too, the scheduled line is. `--json` prints the same as JSON. *Since 0.13.0:* when the config differs from the base branch's, the report ends with both side by side (above).

## Limits

- CI ran a pull request's merge commit with its base, while replay plans the head against the merge base. A failure caused by the base alone can show up as a miss, unless it's recognised as inherited (above): with the base's push runs recorded, or when enough unrelated pull requests share it.
- A repository whose pull request CI already runs only affected tests records only what it chose to run; its merge queue runs or its default branch's pushes (`--event push`), which usually run everything, are the better evidence, and "passed at a later push" is weaker there.
- A push is planned against its first parent, the diff the pull request's plan saw at merge time, and a failure there is unconfirmed only when a later push of the same tree passed the job (a revert and reland). A failure that appears only because two pull requests, each green alone, conflict shows as an escape on the second one.
- A scheduled run is planned once, from the last green run to its commit, not once per push. That plan covers the same changes as the pushes' plans together, except a change made and undone inside the range, which can't be what failed at C. An escape spread over several pushes names the range, not the push: telling which one brought it in would mean running the test at each.

## The benchmarks

`bench/` holds a config for each public benchmark repository, written from how that repository's CI runs its tests. The `bench` workflow runs weekly, or by hand with `since` (85 days back by default, since GitHub keeps job logs for 90) and `limit`:

- For each repository in turn, it builds Fairlead from the workflow's commit, starts from the dataset on the `bench-data` branch (or `main`), clones the repository with full history and no blobs, records new runs, and replays the window with `--fetch-missing`.
- A last job copies each grown dataset into `bench/data/`, writes [Benchmarks](benchmarks.md), and force-pushes both to `bench-data`, recreated from `main` each time, then opens a pull request from it if none is open. With a GitHub App configured (the `BENCH_APP_CLIENT_ID` variable and `BENCH_APP_PRIVATE_KEY` secret, the app allowed to write contents and pull requests), it pushes and opens the pull request as that app, so the pull request's checks start on their own. Without one it uses the workflow's token, and a maintainer approves the checks.
- The workflow token's API budget is about 1,000 requests an hour for the whole run, so a first backfill takes several runs: each records up to `limit` attempts per repository and the next carries on. A `BENCH_READ_TOKEN` secret, if set, is used instead. Pull requests opened by the workflow token don't start CI.

## Probing a repository

Before a repository joins the benchmark, the `replay-probe` workflow measures it once: dispatched with a repository, its CI workflow file and a config under `bench/probe/`, it records up to `limit` recent run attempts, replays them against that commit's planner and prints the report in the run's summary. It publishes nothing and keeps nothing between runs, so it's the way to try a new language or framework on real CI history.
