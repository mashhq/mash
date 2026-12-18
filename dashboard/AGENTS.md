# Dashboard frontend

Read the root guide first. Follow the [dashboard server guide](../crates/mash-dash/AGENTS.md) for API changes. For visual baselines and preview lifecycle, use the [verification guide](../tools/AGENTS.md#visual-verification).

`dashboard/` holds the front end for `mash dash`, a local web
dashboard (Beads mash-twg6; design mockup linked there). It uses Svelte 5, Vite,
TypeScript 7 (`svelte-check --tsgo`, with TypeScript 6 kept only as its
compatibility dependency), Tailwind CSS 4, shadcn-svelte components over bits-ui,
Phosphor icons (`phosphor-svelte`), pnpm, Biome and Vitest;
follow `.agents/skills/frontend-development-prefs/SKILL.md` and
`.agents/skills/typescript-coding-conventions/SKILL.md`. Interactive controls
(switches, dialogs, menus, segmented controls, tooltips, selects) are the kit in
`dashboard/src/lib/components/ui`: take a new one from there, adding it with
`pnpm dlx shadcn-svelte@latest add NAME`, never hand-build one, and style it only
through the theme's roles in `dashboard/src/theme/tokens.css`, never shadcn's
default palette or a literal colour (`theme.test.ts` checks). New styling goes
in Tailwind utility classes or a component's scoped `<style>`, using token
roles; the global stylesheets (`terminal.css`, `kit.css`, `semantics.css`,
`reading.css`, and the website's `site/src/styles/`) only shrink, which
`tools/check_css_budget.py` enforces against `tools/css-budget.json`: after
removing CSS run it with `--update`, and never raise a number without
`--allow-growth` and its reason. Draw every icon
through `dashboard/src/lib/components/Icon.svelte` with a glyph imported from
`phosphor-svelte/lib/NAMEIcon`, never a hand-drawn SVG; it takes the text colour.
Its weight is decided in `dashboard/src/lib/icon.svelte.ts` from the theme's
`--icon-weight-*` roles and is not set per icon: bold up to 15px, regular above,
light from 28px, and in dark one step heavier; `state="on"` fills the current
navigation item, the selected tab or segment and anything switched on, and
`state="strong"` bolds a warning, a failure and the icon on a primary button.
TanStack Query owns
server-state caching and refresh; `dashboard/src/lib/api.ts` validates real API
responses. Keep submitted search results and displayed transcript text stable
until the reader requests an update, with one exception: live updates. The
dashboard reads `/api/events` (Server-Sent Events naming changed chat IDs and
their node, never text) and rereads through the ordinary routes. Local changes
are announced by `mash-server` on `/v1/events` after a canonical commit and
relayed by the dashboard with its machine credential. Use the same stream for
loopback and remote connections, with no local database revision polling or
indexing in the dashboard process. A missed announcement is repaired by
rereading through the ordinary service routes.
Lists of chats and memories follow it; an open memory record does not. An open transcript appends new messages only while the
reader is at the bottom of the chat and otherwise offers them; text already
shown never changes or moves by itself. Keep the stream bounded (stream cap,
heartbeats, capped IDs per event, client backoff) and behind the same sign-in
and host checks as the history routes. Before completing front-end changes, run `pnpm run lint`,
`pnpm knip` (unused files, exports and dependencies), `pnpm run check`,
`pnpm run test` and `pnpm run build` in `dashboard/`.
While editing, `pnpm test:changed` and `pnpm e2e:affected` run only the tests a
change can affect; see "Fast loops" in `docs/internal/verification.md`. Run one
spec at a time while editing, repeat only a test whose waiting you changed, and
take visual pictures once at the end for what the change affects: the merge
queue runs every spec and picture ("What an iteration runs").
Render all chat content as text or through a sanitizer; archived history is
untrusted.

Storybook (`dashboard/.storybook`, `pnpm storybook`) is the reference for what
the dashboard is made of; the wireframe canvas is for exploring new ideas. A
new or changed kit control or building block ships with its story
(`NAME.stories.svelte` beside it, which `src/stories/coverage.test.ts`
requires), and its states are shown in stories: one story or one labelled
case per state, not a description of it. Stories use made-up data only, the
demo's fixtures through `src/stories/fixtures.ts`, never real chat history,
and lay themselves out with scoped styles. See "Storybook" in
`docs/internal/development.md`.
