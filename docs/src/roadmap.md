# Roadmap

*Since 0.24.0:* the guard is what Fairlead is for: your project's rules, refused as an agent writes, and checked again at commit and in CI.

| Part | From here |
|---|---|
| Guard: the rules, the write hook, the commit and check stages, `[pr]` | Where the work goes |
| The test plan, `fairlead done`, `ci plan`, `ci run`, `ci settle`, replay | Maintained: fixes, no new features |
| Skill routing, `ci ledger`, `insights`, `doctor --score`, `tokens`, `brief`, `receipt` | Leave in 0.25.0, with `fairlead migrate` cleaning their keys |

**Why.** On the project that used Fairlead most, agents met the guard on every edit and rarely asked for the rest. The plan for the slow suites hung on a coverage map for JavaScript runners, and a trial on a TypeScript monorepo settled it. On 100 merged changes, the full plan ran nearly every test for 51. The map ran nearly every API test for 7, but it can't judge a migration, startup code or a file no traced test ran; running everything for those made it 21, 30 and then 37, against a limit of 20 set beforehand. It caught all 17 failures where the change hadn't edited the failing test, so the idea works. It doesn't save enough to build.

## Milestones

| Milestone | Delivers | Status |
|---|---|---|
| K0 | Workspace, CI, release pipeline, installers, docs | Shipped in 0.1.0 |
| K1 | Config and the test plan (import graph, test classes, CI plan), replay and the benchmarks | Shipped in 0.2.0 |
| K2 | Guard rules, Claude Code hooks, git hooks, event log | Shipped in 0.4.0 |
| K3 | Receipts, workflows, done gates, the change brief ([#45](https://github.com/mahkassem/fairlead/issues/45)), CI report, Codex hooks | Shipped in 0.6.0 and 0.7.0: the brief, the done gate and Stop hook, the receipt, the CI report and escapes, and Codex and Gemini CLI hooks |
| K4 | Memory, search, skills and skill routing ([#43](https://github.com/mahkassem/fairlead/issues/43)), import | Shipped in 0.8.0. Left: `skills init` proposing a mapping, which waits on real hit-rate data from `skills report` |
| K5 | MCP server, trackers, headless runner, token sources | Shipped in 0.10.0 and 0.11.0: the MCP server, trackers, token sources and escapes filed from CI. The headless runner waits on a decision about spend, since every run costs API money |
| K6 | Blueprints, readiness score, insights, 1.0 | Shipped in 0.10.0 and 0.11.0: the PHP scanner, blueprints, `doctor --score`, `insights --suggest` and the weekly summary. Left for 1.0: a Laravel service onboarded with its score before and after, a suggested config change accepted, and the tag. *Since 0.14.0:* publishing to crates.io and a Homebrew tap |

Alongside the milestones, [any stack, any framework, any layout](https://github.com/mahkassem/fairlead/issues/47) brings more of what Fairlead reads. Python, Go, PHP, Vue, Svelte and Astro components, external graph providers and coverage maps shipped in 0.5.0, and Java and Kotlin in 0.7.0; framework packs (Laravel's in 0.10.0, Next.js's in 0.11.0) and folders of several repositories followed in 0.10.0 and 0.11.0. *Since 0.14.0:* named imports are followed through re-exports to the file that declares each name ([#221](https://github.com/mahkassem/fairlead/issues/221)).

Each milestone is an issue on GitHub with its exit criteria.
