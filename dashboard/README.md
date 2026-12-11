# Mash dashboard

`mash dash` serves this Svelte application and a read-only API on loopback.
Build with `pnpm install --frozen-lockfile && pnpm run build`, then rebuild Mash
to embed the bundle. For frontend development, start `mash dash` and run
`pnpm dev`. Vite forwards `/api` to port 8790 with the correct Host header.
Set `MASH_DASHBOARD_API_URL` to proxy to a different running dashboard.
`pnpm dev:demo` serves the demo's made-up history under `/demo/` instead and
needs no `mash dash`; `tools/worktree.sh preview NAME` runs it on the tailnet
(see "Previews" in `docs/internal/development.md`).
`pnpm storybook` shows what the dashboard is made of, in every state, with
made-up data: the theme's roles, the kit's controls and the building blocks
(see "Storybook" in the same file). A new or changed component ships with
its story.

The dashboard reads canonical history through the typed application core and
the authenticated Mash service. PostgreSQL stores history and Qdrant supplies
search. Setup can launch a separate `mash index` process using this machine's
configured histories. Service failures surface in the affected page, while
already displayed transcript text remains available.

## Refresh and reading behavior

- TanStack Query shares the catalogue between screens. One Server-Sent Events
  stream per tab (`/api/events`, `src/lib/live.ts`) says when service history
  changed; the catalogue then rereads itself, at most once every five seconds. Counts describe
  indexed chats, not machine connectivity. The newest 10,000 chats are retained;
  a warning identifies incomplete counts and filter choices at that bound.
- Search runs on submission. Editing filters does not change existing results.
  Empty searches filter a captured catalogue snapshot, including project and
  date. Nonempty searches use the backend's bounded result window in 20-chat
  pages. Each new page is a fresh backend read; it is not a database snapshot
  across concurrent indexing.
- Routes retain machine identity and use the search result's canonical lookup
  anchor. Search matches open a bounded context view, respecting branch ancestry.
  Reading from the beginning uses 100-position pages in recorded display order.
- The displayed transcript page rereads itself when its chat changes. New
  messages are appended only while the reader is at the bottom of the chat;
  elsewhere a button offers them, and another applies changes to text already
  shown. Nothing on screen changes or moves by itself.
- Markdown passes through DOMPurify. Raw scripts, styles and remote images are
  excluded. Messages over 16,384 characters initially show a preview. Tool inputs
  remain inert text. Markdown export explicitly exports only the displayed page.

## Theme

The current theme is Sticker: ink outlines and flat colour on warm paper, with
one job per accent (the list is at the top of `tokens.css`). Everything the
dashboard draws with is in `src/theme/`:

- `tokens.css` holds every colour, line width, corner, shadow and typeface as
  a role: `--surface-page`, `--line-divider`, `--action-bg`, `--selected-text`,
  `--status-warn`, `--hue-memory` and so on. There is one theme, the light
  one.
- `fonts.ts` bundles the typefaces the type roles name. The dashboard never
  fetches fonts.
- `exportDocument.ts` styles chats exported as HTML, which stand on their own.

`terminal.css` and the components use the roles only. To change the look,
change the values in `tokens.css` (and the fonts in `fonts.ts`); to add a
role, add it there. `src/theme/theme.test.ts` fails when a
literal colour, typeface, corner size or unknown token appears anywhere else.
Tailwind's own palette and fonts are cleared in `app.css`, which maps
Tailwind's names onto the roles.

Interactive controls are [shadcn-svelte](https://shadcn-svelte.com) components
over bits-ui, kept in `src/lib/components/ui`: the switch, dialog, dropdown
menu, toggle group (segmented control), tooltip and select. `components.json`
lets `pnpm dlx shadcn-svelte@latest add NAME` add another. A component arrives
with shadcn's default look; restyle it before using it, so that it draws only
with the roles: shadcn's colour names (`background`, `popover`, `primary`,
`muted`, `accent`, `destructive`, `border`, `input`, `ring`) are mapped onto
roles in `app.css`, and a role without such a name is written as a utility's
value, `bg-(--toggle-on)`. Element resets in `terminal.css` sit in the base
layer so these utilities can style a button. Layout is still plain CSS.

## Verification

Run `just dashboard-check` from the repository root for lint, unused-code,
type, unit-test and production-build checks.
`pnpm run test:browser` additionally exercises the UI against intercepted API
responses in Chromium: refresh, stable reading, explicit search, source routing,
sanitization and error recovery. Install the matching Playwright Chromium binary
explicitly if it is unavailable. On Xenia run browser tests through `agent-test`.
Browser artifacts go to `test-results/` in this directory, and the dev server
listens on a port derived from the checkout's path, so worktrees can run the
specs side by side (see "Browser specs in several worktrees" in
`docs/internal/verification.md`).

### Actual service acceptance

`just dashboard-service-browser` runs desktop Chromium and phone WebKit against
real `mash-server` and `mash dash` processes. Build the dashboard into the CLI,
install Mash Insights for charts and install both matching Playwright browser engines. Supply
the test binaries and disposable backend connections in the environment.

```bash
export MASH_TEST_CLI_BINARY=/absolute/path/to/mash
export MASH_TEST_SERVER_BINARY=/absolute/path/to/mash-server
export MASH_TEST_INSIGHTS_EXECUTABLE=/absolute/path/to/mash-insights
export MASH_TEST_POSTGRES_URL=postgres://OWNER:PASSWORD@127.0.0.1:5432/browser_test
export MASH_TEST_ANALYTICS_POSTGRES_URL=postgres://mash_analytics_reader:PASSWORD@127.0.0.1:5432/browser_test
export MASH_TEST_QDRANT_URL=http://127.0.0.1:6333
export MASH_TEST_QDRANT_GRPC_URL=http://127.0.0.1:6334
export MASH_BROWSER_ARTIFACTS=/absolute/path/to/mash-artifacts/dashboard-service-browser
just dashboard-service-browser
```

Use a dedicated disposable PostgreSQL database with the restricted analytical
reader configured through the [Compose setup](../deployment/compose/README.md). The fixture
creates unique groups, made-up Claude histories and isolated client files. It
keeps those small groups for inspection in the disposable backends and stops
its own processes on completion. Existing services and previews remain available.
Process logs, configurations, failure traces and screenshots go into the
artifact directory. The checks cover setup and ingestion, machine filters,
word search, transcripts, attachments, memory evidence, PostgreSQL analytical
charts, a stopped service and live transcript refresh after restart.

Rust regressions additionally cover HTTP guards, canonical paging, group
isolation and native ingestion. This browser fixture exercises the existing
restart and event-relay protocols. Its setup-summary correction changes
presentation after child-process completion, so it adds no protocol ordering.

Remaining dashboard work is tracked in `mash-twg6`: revision/ETag-based refresh
instead of polling bodies, whole-chat change detection, native branch/subagent
navigation, richer tool/code presentation, and complete-chat exports.
