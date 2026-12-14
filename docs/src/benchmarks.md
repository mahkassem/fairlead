# Benchmarks

Replay results on public repositories, written by the `bench` workflow. See [Replay](replay.md) for what each measure means; the configs are in `bench/`.

Planned with Fairlead 0.21.2 at `d14d5a1a643d`.

## Effect-TS/effect

Window 2026-06-29 to 2026-09-26; dataset `bench/data/Effect-TS_effect.jsonl`, 5175 run attempts from 2026-06-22 to 2026-09-26. Fetch: `fetch partial: 300 new rows in out/data.jsonl; run again to continue`.

| Measure | Value |
| --- | --- |
| Runs replayed | 766 |
| Attributed failures (gate 30) | 1905 (met) |
| Recall | 99.0% |
| Recall with quarantined tests counted (raw) | 98.0% (n=2021) |
| Recall with them left out (adjusted) | 99.0% (n=1905) |
| Strict recall (unconfirmed as misses) | 98.8% |
| Hits: selected, run everything, checks | 644, 890, 352 |
| Misses | 19 |
| Flaky, unconfirmed, unattributed | 238, 3, 93 |
| Unavailable, errors, ignored | 0, 0, 21 |
| Test files selected: median, p90 | 15.9%, 100.0% |
| Plans that selected everything | 20.3% |
| Plan time: first (cold), median, p90 | 1.14 s, 0.12 s, 0.43 s |
| Recall on `pull_request` runs (strict) | 99.0% (98.8%) |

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
- `run-all pnpm-lock.yaml`: 8
- `unreached deno.json`: 8
- `run-all vitest.config.ts`: 5
- `unreached ai-docs/**`: 5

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
- run 34784797752 attempt 1: `packages/platform/node/test/cluster/SqlRunnerStorage.integration.test.ts`, changed `.changeset/multipart-binary-client-file-type.md, packages/tools/openapi-generator/src/JsonSchemaGenerator.ts, packages/tools/openapi-generator/src/OpenApiGenerator.ts, packages/tools/openapi-generator/test/OpenApiGenerator.test.ts`
- run 34800474675 attempt 1: `packages/sql/mysql2/test/Persistence.integration.test.ts`, changed `.changeset/mcp-prompt-titles.md, .changeset/mcp-server-instructions.md, .changeset/strict-mcp-tool-inputs.md, packages/effect/src/unstable/ai/McpServer.ts, packages/effect/src/unstable/ai/Toolkit.ts`
- run 34884391820 attempt 1: `packages/sql/pg/test/Client.integration.test.ts`, changed `.changeset/fix-deferred-handover-rpc-interruption.md, packages/effect/src/unstable/cluster/ClusterWorkflowEngine.ts, packages/effect/src/unstable/cluster/Entity.ts, packages/effect/src/unstable/cluster/internal/entityActivation.ts, packages/effect/src/unstable/cluster/internal/entityManager.ts`
- run 35030682746 attempt 1: `packages/effect/test/Micro.test.ts`, changed `.changeset/cluster-v3-runtime-storage.md, packages/cluster/src/ClusterWorkflowEngine.ts, packages/cluster/src/Entity.ts, packages/cluster/src/EntityProxy.ts, packages/cluster/src/MessageStorage.ts`
- run 35186498441 attempt 1: `packages/sql/mssql/test/Persistence.integration.test.ts`, changed `.changeset/yaml-scalar-sequence-conformance.md, packages/effect/src/unstable/encoding/Yaml.ts, packages/effect/test/unstable/encoding/Yaml.test.ts`

## pnpm/pnpm

Window 2026-06-29 to 2026-09-26; dataset `bench/data/pnpm_pnpm.jsonl`, 5800 run attempts from 2026-06-25 to 2026-09-26. Fetch: `fetch partial: 300 new rows in out/data.jsonl; run again to continue`.

| Measure | Value |
| --- | --- |
| Runs replayed | 611 |
| Attributed failures (gate 30) | 734 (met) |
| Recall | 100.0% |
| Strict recall (unconfirmed as misses) | 100.0% |
| Hits: selected, run everything, checks | 95, 633, 6 |
| Misses | 0 |
| Flaky, unconfirmed, unattributed | 162, 0, 254 |
| Unavailable, errors, ignored | 0, 0, 660 |
| Test files selected: median, p90 | 100.0%, 100.0% |
| Plans that selected everything | 86.1% |
| Plan time: first (cold), median, p90 | 0.69 s, 0.31 s, 0.37 s |
| Recall on `pull_request` runs (strict) | 100.0% (100.0%) |

Plans that selected everything, by cause:

- `unreached pnpm/**`: 219
- `run-all pnpm-lock.yaml`: 145
- `run-all .github/**`: 34
- `unreached Cargo.lock`: 34
- `unreached cspell.json`: 16
- `unreached .gitignore`: 14
- `unreached pacquet/**`: 14
- `run-all package.json`: 9
- `run-all pnpm-workspace.yaml`: 7
- `unreached .typos.toml`: 1

## vitest-dev/vitest

Window 2026-09-16 to 2026-12-14; dataset `bench/data/vitest-dev_vitest.jsonl`, 3738 run attempts from 2026-06-21 to 2026-12-14. Fetch: `fetch complete: 187 new rows in out/data.jsonl`.

| Measure | Value |
| --- | --- |
| Runs replayed | 815 |
| Attributed failures (gate 30) | 822 (met) |
| Recall | 99.5% |
| Recall with quarantined tests counted (raw) | 98.8% (n=1304) |
| Recall with them left out (adjusted) | 99.5% (n=822) |
| Strict recall (unconfirmed as misses) | 99.3% |
| Hits: selected, run everything, checks | 568, 151, 99 |
| Misses | 4 |
| Flaky, unconfirmed, unattributed | 147, 2, 436 |
| Unavailable, errors, ignored | 0, 0, 1186 |
| Test files selected: median, p90 | 98.4%, 100.0% |
| Plans that selected everything | 30.1% |
| Plan time: first (cold), median, p90 | 0.55 s, 0.14 s, 0.24 s |
| Recall on `pull_request` runs (strict) | 99.5% (99.3%) |

Quarantined tests (declared in the bench config, applied only while the data bears them out):

- `test/typescript/test/typechecker.test.ts` in jobs `^Test: unit, node-24, windows-latest$`: unverified, 0 failures absorbed (0 would-be hits, 0 would-be misses), 2 pull requests, until 2026-12-31. Fails only on the Windows unit job (its out-of-memory crash and missing-command cases): 60 failures across 36 pull requests from June to August 2026, while the same job passed 356 times and no other job ever failed it.

Plans that selected everything, by cause:

- `run-all .github/**`: 88
- `run-all pnpm-lock.yaml`: 59
- `run-all package.json`: 31
- `run-all pnpm-workspace.yaml`: 31
- `unreached .gitattributes`: 14
- `unreached .gitignore`: 3
- `unreached test/**`: 3
- `run-all packages/**`: 1
- `unreached .oxfmtrc.jsonc`: 1
- `unreached .oxlintrc.jsonc`: 1

Misses:

- run 35403972579 attempt 1: `test/coverage-test/test/include-exclude.test.ts`, changed `CLAUDE.md`
- run 35604155400 attempt 1: `test/unit/test/expect-poll.test.ts`, changed `test/unit/test/jest-expect.test.ts`
- run 37770032024 attempt 1: `test/browser/specs/server-options-inline.test.ts`, changed `test/coverage-test/test/uncovered-concurrent-transform.istanbul.test.ts`
- run 39071518814 attempt 1: `test/e2e/test/mocking.test.ts`, changed `packages/coverage-v8/src/index.ts, test/coverage-test/test/extended-run-context.v8.test.ts`
