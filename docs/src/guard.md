# Guard rules

The guard checks your project's own rules with one engine at every stage a
change passes through: as an agent writes a file, at commit, and in CI.

| Stage | Command | Reads | Fails on |
| --- | --- | --- | --- |
| write | `fairlead guard hook`, run by Claude Code | the file an edit would leave, before it's written | a finding the edit adds; see [The write hook](#the-write-hook) |
| check | `fairlead guard check` | every tracked file, as it is on disk | any zero-tolerance finding, or a ratcheted count above the baseline |
| commit | `fairlead guard check --staged` | each staged file, at HEAD and in the index | a finding the staged change adds |
| push | `fairlead guard check --push` | the branch's migrations against the base fetched now, and the [`[pr]` rules](pr.md) | a migration number the base took since, or a `[pr]` rule this machine can check |

The check and commit stages also run the migration rules and the external rules configured for them.

*Since 0.18.0:* the [secret-path rule](#secret-paths) is on with no config, so
a commit may not add a file named like a secret even in a repository that
configured nothing else. For a stack the test planner doesn't read,
[`fairlead init --profile guard`](install.md#the-guard-only) writes a config
with only the guard.

## Rules

Every preset is off until configured, and each one names the files it reads.
The secret-path rule is the one exception: it's on by default.

```toml
[guard]
baseline = "fairlead-baseline.json"   # the default
exclude = ["vendor/**"]               # tracked files no rule reads
findings = "added"                    # the default; "all" counts every finding in a touched file
on_finding = "deny"                   # the default; "warn" shows the findings and lets the commit through
events = "local"                      # the default; "off" records nothing

[guard.size]
files = ["src/**/*.{ts,tsx}"]
exclude = ["src/generated/**"]
file_lines = 1000                     # a file over this many lines is a finding
function_lines = 120                  # a function over this many of its own lines
ratchet = true                        # the default; false fails on any finding

[guard.cite]
file-length = "style guide, section 6"   # appended to that rule's messages
```

A finding prints as `file:line rule: message`, with the rule's `cite` after it
when there is one.

| Rule | Preset | Finds |
| --- | --- | --- |
| `file-length` | `guard.size` | A file over `file_lines` lines. A trailing newline doesn't start a line. |
| `function-length` | `guard.size` | A function over `function_lines` of its own lines. |
| `block-length` | `guard.comments` | A comment block longer than its context allows. |
| `density` | `guard.comments` | Comment lines over a share of comment and code lines. |
| `history` | `guard.comments` | A date, a name, a narrative phrase, or a measurement beside "measured". |
| `item-code` | `guard.comments` | A ticket or item reference outside the pointer form. |
| `agent-instruction` | `guard.comments` | A comment that addresses its next editor. |
| `block-marker` | `guard.comments` | A continuation line of a multi-line `/* */` that doesn't start with `*`. |
| `test-file-name` | `guard.test_names` | A test file whose name doesn't match `file`. |
| `test-title` | `guard.test_names` | A test title that matches `titles_without`. |
| `citation` | `guard.citations` | A pointer in a comment that names no heading in `headings_in`. |
| `migration-edit` | `guard.migrations` | A change, move or deletion of a migration that exists at the base. |
| `migration-prefix` | `guard.migrations` | Two migrations with the same leading number, or one the base took since the branch was cut. |
| `secret-path` | `guard.paths`, on by default | A commit adding a file named like a secret. |
| `gitleaks`, or your `id` | `guard.external` with `preset = "gitleaks"` | A likely secret in what a file says, as gitleaks finds it. |
| your `id` | `guard.external` | Whatever the command reports. |

## Function length

A function's own lines run from its first line to its last, minus the lines of
the functions directly nested in it, so a long callback is charged to itself
and not to every function around it. Declarations, expressions, arrows,
methods, constructors, getters, setters and generators all count, and a
function starts at an `export` or decorator in front of it. A callback passed
straight to a test hook isn't measured itself, only what it nests; the hooks
are `test_hooks`, by default `describe`, `test`, `it` and the `before` and
`after` hooks, found through chains such as `it.each([...])(...)` and
`test.only(...)`. JavaScript and TypeScript only, from a syntax tree.

## Comments

```toml
[guard.comments]
files = ["**/*.{ts,tsx,sql,yml}"]
tests = ["**/*.test.ts"]                  # take the test limits
migrations = ["db/migrations/*.sql"]      # one-line header, no density limit
block_length = { source = 8, test = 10, header = 12, inline = 2, migration = 1 }
density = { source = 0.25, test = 0.20 }
history = { dates = true, names = ["Ada"], phrases = ["used to", "no longer"], measured = true }
item_codes = { pattern = '(?-u:\b)[A-Z]+-[0-9]+(?-u:\b)', pointer = true }
agent_phrases = ['(?i)(?-u:\b)you must(?-u:\b)']
block_marker = true
ratchet = false                           # the default: any finding fails
```

The comment syntax comes from the extension: `//` and `/* */` for JavaScript
and TypeScript, `--` for SQL, `#` for YAML, TOML and shell.

- **Blocks.** A block is a run of lines that are comments once trimmed, block
  comments included. Its context is the first that has a limit: `migration`,
  `inline` (its first line is indented and the nearest non-blank line above is
  code), `header` (it starts on line 1), `test`, then `source`.
- **What a comment says** is read from its flattened text: each line's marker
  stripped and whitespace collapsed, so a phrase split across a wrap still
  matches. Names and phrases match as whole words; phrases in any case. A
  date is one from 2000 to 2099 written `YYYY-MM-DD`. *Since 0.24.0:* "is used to
  sign" says what a thing is for, so `used to` after a form of "to be" isn't
  a finding; neither is "no longer than", nor a date given as a sample: in quotes, or after "such
  as", "e.g." or "like".
- **Comments after code**, such as `x() // why`, are found from the syntax tree,
  so `//` in a string, a template or JSX text is never taken for one. They're
  checked for what they say, and don't count as blocks or towards density.
- **The pointer form**: with `pointer = true`, references are allowed as
  `(ABC-1)` or `(ABC-1, ABC-2)` followed by a full stop or the end of the
  comment. Each other reference is a finding, once per comment.
- **Patterns** are Rust regular expressions, where `\b` and `\d` are Unicode
  aware. Write `(?-u:\b)` and `[0-9]` for the ASCII behaviour most other
  linters have, and `(?i)` for any case.

## Test names

```toml
[guard.test_names]
files = ["test/**/*.test.ts"]
file = '^[a-z0-9]+(-[a-z0-9]+)*\.test\.ts$'   # the file's name must match
titles_without = '(?-u:\b)[A-Z]+-[0-9]+(?-u:\b)'  # no title may match
title_calls = ["describe", "test", "it"]        # the default
```

A title is the first argument of a title call, found through chains such as
`it.only(...)`, when it's a string or a template with no `${...}`.

## Citations

```toml
[guard.citations]
files = ["src/**"]
pattern = '\((?P<code>[A-Z]+-[0-9]+)\)'   # a pointer; the name is the `code` group
headings_in = "docs/decisions.md"
```

Each pointer in a comment, a block or after code, has to name a heading in the
Markdown file: a heading names the first word of its text, so `## ABC-12: why`
names `ABC-12`. The file is read once per run, from the working tree.

## Migrations

```toml
[guard.migrations]
files = ["db/migrations/*.sql"]
immutable = true                         # the default
base = "origin/main"                     # optional
unique_prefix = { allow = [["089_a.sql", "089_b.sql"]] }
```

A database that ran a migration won't run it again, so once a migration exists
it may not change, move or go. "Exists" means present at the base: the merge
base with `base` when it's set. Without it, the commit stage compares with HEAD
and the check stage needs `--base REV`, and says so. At the commit stage a base
that can't be found, before the first commit or with the ref not fetched,
falls back to HEAD. `unique_prefix` makes each
file's leading number unique, apart from the listed groups; the commit stage
fails only on a number the commit newly shares.

*Since 0.18.0:* a number is taken when another branch has already landed it.
Two agents working at once each pick the next free number on their own
branch, and the commit stage can't see the other's until the base is
fetched. `fetch = true` fetches the base before comparing:

```toml
[guard.migrations]
files = ["db/migrations/*.sql"]
base = "origin/main"
unique_prefix = {}
fetch = true
```

At a push, `fairlead guard check --push` always fetches. At a commit it
fetches when the last fetch of that remote is more than ten minutes old, so
a run of commits costs one fetch. A fetch gets 3 seconds; one that fails or
takes longer prints a line and the local ref is used, so working offline
never blocks a commit. A base whose remote isn't configured isn't fetched.
A number the base took prints as `migration-prefix: shares its number 002
with 002_theirs.sql on origin/main; renumber it after the newest there`.
`hooks install` adds the push stage to `lefthook.yml` as `fairlead-push`
when `fetch` is set or there are [`[pr]` rules](pr.md), and takes it out
when neither is.

Open pull requests aren't read: that would cost a GitHub API call per open
pull request at every commit or push, and the fetch at a push, with CI's
check on the merge commit, already catches a number taken by a change that
landed. Two pull requests that both wait unmerged with the same number are
caught when the second one rebases.

*Since 0.19.1:* a repository with no remote yet has no `guard.migrations.base` to compare with. `guard check` then says so in a note and checks the rest, where it used to stop on git's own error; a base named with `--base` that isn't in the repository is still an error, and says to fetch it or point the rule at a branch that is there.

## Secret paths

*Since 0.18.0:* a commit may not add a file whose name says it holds a
secret: a keystore, a private key, an env file, a provisioning profile.
gitleaks reads what files say; this rule reads names, so it also catches a
binary keystore no content scanner can read. It's on with no config:

| Denied | Allowed |
| --- | --- |
| `**/*.jks`, `**/*.keystore`, `**/*.p12`, `**/*.pem`, `**/*.key`, `**/.env`, `**/.env.*`, `**/key.txt`, `**/client_secret*`, `**/*.mobileprovision` | `**/.env.example`, `.env.sample`, `.env.template`, `.env.test`, `.env.testing`, `.env.ci`, `.env.dist`, `**/*.example`, `**/*.pub`, `**/*.pub.pem` |

```toml
[guard.paths]
deny = ["**/*.sqlite"]            # added to the built-in list
allow = ["config/dev.key"]        # a match that's fine to commit
fixtures = { replace = ["fixtures"] }   # folders whose matches only warn
ratchet = true                    # tracked matches held at the baseline
```

`deny`, `allow` and `fixtures` add to the built-in lists, as other config
lists do; `{ replace = [...] }` replaces one, and `{ replace = [] }` empties
it. `guard.paths = false`, or `enabled = false` in the table, turns the rule
off.

At the commit stage a file fails when the commit adds it, copies it, or
renames a file into a denied name; editing or renaming a file that already
had such a name doesn't, since the commit didn't put it there. A match under
a fixtures folder (`test`, `tests`, `fixtures`, `testdata`, `__tests__` or
`spec`, by default) is printed as a warning and never fails. The message says
to keep the file out of git (`.gitignore` and `git rm --cached`) or list it
under `allow`.

At the check stage, files already tracked are warnings until `ratchet` is
set: a repository upgrading with a committed `.env` sees it and stays green.
`ratchet = true` holds them at the [baseline](#the-ratchet), so a new one
fails; `ratchet = false` fails on every one. The rule alone doesn't make a
check stage run: with nothing else configured, `guard check` still says no
rules are configured, and the commit stage is where the rule fails. A
tracked secret stays in history after its file is removed, so rotate it.

The write hook doesn't run this rule: an agent writing `.env` locally is
fine, and the commit is where it would leave the machine.

## Commands

```toml
[[guard.commands]]
match = '(^|\s)git push --force(\s|$)'
reason = "Open a pull request instead; a forced push rewrites what others have."
```

A shell command an agent may not run, with the reason it's told. The write
stage's hook reads these; the check and commit stages don't run commands.
`match` is a regex over the whole command line, so it also finds a command
inside `a && b`, `a; b` or a pipe. *Since 0.24.0:* the line is also read with
git's own options taken out, so a rule about `git push` finds
`git -C dir push` and `git -c key=value push`.

*Since 0.8.0:* `unless` lets a matched command through when it also matches,
since a regex here can't say "without this flag" (there is no lookahead).
`config check` checks it as it checks `match`. This rule makes an agent open
its pull request as a draft, which [`fairlead next`](receipt.md#next) also
tells it to do, so a CI that runs only fast checks on a draft holds the rest
until the change is ready:

```toml
[[guard.commands]]
match = '\bgh\s+pr\s+create\b'
unless = '\bgh\s+pr\s+create\b[^;&|\n]*\s(--draft|-d)([\s;&|]|$)'
reason = "Open the pull request as a draft: gh pr create --draft. Mark it ready after fairlead done passes: gh pr ready."
```

`unless` reads the same whole line, so it ties the flag to the `gh pr create`
part: `[^;&|\n]*` stops at the next command. `git push && gh pr create --draft`
and `gh pr create -d` go through; `gh pr create --title x`, and
`gh pr create --fill && git branch -d old`, are denied. It isn't on by default.

## External rules

```toml
[[guard.external]]
id = "design-lint"
command = ["npm", "run", "lint:design"]
stages = ["check"]                        # the default; also "commit"
ratchet = false                           # the default
```

Any tool that prints findings as `file:line message` or `file:line:column
message`, one per line, becomes a rule with your `id`; other lines are ignored.
A tool that exits non-zero and prints no findings fails the check, since it
couldn't run. *Since 0.24.0:* a path is read from the project root, absolute or
not, and a tool that exits non-zero while every finding it prints names a file
that isn't there fails the check too, saying which file: a linter run from a
subfolder prints paths Fairlead can't place. Findings in files git doesn't
track are counted in a note. At the check stage the command runs as written. At the commit
stage `{files}` expands to the staged files and every finding in them counts,
since there's no before side to compare with, unless the rule says
`diff = true` (below). `write` isn't a stage an external rule can run at:
when the hook runs, the file isn't written yet.

### Before and after

*Since 0.18.0:* a linter adopted on an old codebase reports thousands of
findings nobody will fix in one change. `diff = true` fails only on the
findings the change adds:

```toml
[[guard.external]]
id = "lint"
command = ["npx", "eslint", "--format", "unix", "{files}"]
stages = ["commit", "check"]
diff = true
```

- **Where.** At the commit stage the base is HEAD and the files are the
  staged ones. At the check stage the base is the merge base with `--base`,
  and `fairlead done` passes its plan's merge base when a diff rule exists.
  `guard check` with no `--base` leaves a diff rule out with a note.
- **How.** The command runs on the head; when it finds anything, it runs
  again in a temporary worktree of the base (`git worktree add --detach`,
  with hooks off), removed afterwards, on an error too. A finding counts
  only when the base has fewer findings in the same file with the same
  message, numbers in it taken out and spaces collapsed, so code that moved
  to other lines isn't new, and a renamed file is read as its old name.
- **Cheap with `{files}`.** A command that takes `{files}` runs on the
  changed files only, on both sides, and the base worktree holds just those
  files and the files beside them and in each folder above, where a linter's
  config lives; the repository's ignored top-level folders, such as
  `node_modules`, are linked in (not on Windows), so the tool finds what was
  installed. Without `{files}` the base worktree is the whole tree, and the
  tool runs over all of it. With `{files}`, a finding the change causes in a
  file it didn't touch isn't seen; leave `{files}` out for a typechecker.
- **When the base can't run.** A base the tool fails on, or one that can't
  be checked out, is a note, and every finding on the head counts.
- `diff` doesn't go with a `preset` or with `ratchet`, which keep old
  findings out their own ways; `config check` says so.

### gitleaks

*Since 0.18.0:* [gitleaks](https://github.com/gitleaks/gitleaks) finds secrets
in what files say. Fairlead runs it and reads its report; it doesn't detect
secrets itself.

```toml
[[guard.external]]
preset = "gitleaks"
# id = "secrets"                # the rule id; "gitleaks" by default
# stages = ["commit"]           # commit and check by default
```

A preset needs no `command`, and `config check` refuses a rule with both or
neither. At the commit stage it runs `gitleaks git --pre-commit --staged`; at
the check stage `gitleaks dir .`, keeping findings in tracked files. Both run
with `--redact`, and Fairlead reads only the file, line, rule and fingerprint
from the report, so a secret's value never reaches a message or the event
log:

```text
config/app.yml:12 gitleaks: generic-api-key: a likely secret (value not shown); remove it and rotate it, or add `config/app.yml:generic-api-key:12` to .gitleaksignore
```

A finding gitleaks reports wrongly goes in `.gitleaksignore` by that
fingerprint, and gitleaks' own `.gitleaks.toml` tunes its rules. It needs
gitleaks 8.19 or later. When gitleaks isn't installed, the stage prints
`gitleaks not installed; secret content not scanned` once and passes, so a
teammate without it isn't blocked; `doctor` says which version it found, or
that there's none. A command of your own that's missing still fails.
`gitleaks dir` reads every file under the root, ignored ones included, so a
large ignored build folder slows the check stage; list it under
`[allowlist] paths` in `.gitleaks.toml`.

## The write hook

```bash
fairlead hooks install         # the Claude Code hooks, and the git hook if lefthook is set up
fairlead hooks install --git   # only the git hook, making lefthook.yml if there's none
fairlead hooks install --codex # the same hooks for Codex, in .codex/hooks.json
fairlead hooks install --gemini # the same hooks for Gemini CLI, in .gemini/settings.json
fairlead hooks status          # where each is, and whether uninstall can restore the file exactly
fairlead hooks uninstall       # take them out again
fairlead doctor                # the hooks, the binary on the PATH, and what the event log recorded
```

`hooks install` adds four Claude Code hooks:

| Hook | Runs | Does |
|---|---|---|
| `PreToolUse` | `fairlead guard hook` | The write stage below: denies an edit that breaks a rule, or adds a note |
| `PostToolUse` | `fairlead guard nudge` | Once per session, after an edit made with no brief, says how to get one ([The brief](brief.md#the-note-after-an-edit)); off with `brief.nudge = false`. *Since 0.8.0:* after an edit, names the routed skill for the file once per session, and records a skill the agent loads ([Skills](skills.md#while-the-agent-works)) |
| `Stop` | `fairlead guard stop` | Sends the agent back while the tree it leaves hasn't passed `fairlead done` ([The Stop hook](done.md#the-stop-hook)); off with `done.on_stop = "off"` |
| `SessionStart` | `fairlead resume --hook` | *Since 0.8.0:* starts a session with where the last one on the branch stopped: the last brief, what changed, the gate and `next` ([The SessionStart hook](context.md#the-sessionstart-hook)); off with `brief.resume = false` |

The hooks go where `hooks.claude` says: `"shared"` (the default) is the
committed `.claude/settings.json`, so everyone who clones the repository and
every agent session is guarded; `"local"` is `.claude/settings.local.json`,
for you alone. `--shared` and `--local` choose for one run. The write hook
runs on `Edit`, `Write` and `MultiEdit`, and on `Bash` too when there are
`[[guard.commands]]`. Where `fairlead` isn't installed the hooks do nothing,
so a teammate without it can still work.

When `package.json` lists Fairlead as a dependency, install writes hooks that
run the project's own copy rather than one on the PATH, which a package
install doesn't provide. The Claude Code hook calls the binary the npm package
unpacked, `node_modules/fairlead/node_modules/.bin_real/fairlead`, and falls
back to the package runner the lockfile names (`bun x`, `pnpm exec`, `yarn`,
else `npx --no-install`), which costs that runner's start-up on every edit.
The lefthook entry runs through the same runner. The npm package unpacks the
binary in a `postinstall` script run with `node`; where that script isn't
allowed to run, or there's no `node`, the runner fetches it on first use.

Before an edit, the hook works out what the file would hold and lints it
with the same presets as the other stages. When the edit adds a finding it
denies the edit, and the agent reads the findings as the reason, fixes them
and writes again. With `on_finding = "warn"` it lets the edit through and
passes the findings to the agent as a note instead. It never answers
"allow", which would also skip your own permission prompt. An edit to a
migration that already exists is denied outright. To tell which exist
without starting `git`, the hook reads HEAD's commit from the ref files and
keeps the paths under the migration directories for it in
`.git/fairlead/head-paths/`, for the last four commits; `guard check` and
the commit stage fill it for the current HEAD, and the hook fills it with
one `git ls-tree` when HEAD has moved since.

The hook lets a call go ahead, and says so in the event log, when it can't
decide: the edit's old text isn't in the file or occurs more than once, the
tool input has a shape it doesn't know, the file is outside the project, binary
or over 256 KB, the version floor or `[guard]` has a problem, or it runs
out of its own time, `guard.budget_ms` (40 by default). *Since 0.24.0:* when
`[guard]` has a problem, every call carries a note that the guard is off and
why, since until then no rule checks anything. That budget is the guard's own, far
shorter than the agent's hook timeout, and it counts from the hook's start,
loading the config included, since that is time the agent waits. So the hook
validates only the floor and `[guard]`, the parts it reads: a broken graph
edge or quarantine pattern is for `fairlead config check` to report, and no
longer switches the write guard off. A call over the budget is let through
unchecked and logged as `timed_out`. The check and
commit stages still catch whatever it lets through.

*Since 0.24.0:* no stage calls a file clean that it didn't read. A byte that
isn't UTF-8 is replaced and the rest of the file is checked, UTF-16 is decoded,
and only binary data, told by a NUL byte as git tells it, is left out. At the
check stage a table whose `files` match no tracked file fails, since a
misspelled glob checks nothing; a repository with no code yet passes.

Install keeps a manifest in `.git/fairlead/backups/` with the settings file's
original bytes and the bytes it wrote. Installing twice changes nothing.
Uninstall puts the original back byte for byte when nobody changed the file
since; otherwise it removes only Fairlead's entries, keeps everything else,
and says the formatting may differ. On a fresh clone, where there's no
manifest, it removes the entries by their command.

### Codex

*Since 0.7.0:* `fairlead hooks install --codex` writes the same hooks to
`.codex/hooks.json`, which Codex reads in the same shape (*since 0.11.0:*
`SessionStart` included); `status` and
`uninstall` take `--codex` too. Codex edits files with one tool,
`apply_patch`, whose patch can add, change, move or delete several files at
once. The write hook reads the patch the way Codex applies it, lints each
file as the patch would leave it, and answers with one deny that lists every
finding. Moving or deleting a migration that already exists is denied, as
editing one is. A patch typed into the shell as `apply_patch <<'EOF'` is read
the same way. A patch that doesn't parse, or whose lines aren't in the file,
goes ahead: Codex refuses it on its own.

Codex starts a hook in the session's directory, so the Codex entries change
to the repository's root first. It runs a project's hooks only once you trust
the project and approve them: it asks when it starts, and `/hooks` in Codex
lists them.

### Gemini CLI

*Since 0.7.0:* `fairlead hooks install --gemini` merges the same hooks
(*since 0.11.0:* `SessionStart` included) into `.gemini/settings.json`, under Gemini CLI's names for the moments:
`BeforeTool` for the write stage, `AfterTool` for the brief nudge and
`AfterAgent` for the Stop hook, which sends the agent back with its reason
as a new prompt. Its timeouts are in milliseconds, and the edit matcher is
`write_file|replace`; `run_shell_command` stands for `Bash` when there are
`[[guard.commands]]`. The write hook reads `write_file` as a write and
`replace` as an edit (`allow_multiple` as `replace_all`), and answers a
`BeforeTool` call in Gemini CLI's shape: a top-level `decision` and
`reason`. Gemini CLI has no way for a hook to add a note for the agent
before a tool runs, so with `on_finding = "warn"` the findings are shown to
you as a system message instead. It runs a project's hooks only in a folder
you trust, and warns once when it first sees them.

## The git hook

The commit stage runs through [lefthook](https://github.com/evilmartians/lefthook):
install adds a `fairlead-guard` command running `fairlead guard check --staged`
(through the package runner where Fairlead is a package dependency)
to `pre-commit` in `lefthook.yml` (or `lefthook.yaml`, `.lefthook.yml`,
`.lefthook.yaml`, whichever is there). *Since 0.18.0:* with
`guard.migrations.fetch` or [`[pr]` rules](pr.md), it also adds
`fairlead-push` to `pre-push`. *Since 0.18.0:* it runs `fairlead done --pre-push`, the plan and then the push checks ([Before a push](done.md#before-a-push)), and `hooks install --git` moves an entry that runs `fairlead guard check --push` onto it; `done.pre_push = true` adds it without either. It adds lines at the indentation around
them, under `commands`, or as an item where the config uses `jobs`, and never
rewrites the rest, so comments and layout stay. A `pre-commit` or `commands`
written on one line (`pre-commit: {}`) is refused, to be added by hand.

Without `--git`, install adds the git hook only where a lefthook config already
exists. lefthook runs the command once `lefthook install` has put it in
`.git/hooks`; `status` and `doctor` say when it hasn't. Uninstall restores the
file byte for byte when nobody changed it since, else removes the two lines
and any `commands`, `jobs` or `pre-commit` they leave empty, and a config
install made is removed.

## Doctor

`fairlead doctor` reads the event log and reports the newest 500 write-hook
calls by decision, the rules that denied, the hook's p50 and p95 time, any
calls that ran out of time or hit an error, and the commit stage's runs.
*Since 0.18.0:* a call over the budget reads `1 call(s) ran past the 40 ms
budget (guard.budget_ms) and let the edit through`, and the latency line adds
how long loading the config took at the median, so a slow config shows as
one. With the gitleaks preset it prints `gitleaks: 8.24.3, for gitleaks`, or
that gitleaks is missing or too old. It
also says where each hook is installed, whether lefthook will run the git one,
and whether `fairlead` is on the PATH, since the hooks call it by name, or
that they run the project's own copy.

## Checking the guard against your linter

When the guard replaces a linter you already run, check that the two agree
before you switch:

```bash
your-linter --list > theirs.txt                 # one finding per line: file:line rule
fairlead guard compare theirs.txt               # fails on any difference
fairlead guard compare theirs.txt --map max-lines=file-length --rules file-length
```

`compare` reads `file:line rule`, with an optional `:column` and anything after
the rule, and matches findings on file, line and rule, so the wording of
messages doesn't matter. `--map` renames the other linter's rules to
Fairlead's, and `--rules` compares only the ones named. It lists up to 20
findings each side has that the other doesn't.

`fairlead guard bench --since REV` replays your history through the write
hook: for each commit since `REV` on HEAD's first-parent line (a merge counts
as the change it brought in), it sends each changed file the guard reads to
`fairlead guard hook` as a write, in a temporary worktree with today's config.
It reports the edits, p50, p95 and the slowest wall time, process start
included, and what the hook decided. `--limit` stops after that many edits
(200 by default), and `--p95-under MS` fails when p95 is over it. The main
event log is left alone.

## The ratchet

A ratcheted rule is for debt you already have: it fails only when a file has
more findings of that rule than the baseline allows.

```bash
fairlead guard check --write-baseline   # record today's counts
fairlead guard check                    # fails if any file/rule count rises
fairlead guard check --list             # every finding, held or not
```

The baseline is a JSON file of counts by file and rule, meant to be committed.
A count can fall freely; the check says when one did, and `--write-baseline`
lowers the file to match. Counts for a rule that is no longer ratcheted, or no
longer configured, are ignored.

## Only what a change adds

The commit stage judges a change by what it adds, so fixing one line in a file
with an old finding isn't blocked by it; the check stage still reports it.
Each staged file is linted as it is at HEAD and as it is in the index, never
the working tree, and the two lists are compared:

- Most findings compare by rule, message and what they're about (a comment's
  text, a function's name), never by line, so a finding that only moved isn't
  new and a second identical one is.
- A measured finding, such as a long file, is new when the thing crosses its
  limit or grows while over it. Editing inside a long file without making it
  longer is never a finding.

A renamed file is compared with its old self, and before the first commit
everything staged is new.

`findings = "all"` makes a file you touch pass every rule instead: the commit stage
fails on any finding in a staged file, old or new. It suits a codebase with no
debt to carry; the default suits one that has some.

`on_finding = "warn"` lets the commit through and shows the findings instead of
stopping it. The check stage still fails on them in CI.

## Event log

Each write-stage and commit-stage run appends one line to
`.git/fairlead/events.jsonl`, inside the git directory so it's never
committed. Every worktree of the repository writes to that one log, the
main checkout's, so a session in a linked worktree counts in
`doctor --score` and `insights` and its events outlive the worktree. A log a
worktree kept before 0.11 is still read, merged in by time, until the
worktree is removed:

```json
{"at":"2026-09-26T19:04:11.221Z","stage":"commit","files":3,"decision":"deny","rules":["file-length"],"added":1,"ms":7.4,"fairlead":"0.4.0"}
```

It holds rule ids, paths, counts, decisions and timings, and never file
contents, comment text, commands, reasons or error messages, since any of
those can quote code. The log moves aside at 5 MB, keeping one old file.
Writing to it never fails a check, and `events = "off"` turns it off.
