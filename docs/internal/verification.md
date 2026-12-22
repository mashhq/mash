# Correctness checks

Mash combines bounded [protocol models](../../protocol/README.md), tests
against real storage, targeted failure regressions, and focused mutation audits.
Each checks a different claim; none proves the whole distributed system correct.

The entry points are:

| Check | Command | Setup |
| --- | --- | --- |
| Bounded protocol exploration | `just protocol-check` | Explicit `just protocol-tools` installation |
| Revision/freshness mutation audit | `just mutation-check` | Explicit `just mutation-tools` installation |
| Dashboard service auth/schema audit | `just mutation-services` | Explicit `just mutation-tools` installation |
| Visual baselines of the dashboard and the site | `bash tools/visual.sh` | Podman or Docker, and `node_modules` in `dashboard/` and `site/` |
| The service without containers, end to end | `just native-check` | Network access to GitHub and PyPI; it builds `mash` and `mash-server` itself |

Mutation audits remain explicit because they rebuild and retest each variant.
On Xenia the just recipes use `agent-test` for heavy work. No check installs
embedding models or uses production backend data.

## Fast loops

### Test selection in the merge queue

The required workflows select checks from the merge candidate's changed
paths. A change limited to the Python connector canary harness and its VS Code
fixture runs the focused connector canary tooling job. Unclassified files
still select every area. The required CI check verifies that every selected
required job ran successfully.

The connector SDK and desktop checks require Linux and Windows for merges.
Their macOS ARM64 jobs run the same tests on eligible candidates and report
their own results. They can still be queued or fail when the candidate merges.
This keeps hosted macOS runner shortages from holding the merge queue open.

The CI test selection adviser proposes suites for the same merge candidate
in a separate, read-only agentic workflow. The audit compares its proposal with
actual results by commit SHA and lists omitted suites with failures in the job
summary. Suites with missing or unfinished evidence are marked unobserved.
These reports carry no merge permissions and have no effect on required
checks. Use `gh workflow run ci-test-selection-adviser.lock.yml -f
ci_run=RUN_ID` on main to replay a merge-queue CI run, and the audit's manual
dispatch with the adviser run ID to refresh a comparison.

Two commands in `dashboard/` run only the tests a change can affect. They are
for the edit loop; neither replaces the checks before a change lands.

```bash
pnpm test:changed    # Vitest: the unit tests that import what changed since origin/main
pnpm e2e:affected    # Playwright: the browser specs for the pages that changed
```

On Xenia run the second through `agent-test` (`agent-test pnpm e2e:affected`),
as for any browser run. Both compare with `origin/main` and count uncommitted
and untracked files. `pnpm e2e:affected --base HEAD~1` compares with another
revision, `pnpm e2e:affected src/components/MemoryRow.svelte` answers for
named files instead, and anything after `--` goes to Playwright
(`-- --headed`). Without `--run`, `python3 tools/affected_tests.py` prints the
selection and the reason for each file and runs nothing.

Vitest follows imports from each test, so `test:changed` needs no upkeep. The
browser specs drive the running dashboard and import none of its code, so
nothing can be read from them. `tools/affected_tests.py` joins two things
instead: the import graph of `dashboard/src` (every `import`, `export … from`
and stylesheet `@import`), and `dashboard/e2e/affected.json`, which states the
component each route mounts and the routes each spec visits. A changed file
selects the specs that visit a route whose component imports it, directly or
through other files.

| Change | Selects |
| --- | --- |
| A spec | That spec |
| A file some routes import | The specs that visit those routes |
| A shared foundation (`everything` in `affected.json`): `src/theme/`, the top-level stylesheets, `App.svelte`, `main.ts`, the rail, top bar and its search, the assistant's button, `src/lib/components/` (the kit and the icon), `lib/api.ts`, `lib/route*`, `src/demo/`, `package.json`, the lockfile, the Playwright, Vite, Svelte and TypeScript configuration, `index.html`, `public/`, the specs' shared helpers and `affected.json` itself | Every spec |
| A file the shell imports (the rail and top bar reach about forty files under `src/lib`, `queries.ts` among them) | Every spec |
| A file no mapped route imports, a spec missing from `affected.json`, an import that resolves to no file, or anything else the tool cannot place | Every spec, with the reason printed |
| A unit test, a `*.live.ts` check, `README.md`, the Biome and shadcn configuration | Nothing |
| A file outside `dashboard/` | Nothing: the specs answer every API call themselves |

Measured on Xenia on 2026-11-26, one file changed each time, against the whole
suite of 225 tests in 32 specs:

| Changed file | Specs | Tests | Time |
| --- | --- | --- | --- |
| The whole suite (`pnpm test:browser`) | 32 | 225 | 5.8 to 7.2 min |
| `src/components/MemoryRow.svelte` | 16 | 131 | 3.0 min |
| `src/components/SearchRow.svelte` | 11 | 94 | 2.2 min |
| `src/components/ServiceRows.svelte` | 7 | 40 | 1.3 min |
| `src/theme/tokens.css` | 32 | 225 | 7.2 min |
| `e2e/quick.spec.ts` | 1 | 13 | 26 s |

The machine was busy with other sessions' tests, so the times are slower than
an idle run and comparable only with each other. Of the 227 source files, 128
select part of the suite (ten specs at the median) and the rest select all of
it.

The whole suite is still required:

- before landing a change that the table says selects every spec. The command
  runs the whole suite for those by itself, so this only means: do not skip it;
- before landing a change to a spec's routes that `affected.json` does not
  yet describe;
- always in CI. `frontends.yml` runs every spec, in four shards, on every push
  to `main` and every pull request that touches `dashboard/`, whatever this
  selection says. The selection is never used there.

`tools/pre-push.sh` runs no browser spec, selected or not.

### What an iteration runs

Browser runs, not compilation, take most of an agent's time on a dashboard
change: in one measured chart change, 20 of its 40 minutes of waiting were
Playwright and visual runs. The merge queue repeats all of them, so locally:

- While editing, run the spec you are changing alone
  (`agent-test pnpm exec playwright test e2e/usage.spec.ts -g brush`), and
  `pnpm e2e:affected` once when the change is done.
- Repeat a test (`--repeat-each`) only when you wrote or changed its waiting,
  or are fixing it as flaky, and then that test alone (`-g`). Ten repeats
  check a new wait; a flake fix needs more, with the count stated.
- Take visual pictures once, at the end, for the pictures the change can
  affect (`bash tools/visual.sh dashboard -- -g NAME`, or
  `-- --project stories -g NAME` for stories). `visual.yml` compares every
  picture in the queue.
- A spec that already fails on `origin/main` is not yours to chase within the
  change: confirm it fails there, say so and file it in Beads.

After a rebase, verify again only what the rebase changed. The commits it
brought in already passed the merge queue's checks on `main`, and the queue
runs every broad suite again on the rebased branch, so locally:

- Run formatting and workspace Clippy. `just iterate` runs both, Clippy over
  the whole workspace whatever `--package` names, alongside the tests below.
- Run the tests that touch the files the rebase changed and the branch also
  changes. `tools/worktree.sh land` prints them after its rebase, with the
  command that lists everything `main` changed since the branch's previous
  base; by hand, `git diff --name-only OLD_BASE origin/main` lists the same.
  Choose tests as for the change itself: `just iterate 'test(...)'` for Rust,
  `pnpm test:changed` and `pnpm e2e:affected` for the dashboard.
- Leave the PostgreSQL and Qdrant suites, the whole browser suite and the
  visual comparisons to the merge queue, unless the rebase changed what they
  cover in a file the branch changes too. A rejection names the failed check;
  fix that one and land again.

Generated contract files are not re-verified by hand: `land` regenerates the
ones both sides changed and commits them (see "Generated files in a rebase"
in [development](development.md#generated-files-in-a-rebase)), and the
pre-push check it runs compares the history skill and the server's contract.

### Keeping `affected.json` true

The file is reviewed by hand, and the selection is only as good as it is.

- **A new spec** must be added under `specs` with every route it reaches, by
  address (`goto("/#/services")`) or by clicking through to it. Until then
  `tools/test_affected_tests.py` fails and every selection is the whole suite.
- **A spec that starts visiting another route** needs that route added. No
  test can see this, so check it when reviewing a spec change. Listing a route
  too many only costs time; a missing one skips the spec when it matters.
- **A new route** needs an entry under `routes` naming the components
  `App.svelte` mounts for it; a test compares the list with the router's.
  `assistant` and `sign-in` are not addresses: they stand for the assistant's
  panel and the sign-in screen, which `App.svelte` mounts outside the router.
- **A component `App.svelte` mounts on every page** belongs under `shell`, and
  under `everything` if its own change should select every spec.
- Names under `everything` and `ignored` are patterns in which `*` also
  crosses directories.

The first version was taken from a run of the suite that recorded, for each
spec, the addresses the page went to and the source files whose code ran, and
then checked that changing any file a spec had run would select that spec.
Routes reached only by clicking came from that run, not from reading the
specs.

### Browser specs in several worktrees

The browser specs of each checkout serve the dashboard (or the site) on a port
of their own, derived from the checkout's path: 42000 to 42999 for the
dashboard, 43000 to 43999 for the site. Their results go to the package's own
`test-results/`. Two worktrees can therefore run their specs at the same time.
Should two paths come out on the same port, the second run stops with "is
already used"; set `MASH_DASHBOARD_E2E_PORT` or `MASH_SITE_E2E_PORT` to
another. `MASH_BROWSER_ARTIFACTS` puts the dashboard's results elsewhere.

### Ending a spec's routes

A fixture that answers requests registers its route with `route` from
`dashboard/e2e/routes.ts`, and the specs that use it import `test` from there
too: at the end of a passing test it lets the routes finish answering before
the page closes, where a handler still reading the page would otherwise fail
with "Test ended". A spec that must stop answering mid-test calls
`endRouting(page)`. Never use `page.unrouteAll({ behavior: "wait" })`: with
two handlers still answering, Playwright 1.64 switches interception off when
the first returns, sends the other request to the network and fails its
`route.fulfill` with "Route is already handled!". `endRouting` waits for every
tracked handler and every request one took, then removes the routes while one
that matches nothing keeps interception on.

## Tests and your own usage log

No test writes `~/.mash/usage.sqlite3`, the log of what you and your agents
did with Mash. Two rules keep it so, and each has a test that fails when it is
broken.

- **A test that calls the library records only beside a configuration it
  names.** The log in Mash's own directory is written by the `mash` program
  alone, which claims it as it starts (`usage::claim_home_log`, called from
  `mash_cli::main_entry`). Any other process that falls back to the default
  configuration, as a dashboard or MCP test built with `Paths::default()`
  does, records nothing, and `forget`, `clear` and the on/off setting find no
  log there. `usage::location_tests` runs those calls in a child process whose
  home is a temporary directory and requires that directory to stay empty.
- **A test that starts `mash` starts it with the log off.** The CLI contract
  tests start the real program, which does claim the log, so they build every
  command with `mash_command()` or `mash_process()` from
  `cli/tests/support.rs`, which set `MASH_USAGE=0`.
  `every_test_starts_mash_with_its_usage_log_off` refuses any other way of
  naming the built program in `cli/tests`.

To test recording itself, name a configuration in a temporary directory and
read the log beside it; when starting the program, also remove `MASH_USAGE`
and give it a temporary `HOME`, as `cli/tests/usage.rs` does.

These rules cover the usage log only, the one file a call writes without
being asked to. A test that names no configuration, or starts `mash` without a
`HOME` of its own, still reads what the default locations hold: the default
configuration, `~/.mash/service/.env`, the installed models' list and the
agents' own folders. Give a new fixture a configuration and a home of its own.

## Replay interruption

`qdrant_replay_interruption_never_leaves_current_metadata_and_retry_repairs`
uses disposable Qdrant and per-store test hooks after invalidation and document
deletion. A fresh service handle must report stale views, refuse dense search,
preserve canonical history, and repair through replay. It is included in the existing CI
Qdrant test selection. It does not terminate a process or simulate power loss;
the separate persisted-restart contract covers process termination.

Run locally through `agent-test`. With Docker available, each test starts a
disposable, memory-limited Qdrant 1.20 container itself; otherwise set
`MASH_TEST_QDRANT_URL` and `MASH_TEST_QDRANT_GRPC_URL` to one you run (see the
development guide):

```bash
agent-test env TMPDIR=/home/james/scratch/achi-tmp \
  CARGO_TARGET_DIR="$(tools/target-dir.sh)" \
  CARGO_INCREMENTAL=1 RUSTC_WRAPPER= \
  cargo test-clif --locked --lib --run-ignored only \
  -E 'test(qdrant_replay_interruption)' --no-tests fail --test-threads 1
```

The local release validation runner limits the broad nextest suite to four
concurrent tests, as the focused runner does. Database-heavy tests otherwise
compete for disk access at host CPU-count concurrency and can exceed their
existing deadlines even inside the per-job memory budget.

<span id="direct-local-qdrant-acceptance"></span>
## PostgreSQL and Qdrant service acceptance

Run canonical lifecycle tests against disposable PostgreSQL and Qdrant with
explicit memory limits and disk-backed volumes. Set `MASH_TEST_POSTGRES_URL`,
`MASH_TEST_QDRANT_URL` and `MASH_TEST_QDRANT_GRPC_URL` to their isolated
endpoints. Service fixtures also need the restricted analytical reader
credential configured by their test harness.

Use the canonical focused runner for selected native-ingestion and Qdrant
regressions. Keep backend-dependent tests explicitly selected, and provide
`MASH_TEST_MODELS_DIR` only for real-model cases.

```sh
just test mash-integration --run-ignored only -E 'test(native_postgres)'
```

The native tests preserve source replacement, rejected bodies, branch
reconciliation, privacy-policy recapture and acknowledged delivery.
The Qdrant tests verify canonical commits before replay, vector reuse, stale
certificates and recovery after interruption. Public CLI/MCP and real HTTP
fixtures add authentication, process lifecycle and user-entry-point assertions.

### Replay Mashy's history questions

With the disposable PostgreSQL history and restricted analytical reader
configured, run the focused replay.

```sh
just test mash-server --features test-support --lib -E 'test(mashy_history_replay)' --success-output immediate
```

The fixture uses the real assistant HTTP stream, canonical history and
authorized lookups with a scripted local model. It checks which evidence
reaches the model, whether an empty scope stays empty, and which citations
survive in the answer. Each case prints its tool, expected evidence count,
model turns, time to the first final answer text, and total time. Those
timings include Mash's retrieval and streaming overhead. A scripted model
does not measure model quality or provider latency.

The manual project-report check seeds 96 chats across four projects and
12,288 messages with mixed tool outcomes and cited decisions. It checks
project scope, counts and evidence through the authenticated query route and
prints the first run plus six warm samples per report. Use a disposable
PostgreSQL history database, restricted analytical reader and fixture API token.

```sh
just verify-project-reports
just verify-project-reports /path/to/new-plan-directory
```

The second command captures one JSON plan per report after the timing samples.
PostgreSQL runs the same bounded result statement with
`EXPLAIN (ANALYZE, BUFFERS, TIMING OFF, FORMAT JSON)` under the fixture's
restricted reader. Compare actual rows, loops and buffer activity across
revisions. The HTTP timings also cover provenance and coverage queries, which
are outside these result plans.

### The service without containers

`tools/native-service-check.sh` is the end-to-end check of the native
runtime, with the real pinned PostgreSQL, Qdrant, `uv`, Python and locked
packages rather than stand-ins. The unit tests under `crates/mash-host/src/native`
use stand-in programs and never download; this script is what shows the
pinned builds run. Run it after changing anything under `crates/mash-host`,
the pins in `native/release.rs`, the owner process, or the Insights
installer, and on each platform a pin is added for.

```sh
just native-check
```

The recipe builds the debug `mash` and `mash-server` and runs the script on
them. Both phases use `agent-test` where installed and the disk-backed test
directory. Pass a directory to `just native-check WORK_DIRECTORY` to keep
the check's files. Missing process memory measurements fail the check.
To run it on other binaries, call the script through the same resource
launcher: `MASH_BINARY` needs `mash-server` beside it, `-` for the history
means the two made-up Claude Code chats the script writes itself, and the
work directory defaults to a new temporary one.

```sh
tools/native-service-check.sh MASH_BINARY [HISTORY_DIRECTORY|-] [WORK_DIRECTORY]
```

It works in a throwaway home under the work directory, with a bare
environment and `MASH_SERVICE_SUPERVISOR=none`, so it registers nothing with
the user's service manager and never touches the real `~/.mash`. Every run
downloads about 140 MB for the service on Linux, so it is not part of CI or `just validate-dev`. To index
other chats, name one Claude Code project folder as the history, which is
copied and never changed, and set `MASH_CHECK_QUERY` and `MASH_CHECK_TITLE`
to a search and the chat title it must find.

In order it checks: a first start (download, database creation, the server
answering); that another `--runtime` is refused; `init`, index, search and
`list-chats`; `mash query`; and that the server answers the Insights requests
without a separate installed runtime;
stop and start again with the history still there; a start while running
restarting nothing; each program killed and started again by the owner; a
killed owner's programs replaced by the next start; a start that cannot work
naming the program that failed, in the error and in `mash doctor`;
and `mash uninstall` removing the programs and keeping the history and saved reports. It prints timings, sizes on
disk and idle resident memory, and ends with `PASSED`.

It has passed on Linux x86-64 and on an Apple-silicon Mac (macOS 26). Linux
arm64 has pins and has not been run. The script runs detached, so it does not
exercise registration with a service manager: launchd registration was
checked by hand on that Mac on 2026-12-09 (start, a killed owner started
again by launchd, stop removing the agent), and the systemd user unit has not
been run.

Keep model and transport measurements separate from end-to-end ingestion.
Historical SQLite and direct-local benchmark captures describe their original
implementation and corpus.

## Annotator accuracy

The annotator is judged without labelling by the person: independent judges
(other agents) grade a stratified sample against the chats themselves, and
`tools/annotation_eval.py` does the rest. With a dashboard on this computer
and the service's annotation set up:

```sh
DIR=/home/james/scratch/mash-artifacts/analytics-plan/stage3/eval
python3 tools/annotation_eval.py sample --out "$DIR" --size 200   # stratified by agent and length
python3 tools/annotation_eval.py request --out "$DIR"             # DIR/request.json for /api/annotations/estimate
# POST it to the dashboard's /api/annotations/estimate, then the same body
# with the estimate's token to /api/annotations/start (or: request --token T).
python3 tools/annotation_eval.py collect --out "$DIR"             # after the run: notes and dialogue
python3 tools/annotation_eval.py packets --out "$DIR"             # DIR/packets, judge-instructions.md, verdict.schema.json
# Judges write DIR/verdicts/<packet>.<judge>.json.
python3 tools/annotation_eval.py score --out "$DIR"               # DIR/report.json
```

Packets carry both layers of an annotation: judges grade each chapter-note
item against the message it cites, and each claim against the note items it
cites (`sources`) and the chat, a topic phrase also for being specific. The
report gives, per facet (topic included) and per note item kind, precision (supported, cited right and, for a
goal or outcome, the right category), support and citation accuracy alone,
misses per judged chat and the kinds of failure; agreement between judges and
between the annotation's goal and outcome and each judge's own; precision by
stratum; and estimated against spent tokens. Its tests use made-up history
and verdicts (`tools/test_annotation_eval.py`); nothing calls a model.

## Mutation audits

[cargo-mutants](https://mutants.rs/) changes expressions or function bodies in
an isolated copy and asks whether selected tests reject the changed behavior.
The default scope is history revision validation and provider
timestamp-provenance validation, with their corresponding tests
in `.cargo/mutants.toml`. The enrichment selection is limited to
`Timestamps::is_current_for`; Codex paginated-history tests cover native metadata
origins alongside the existing JSONL message-boundary evidence tests.
This is a narrow test-quality audit, not a workspace coverage score.

```bash
just mutation-tools                  # Explicit pinned Linux x86_64 download.
bash tools/mutation-check.sh --list  # Review scope without building.
just mutation-check                  # Baseline first; then isolated mutations.
```

For native chat certification, set `MASH_TEST_POSTGRES_URL`,
`MASH_TEST_QDRANT_URL` and `MASH_TEST_QDRANT_GRPC_URL` to disposable services, review
`bash tools/mutation-check.sh --list-certification`, and run
`just mutation-certification`. Its scope covers PostgreSQL source completeness,
Qdrant revision and source-eligibility certification, retained evidence merging,
forgetting during uploads, and memory citation/endorsement guards. The selected
tests use native ingestion and canonical PostgreSQL reads. The ordinary
`mutation-check` audit covers pure revision, timestamp provenance, source
eligibility and search-document validation. Set
`MASH_MUTATION_DIFF` to an existing unified diff to bound any audit to changed
hunks; the same filter applies to its list mode. Retain that diff with the
results and check that the selected list is nonempty. This does not disable
the baseline, source isolation, job limits or timeouts.

The installer pins cargo-mutants 27.1.0 and verifies its release archive SHA-256.
Requires Bash, curl, tar, sha256sum, flock, the repository nightly with Cranelift,
and cargo-nextest. On Xenia `just` runs the audit through `agent-test`. Audits use
one mutant at a time and four build tasks, a ten-minute build deadline and a
two-minute test deadline per scenario. No automatic download happens during a
check. Artifacts and a persistent build cache stay outside Git under
`/home/james/scratch/mash-artifacts/mutations` on Xenia or the user cache elsewhere;
`MASH_MUTATION_ARTIFACTS` overrides this. A lock serializes access to that cache.

Inspect the generated `mutants.out` outcomes, logs and diffs. A survivor is a
question to investigate: is a contract assertion missing, is the selected test
set wrong, or is the mutation behaviorally equivalent? Add meaningful regression
assertions for real gaps. Review unviable mutations and timeouts separately;
they do not demonstrate detection. Keep baseline failures visible. Changing the
scope requires reviewing the selected tests too. Run audits manually for relevant
changes or periodic test reviews; ordinary CI runs the unit and backend
regressions without paying mutation build costs on every push.

## Visual baselines

The dashboard's and the site's main pages, and every story in the
dashboard's Storybook, are kept as pictures in the repository, and a test compares what the pages look like now with those
pictures (Playwright's `toHaveScreenshot`). A page that drifts, such as a
changed colour, a moved control or a font that stopped loading, fails that
test instead of waiting for someone to notice. The pictures show the layout
and the theme; the ordinary browser tests still own behaviour.

### What is covered

| | Pages | Variants | Pictures |
| --- | --- | --- | --- |
| Dashboard (`dashboard/visual/`) | Overview, Insights and its charts, search and chat views, references, the graph, memory and its review queue, machines, agents, projects, local services, settings, tools, export, viewing history, setup's review step, the quick panel empty and typed, and open filter, viewing and Mashy controls | 1280×860 and 390×844 | 82 |
| Stories (`dashboard/visual/stories.spec.ts`) | Every story in the static Storybook, found through its `index.json`: foundations, kit controls, building blocks and composed pieces, each in its states | 1280×860; a story tagged `phone` at 390×844 instead | 1 per story |
| Site (`site/visual/`) | The landing page (the hero, the header island once the page has scrolled, each band at rest, each surface of the showcase, and the pinned quick search panel before and after its scene), a guide (Search across your machines), downloads, supported agents and the 404 page | 1440×900 and 390×844 | 52 |

The dashboard pictures come from the demo build (`pnpm build:demo`) and its
made-up history, so they need no index and no `mash dash`. The story
pictures come from the static Storybook (`pnpm storybook:build`), which
`tools/visual.sh dashboard` builds after the demo and serves beside it; they
are in `baselines/stories`, named by the
story's id. A story's picture is of its whole page, or of the screen when it
is tagged `screen` (a dialog, a menu, the rail, Mashy). A new story is
pictured without being named anywhere: add it, run
`bash tools/visual.sh dashboard --update -- --project stories`
and commit its picture. A picture is of
the screen, not of the whole page: apart from the landing page, which is
taken band by band to its footer, what is below the first screen is not
compared.

### Run it

```bash
bash tools/visual.sh              # compare both; `pnpm visual` in dashboard/ or site/ compares one
bash tools/visual.sh all --update # take every picture again; `pnpm visual:update` for one package
bash tools/visual.sh dashboard -- -g chat   # only the pictures whose name matches
bash tools/visual.sh dashboard -- --project stories   # only the stories
```

It needs `node_modules` in the package (`pnpm install --frozen-lockfile`) and
Podman or Docker. Both packages together take about five minutes on Xenia,
builds included; the stories' two pictures each are most of that. It is not part of `tools/pre-push.sh`, which stays at a few
seconds; CI runs it.

Fonts and antialiasing differ between systems, so a picture taken on a Mac
never matches one taken on Linux. The browser therefore always runs in the
Playwright container image for the installed Playwright version
(`mcr.microsoft.com/playwright:vVERSION-noble`), locally and in CI, without
network access and with a memory limit. The package is built on the host
first; only the browser and the preview server run in the container. The
Playwright configurations (`playwright.visual.config.ts`) refuse to run
outside it. Upgrading `@playwright/test` changes the browser and so the
pictures: update the baselines in the same change.

### What keeps a picture the same

A picture is only worth comparing if nothing in it changes by itself:

- The clock is fixed. The demo dates its history from the browser's clock,
  so "11m" and "Good evening" stay as they are. Locale and time zone are
  fixed too, at one device pixel per CSS pixel.
- CSS animations and transitions are off and the caret is hidden. Fonts and
  images have arrived before a picture is taken.
- A story is pictured once Storybook says it has drawn and its `play`
  function has finished; a story that throws, or whose `play` does, fails
  instead of being pictured. A menu or dialog that is open from the start
  lets go of the focus first (`src/stories/play.ts`), so it is drawn as the
  pointer opens it, without the ring a script's focus gets in a browser
  nobody has clicked in.
- The landing page's scenes are scripted motion, which no setting switches
  off. Its test installs a stopped clock before the page loads and plays
  each scene to its end by moving that clock, band by band; the pinned quick
  search panel is taken at the start of its hold and near its end. A band is
  pictured only once none of its parts still holds the opacity or the place a
  scene gave it, and is played again if a scene missed its scroll. A band
  taller than the screen is taken a screen at a time (`landing-mashy.png`,
  `landing-mashy-2.png`): a picture of a whole tall element makes Playwright
  resize and scroll the page, and the scenes answer both by starting over.
- What is not Mash's own is left out: scrollbars, the demo's banner, and the
  build and contract hashes on the tools page (masked, drawn as a pink box).

The container gives the same pixels on every run, so the tolerance only
absorbs rounding: a pixel counts as changed past a colour distance of 0.02
(a few levels of one channel), and a picture fails once forty of its pixels
changed. A slightly retinted surface or one changed icon fails. Do not loosen
either number to get a picture through. When adding a page, run
`bash tools/visual.sh all --exact` a few times: it allows no difference at
all, and a picture that fails it has something in it that moves.

### When a change is meant to look different

1. Run `bash tools/visual.sh all --update` (or `pnpm visual:update` in the
   package). A full update removes the old pictures first, so a renamed page
   leaves nothing behind.
2. Look at the changed pictures (`git status`, then open them, or compare in
   the pull request). Every changed picture should be explained by the
   change you made.
3. Commit the pictures with the change.

Without a container at hand, run the **Update visual baselines** workflow on
the branch (`gh workflow run visual-update.yml --ref BRANCH`): it takes the
pictures again in CI and commits them to that branch. A commit made by a
workflow does not start other workflows, so the comparison runs again with
the next push.

Never update the pictures to silence a difference you cannot explain. That
difference is the finding.

### Reading a failure

Locally the script names the report: open
`PACKAGE/visual/report/index.html`, or look in `PACKAGE/visual/results`,
where each failed picture has an `-expected`, an `-actual` and a `-diff`
image (the changed pixels in red). In CI the dashboard is compared by the
**Visual baselines** workflow, when the dashboard changed since that workflow
last passed, and the site by the `visual` job of **Documentation**, under
that workflow's path filter; a failed run keeps the same report and pictures as an
artifact named `dashboard-visual-differences` or `site-visual-differences`.
The site's comparison does not hold back publishing.

A difference in one picture usually means the page changed. The same small
difference in every picture points at something shared: a token, the font,
the rail, or a new Playwright version.

The pictures are ordinary files in Git, about 13 MB. Each update adds the
changed pictures to the history, so keep updates to deliberate changes.

### Planted ground truth

Beside the judged sample, `tools/annotation_planted.py` checks recovery the
way Clio's synthetic data does: invented chats in real shapes, each with a
known goal, outcome, friction moment, choice and topic words, run through
both passes. Index them into a throwaway service and group, never real
history:

```sh
DIR=/home/james/scratch/mash-artifacts/analytics-plan/planted
python3 tools/annotation_planted.py plant --out "$DIR" --count 40   # DIR/sessions, DIR/truth.json
# Index DIR/sessions as a Claude Code root of a throwaway node, then:
python3 tools/annotation_planted.py request --out "$DIR" --node NODE  # estimate, then --token T
python3 tools/annotation_planted.py score --out "$DIR"              # DIR/planted-report.json
```

The report gives recall per facet (goal and outcome named, each planted
friction moment and choice cited at its message, each chat's topic words in
a topic phrase) and the claims beyond the truth. The service-contract test
`http_annotation_measures_a_real_sized_run` times 200 chats against a model
service that answers after five seconds (about thirteen minutes at
concurrency 4); it runs only with `MASH_MEASURE_ANNOTATION=1`, so a run of
every ignored test, as CI's is, passes over it. Its tests score made-up
annotations (`tools/test_annotation_planted.py`); nothing calls a model.
