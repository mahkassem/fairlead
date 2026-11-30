# Benchmarks

Replay results on public repositories, written by the `bench` workflow. See [Replay](replay.md) for what each measure means; the configs are in `bench/`.

Planned with Fairlead 0.21.2 at `d14d5a1a643d`.

## Effect-TS/effect

Window 2026-06-22 to 2026-09-19; dataset `bench/data/Effect-TS_effect.jsonl`, 4575 run attempts from 2026-06-22 to 2026-09-19. Fetch: `fetch partial: 300 new rows in out/data.jsonl; run again to continue`.

| Measure | Value |
| --- | --- |
| Runs replayed | 686 |
| Attributed failures (gate 30) | 1754 (met) |
| Recall | 99.1% |
| Recall with quarantined tests counted (raw) | 98.1% (n=1870) |
| Recall with them left out (adjusted) | 99.1% (n=1754) |
| Strict recall (unconfirmed as misses) | 99.0% |
| Hits: selected, run everything, checks | 552, 857, 330 |
| Misses | 15 |
| Flaky, unconfirmed, unattributed | 210, 2, 92 |
| Unavailable, errors, ignored | 0, 0, 18 |
| Test files selected: median, p90 | 8.7%, 100.0% |
| Plans that selected everything | 20.8% |
| Plan time: first (cold), median, p90 | 1.27 s, 0.15 s, 0.40 s |
| Recall on `pull_request` runs (strict) | 99.1% (99.0%) |

Quarantined tests (declared in the bench config, applied only while the data bears them out):

- `packages/sql/mysql2/test/Persistence.test.ts` in jobs `^Test \(1/2, (Node Deno)\)$`: active, 10 failures absorbed (7 would-be hits, 3 would-be misses), 19 pull requests, until 2026-12-31. Times out after 30 s waiting on MySQL, on changes that touch neither: failed in 13 pull requests in July, only in the first test shard. Two of them broke the build instead (a transform error, a missing import).
  - Absorbed in: `Test (1/2, Deno)`, `Test (1/2, Node)`
- `packages/sql/mysql2/test/KeyValueStore.test.ts` in jobs `^Test \(2/2, (Node Deno)\)$`: active, 6 failures absorbed (6 would-be hits, 0 would-be misses), 9 pull requests, until 2026-12-31. Its setup hook times out after 30 s waiting on MySQL: failed in 8 pull requests in July, only in the second test shard. Two of them broke the build instead (a transform error, a missing import).
  - Absorbed in: `Test (2/2, Deno)`, `Test (2/2, Node)`
- `packages/sql/d1/test/Resolver.test.ts` in jobs `^Test \(2/2, Node\)$`: unverified, 0 failures absorbed (0 would-be hits, 0 would-be misses), 10 pull requests, until 2026-12-31. Times out after 5 s against the local D1 engine: failed in 7 pull requests in July, only in the second Node test shard.
  - Also failed in: `Test (Bun)`, `Test (Node)`

Plans that selected everything, by cause:

- `unreached packages/**`: 29
- `run-all package.json`: 22
- `run-all tsconfig.packages.json`: 20
- `run-all .github/**`: 18
- `run-all tsconfig.base.json`: 18
- `run-all packages/**`: 9
- `run-all pnpm-lock.yaml`: 5
- `run-all vitest.config.ts`: 5
- `unreached ai-docs/**`: 5
- `unreached .agents/**`: 4

Failed jobs no rule watches:

- `AI Documentation Generation`: 7
- `Circular Dependencies`: 8
- `Test on Bun`: 9
- `Types (Deno)`: 2

Misses:

- run 29435902211 attempt 1: `packages/sql/pg/test/Client.test.ts`, changed `.changeset/cli-wizard-mode.md, packages/effect/src/unstable/cli/Command.ts, packages/effect/src/unstable/cli/GlobalFlag.ts, packages/effect/src/unstable/cli/Param.ts, packages/effect/src/unstable/cli/internal/ansi.ts`
- run 29544337445 attempt 2: `packages/effect/test/schema/toArbitrary.test.ts`, changed `.changeset/fix-cluster-mssql-for-update.md, packages/effect/src/unstable/cluster/SqlMessageStorage.ts, packages/platform-node/package.json, packages/platform-node/test/cluster/SqlMessageStorage.test.ts, packages/platform-node/test/cluster/SqlMessageStorageMssql.test.ts`
- run 30312917536 attempt 1: `packages/sql/libsql/test/Client.test.ts`, changed `.changeset/expose-ai-prompt-part-schemas.md, packages/effect/src/unstable/ai/Prompt.ts, packages/effect/test/unstable/ai/Prompt.test.ts`
- run 30414439050 attempt 1: `packages/tools/openapi-generator/test/OpenApiGeneratorCli.test.ts`, changed `.changeset/add-deno-multipart.md, packages/platform-deno/src/DenoMultipart.ts, packages/platform-deno/src/index.ts`
- run 30414439050 attempt 1: `packages/tools/openapi-generator/test/JsonSchemaGeneratorRepresentation.test.ts`, changed `.changeset/add-deno-multipart.md, packages/platform-deno/src/DenoMultipart.ts, packages/platform-deno/src/index.ts`
- run 30690677178 attempt 1: `packages/sql/pg/test/Persistence.integration.test.ts`, changed `.changeset/mcp-protocol-versions.md, packages/effect/MCP.md, packages/effect/src/unstable/ai/McpProtocol.ts, packages/effect/src/unstable/ai/McpSchema.ts, packages/effect/src/unstable/ai/McpServer.ts`
- run 30711443368 attempt 1: `packages/sql/mysql2/test/Persistence.integration.test.ts`, changed `packages/effect/test/Channel.test.ts`
- run 30711795071 attempt 1: `packages/sql/pg/test/Client.integration.test.ts`, changed `packages/effect/test/SubscriptionRef.test.ts`
- run 30899876531 attempt 1: `packages/platform-node/test/NodeRedis.integration.test.ts`, changed `packages/effect/test/unstable/cli/Help.test.ts`
- run 30899876531 attempt 1: `packages/sql/mysql2/test/KeyValueStore.integration.test.ts`, changed `packages/effect/test/unstable/cli/Help.test.ts`
- run 30899876531 attempt 1: `packages/sql/libsql/test/Client.integration.test.ts`, changed `packages/effect/test/unstable/cli/Help.test.ts`
- run 31654685741 attempt 1: `packages/sql/mssql/test/Persistence.integration.test.ts`, changed `.changeset/scope-message-storage-clear-address.md, packages/effect/src/unstable/cluster/MessageStorage.ts, packages/effect/src/unstable/cluster/SqlMessageStorage.ts, packages/effect/test/cluster/MessageStorage.test.ts, packages/platform/node/test/cluster/MessageStorageTest.ts`
- run 33689442404 attempt 1: `packages/platform/node/test/cluster/SqlRunnerStorage.integration.test.ts`, changed `.changeset/fix-openapi-client-form-url-encoding.md, packages/tools/openapi-generator/src/OpenApiTransformer.ts, packages/tools/openapi-generator/test/OpenApiGeneratorUrlEncoded.test.ts`
- run 33872621422 attempt 1: `packages/sql/d1/test/Resolver.test.ts`, changed `.changeset/docgen-class-property-examples.md, packages/tools/docgen/src/Core.ts, packages/tools/docgen/test/Core.propertyExamples.fixtures.ts, packages/tools/docgen/test/Core.propertyExamples.test.ts`
- run 35186498441 attempt 1: `packages/sql/mssql/test/Persistence.integration.test.ts`, changed `.changeset/yaml-scalar-sequence-conformance.md, packages/effect/src/unstable/encoding/Yaml.ts, packages/effect/test/unstable/encoding/Yaml.test.ts`

## pnpm/pnpm

Window 2026-06-15 to 2026-09-12; dataset `bench/data/pnpm_pnpm.jsonl`, 5200 run attempts from 2026-06-25 to 2026-09-12. Fetch: `fetch partial: 300 new rows in out/data.jsonl; run again to continue`.

| Measure | Value |
| --- | --- |
| Runs replayed | 591 |
| Attributed failures (gate 30) | 669 (met) |
| Recall | 100.0% |
| Strict recall (unconfirmed as misses) | 100.0% |
| Hits: selected, run everything, checks | 95, 572, 2 |
| Misses | 0 |
| Flaky, unconfirmed, unattributed | 159, 0, 266 |
| Unavailable, errors, ignored | 0, 0, 640 |
| Test files selected: median, p90 | 100.0%, 100.0% |
| Plans that selected everything | 85.4% |
| Plan time: first (cold), median, p90 | 0.78 s, 0.31 s, 0.37 s |
| Recall on `pull_request` runs (strict) | 100.0% (100.0%) |

Plans that selected everything, by cause:

- `unreached pnpm/**`: 201
- `run-all pnpm-lock.yaml`: 140
- `run-all .github/**`: 34
- `unreached Cargo.lock`: 34
- `unreached pacquet/**`: 19
- `unreached .gitignore`: 14
- `unreached cspell.json`: 14
- `run-all package.json`: 9
- `run-all pnpm-workspace.yaml`: 7
- `unreached .typos.toml`: 1

## vitest-dev/vitest

Window 2026-09-02 to 2026-11-30; dataset `bench/data/vitest-dev_vitest.jsonl`, 3411 run attempts from 2026-06-21 to 2026-11-30. Fetch: `fetch partial: 300 new rows in out/data.jsonl; run again to continue`.

| Measure | Value |
| --- | --- |
| Runs replayed | 929 |
| Attributed failures (gate 30) | 986 (met) |
| Recall | 99.6% |
| Recall with quarantined tests counted (raw) | 98.1% (n=1530) |
| Recall with them left out (adjusted) | 99.6% (n=986) |
| Strict recall (unconfirmed as misses) | 99.3% |
| Hits: selected, run everything, checks | 729, 143, 110 |
| Misses | 4 |
| Flaky, unconfirmed, unattributed | 149, 3, 730 |
| Unavailable, errors, ignored | 0, 0, 1712 |
| Test files selected: median, p90 | 98.4%, 100.0% |
| Plans that selected everything | 32.2% |
| Plan time: first (cold), median, p90 | 0.83 s, 0.17 s, 0.33 s |
| Recall on `pull_request` runs (strict) | 99.6% (99.3%) |

Quarantined tests (declared in the bench config, applied only while the data bears them out):

- `test/typescript/test/typechecker.test.ts` in jobs `^Test: unit, node-24, windows-latest$`: unverified, 0 failures absorbed (0 would-be hits, 0 would-be misses), 2 pull requests, until 2026-12-31. Fails only on the Windows unit job (its out-of-memory crash and missing-command cases): 60 failures across 36 pull requests from June to August 2026, while the same job passed 356 times and no other job ever failed it.

Plans that selected everything, by cause:

- `run-all .github/**`: 132
- `run-all pnpm-lock.yaml`: 56
- `run-all package.json`: 40
- `run-all pnpm-workspace.yaml`: 27
- `unreached .gitattributes`: 14
- `run-all test/**`: 8
- `unreached .gitignore`: 3
- `unreached test/**`: 2
- `run-all packages/**`: 1
- `unreached .github/**`: 1

Failed jobs no rule watches:

- `Browser: chromium, macos-latest`: 1
- `Browser: chromium, windows-latest`: 1
- `lint`: 1
- `test (macos-14, 20)`: 1
- `test (ubuntu-latest, 18)`: 1
- `test (ubuntu-latest, 20)`: 1
- `test (ubuntu-latest, 22)`: 1
- `test (windows-latest, 20)`: 1
- `test-browser (chrome, chromium)`: 1
- `test-browser (edge, webkit)`: 1
- `test-browser (firefox, firefox)`: 1
- `test-browser-windows (chrome, chromium)`: 1
- `test-browser-windows (edge, webkit)`: 1
- `test-ui`: 1
- `test-ui-e2e (macos-14)`: 1
- `test-ui-e2e (ubuntu-latest)`: 1
- `test-ui-e2e (windows-latest)`: 1

Misses:

- run 34299387859 attempt 1: `test/e2e/test/open-telemetry.test.ts`, changed `packages/ui/client/components/trace/TraceViewPane.vue, packages/ui/client/composables/navigation.ts, packages/ui/client/composables/params.ts, packages/ui/client/pages/index.vue, test/ui/test/trace.spec.ts`
- run 35604155400 attempt 1: `test/unit/test/expect-poll.test.ts`, changed `test/unit/test/jest-expect.test.ts`
- run 37770032024 attempt 1: `test/browser/specs/server-options-inline.test.ts`, changed `test/coverage-test/test/uncovered-concurrent-transform.istanbul.test.ts`
- run 39071518814 attempt 1: `test/e2e/test/mocking.test.ts`, changed `packages/coverage-v8/src/index.ts, test/coverage-test/test/extended-run-context.v8.test.ts`
