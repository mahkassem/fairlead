# Benchmarks

Replay results on public repositories, written by the `bench` workflow. See [Replay](replay.md) for what each measure means; the configs are in `bench/`.

Planned with Fairlead 0.24.0 at `e7911405da54`.

## Effect-TS/effect

Window 2026-09-30 to 2026-12-28; dataset `bench/data/Effect-TS_effect.jsonl`, 5775 run attempts from 2026-06-22 to 2026-12-28. Fetch: `fetch partial: 300 new rows in out/data.jsonl; run again to continue`.

| Measure | Value |
| --- | --- |
| Runs replayed | 51 |
| Attributed failures (gate 30) | 42 (met) |
| Recall | 97.6% |
| Recall with quarantined tests counted (raw) | 97.6% (n=42) |
| Recall with them left out (adjusted) | 97.6% (n=42) |
| Strict recall (unconfirmed as misses) | 97.6% |
| Hits: selected, run everything, checks | 33, 1, 7 |
| Misses | 1 |
| Flaky, unconfirmed, unattributed | 4, 0, 37 |
| Unavailable, errors, ignored | 0, 0, 1 |
| Test files selected: median, p90 | 100.0%, 100.0% |
| Plans that selected everything | 51.1% |
| Plan time: first (cold), median, p90 | 3.05 s, 0.30 s, 0.52 s |
| Recall on `pull_request` runs (strict) | 97.6% (97.6%) |

Quarantined tests (declared in the bench config, applied only while the data bears them out):

- `packages/sql/mysql2/test/Persistence.test.ts` in jobs `^Test \(1/2, (Node Deno)\)$`: stale, 0 failures absorbed (0 would-be hits, 0 would-be misses), 0 pull requests, until 2026-12-31. Times out after 30 s waiting on MySQL, on changes that touch neither: failed in 13 pull requests in July, only in the first test shard. Two of them broke the build instead (a transform error, a missing import).
- `packages/sql/mysql2/test/KeyValueStore.test.ts` in jobs `^Test \(2/2, (Node Deno)\)$`: stale, 0 failures absorbed (0 would-be hits, 0 would-be misses), 0 pull requests, until 2026-12-31. Its setup hook times out after 30 s waiting on MySQL: failed in 8 pull requests in July, only in the second test shard. Two of them broke the build instead (a transform error, a missing import).
- `packages/sql/d1/test/Resolver.test.ts` in jobs `^Test \(2/2, Node\)$`: stale, 0 failures absorbed (0 would-be hits, 0 would-be misses), 0 pull requests, until 2026-12-31. Times out after 5 s against the local D1 engine: failed in 7 pull requests in July, only in the second Node test shard.

Plans that selected everything, by cause:

- `run-all tsconfig.tests.json`: 16
- `run-all tsconfig.packages.json`: 5
- `run-all .github/**`: 1
- `unreached packages/**`: 1

Failed jobs no rule watches:

- `Test (Browser)`: 2
- `Test (Bun (effect/ui))`: 1
- `Test (Deno (effect/ui))`: 1
- `Test (Node (effect/ui, flush 1))`: 1
- `Test (Node (effect/ui, flush last))`: 1
- `Test (Node (effect/ui, flush queued))`: 1
- `Types (Alchemy)`: 1
- `Types (Check)`: 18
- `Types (Deno)`: 16

Misses:

- run 50137702806 attempt 1: `packages/effect/test/StackTraceLimit.test.ts`, changed `.changeset/node-socket-write-after-close.md, packages/platform/node-shared/src/NodeSocket.ts, packages/platform/node/test/NodeSocket.test.ts`

## pnpm/pnpm

Window 2026-09-30 to 2026-12-28; dataset `bench/data/pnpm_pnpm.jsonl`, 6400 run attempts from 2026-06-25 to 2026-12-28. Fetch: `fetch partial: 300 new rows in out/data.jsonl; run again to continue`.

| Measure | Value |
| --- | --- |
| Runs replayed | 4 |
| Attributed failures (gate 30) | 4 (not met) |
| Recall | 100.0% |
| Strict recall (unconfirmed as misses) | 100.0% |
| Hits: selected, run everything, checks | 0, 4, 0 |
| Misses | 0 |
| Flaky, unconfirmed, unattributed | 0, 0, 2 |
| Unavailable, errors, ignored | 0, 0, 3 |
| Test files selected: median, p90 | 100.0%, 100.0% |
| Plans that selected everything | 100.0% |
| Plan time: first (cold), median, p90 | 1.45 s, 0.42 s, 1.45 s |
| Recall on `pull_request` runs (strict) | 100.0% (100.0%) |

Plans that selected everything, by cause:

- `unreached pnpm11/**`: 1

Failed jobs no rule watches:

- `Bencher Report (pnpm's project)`: 1

## vitest-dev/vitest

Window 2026-09-30 to 2026-12-28; dataset `bench/data/vitest-dev_vitest.jsonl`, 4059 run attempts from 2026-06-21 to 2026-12-28. Fetch: `fetch complete: 142 new rows in out/data.jsonl`.

| Measure | Value |
| --- | --- |
| Runs replayed | 741 |
| Attributed failures (gate 30) | 791 (met) |
| Recall | 97.1% |
| Recall with quarantined tests counted (raw) | 95.6% (n=1171) |
| Recall with them left out (adjusted) | 97.1% (n=791) |
| Strict recall (unconfirmed as misses) | 96.1% |
| Hits: selected, run everything, checks | 504, 169, 95 |
| Misses | 23 |
| Flaky, unconfirmed, unattributed | 151, 8, 335 |
| Unavailable, errors, ignored | 0, 0, 475 |
| Test files selected: median, p90 | 98.4%, 100.0% |
| Plans that selected everything | 29.4% |
| Plan time: first (cold), median, p90 | 1.02 s, 0.18 s, 0.34 s |
| Recall on `pull_request` runs (strict) | 97.1% (96.1%) |

Quarantined tests (declared in the bench config, applied only while the data bears them out):

- `test/typescript/test/typechecker.test.ts` in jobs `^Test: unit, node-24, windows-latest$`: unverified, 0 failures absorbed (0 would-be hits, 0 would-be misses), 2 pull requests, until 2026-12-31. Fails only on the Windows unit job (its out-of-memory crash and missing-command cases): 60 failures across 36 pull requests from June to August 2026, while the same job passed 356 times and no other job ever failed it.

Plans that selected everything, by cause:

- `run-all pnpm-lock.yaml`: 64
- `run-all .github/**`: 51
- `run-all pnpm-workspace.yaml`: 28
- `run-all package.json`: 24
- `unreached .gitattributes`: 14
- `unreached packages/**`: 4
- `unreached .gitignore`: 3
- `unreached test/**`: 3
- `run-all packages/**`: 1
- `unreached .oxlintrc.jsonc`: 1

Misses:

- run 37293394190 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/browser/src/client/tester/trace.ts, packages/ui/client/components/trace/TraceView.vue, test/ui/fixtures/trace/basic.test.ts, test/ui/test/trace.spec.ts`
- run 37293394190 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/browser/src/client/tester/trace.ts, packages/ui/client/components/trace/TraceView.vue, test/ui/fixtures/trace/basic.test.ts, test/ui/test/trace.spec.ts`
- run 37293394190 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/browser/src/client/tester/trace.ts, packages/ui/client/components/trace/TraceView.vue, test/ui/fixtures/trace/basic.test.ts, test/ui/test/trace.spec.ts`
- run 37293394190 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/browser/src/client/tester/trace.ts, packages/ui/client/components/trace/TraceView.vue, test/ui/fixtures/trace/basic.test.ts, test/ui/test/trace.spec.ts`
- run 37293394190 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/browser/src/client/tester/trace.ts, packages/ui/client/components/trace/TraceView.vue, test/ui/fixtures/trace/basic.test.ts, test/ui/test/trace.spec.ts`
- run 37293394190 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/browser/src/client/tester/trace.ts, packages/ui/client/components/trace/TraceView.vue, test/ui/fixtures/trace/basic.test.ts, test/ui/test/trace.spec.ts`
- run 37294210239 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37294210239 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37294210239 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37294210239 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37294210239 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37294210239 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37295397462 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37295397462 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37295397462 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37295397462 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37295397462 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37295397462 attempt 1: `test/e2e/test/client-builtins.test.ts`, changed `packages/ui/client/components/trace/TraceView.vue, packages/ui/client/composables/trace-view.ts, test/ui/test/trace.spec.ts`
- run 37569074695 attempt 1: `test/coverage-test/test/allow-external.test.ts`, changed `packages/ui/client/styles/main.css`
- run 37770032024 attempt 1: `test/browser/specs/server-options-inline.test.ts`, changed `test/coverage-test/test/uncovered-concurrent-transform.istanbul.test.ts`
- run 39071518814 attempt 1: `test/e2e/test/mocking.test.ts`, changed `packages/coverage-v8/src/index.ts, test/coverage-test/test/extended-run-context.v8.test.ts`
- run 40775800448 attempt 1: `test/e2e/test/concurrent.test.ts`, changed `packages/browser/src/client/orchestrator.ts, packages/browser/src/client/tester/logger.ts, packages/browser/src/client/tester/rpc.ts, packages/browser/src/client/tester/tester.ts, packages/browser/src/node/rpc.ts`
- run 44751263881 attempt 1: `test/e2e/test/reporters/import-durations.test.ts`, changed `packages/browser/src/client/tester/runner.ts, test/browser/specs/failure-screenshot.test.ts, test/e2e/snapshots/domain-aria-inline.test.ts, test/e2e/snapshots/domain-aria.test.ts`
