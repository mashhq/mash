<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyBackground } from "../stories/fixtures";
import BackgroundAnnotation from "./BackgroundAnnotation.svelte";

const estimate = {
  token: "story",
  annotator_version: 2,
  model: "example/fast-model",
  service: "openrouter.ai",
  chats: 412,
  measured: 200,
  input_tokens: 1_480_000,
  output_tokens: 310_000,
  cost_usd: 0.62,
  daily_token_limit: 200_000,
  monthly_token_limit: 2_000_000,
  idle_minutes: 60,
  days: 9,
};

// Background annotation's quiet line under its setting, by state; its
// details open from the line.
const { Story } = defineMeta({
  title: "Blocks/BackgroundAnnotation",
  component: BackgroundAnnotation,
  args: { status: storyBackground() },
});
</script>

<Story name="Working" />

<Story name="States" asChild>
  <Cases>
    <Case label="working" note="the chats it is noting and how many are left"><BackgroundAnnotation status={storyBackground()} /></Case>
    <Case label="waiting" note="up to date; chats still being written wait to go quiet"><BackgroundAnnotation status={storyBackground({ state: "waiting", sending: [], ready: 0 })} /></Case>
    <Case label="unapproved" note="nothing is sent before the person approves its estimate"><BackgroundAnnotation status={storyBackground({ state: "unapproved", sending: [], approved: null })} /></Case>
    <Case label="limited" note="at its daily limit until the day turns"><BackgroundAnnotation status={storyBackground({ state: "limited", sending: [], resumes_at: Date.UTC(2026, 11, 10) })} /></Case>
    <Case label="paused by the person"><BackgroundAnnotation status={storyBackground({ state: "paused", sending: [], paused: { by: "person", at: Date.UTC(2026, 11, 9, 12) } })} /></Case>
    <Case label="paused by the service" note="a failure every request would meet, with why"><BackgroundAnnotation status={storyBackground({ state: "paused", sending: [], paused: { by: "service", reason: "The model service limited requests.", at: Date.UTC(2026, 11, 9, 12) } })} /></Case>
    <Case label="read only" note="where the dashboard takes no decisions"><BackgroundAnnotation editable={false} status={storyBackground()} /></Case>
  </Cases>
</Story>

<!-- The details, open, by state: one dialog each. -->
<Story name="Details awaiting approval" asChild>
  <BackgroundAnnotation open estimate={estimate} status={storyBackground({ state: "unapproved", sending: [], approved: null, ready: 398, active: 14 })} />
</Story>

<Story name="Details running" asChild>
  <BackgroundAnnotation open status={storyBackground({ exclusions: [] })} />
</Story>

<Story name="Details limited" asChild>
  <BackgroundAnnotation open status={storyBackground({ state: "limited", sending: [], resumes_at: Date.UTC(2026, 11, 10), today: { input_tokens: 176_000, output_tokens: 26_400, cost_usd: 0.14, cost_estimated: true, limit: 200_000 }, exclusions: [] })} />
</Story>

<Story name="Details paused by the service" asChild>
  <BackgroundAnnotation open status={storyBackground({ state: "paused", sending: [], paused: { by: "service", reason: "The model service needs more credits. Nothing was kept, and it was not retried.", at: Date.UTC(2026, 11, 9, 12) }, exclusions: [] })} />
</Story>

<Story name="Details with exclusions" asChild>
  <BackgroundAnnotation open status={storyBackground({ state: "waiting", sending: [], ready: 0, exclusions: [{ kind: "project", value: "github.com/example/private", label: "private" }, { kind: "agent", value: "cursor" }, { kind: "chat", node_id: "laptop", value: "invoice-run", label: "Fix the invoice export" }] })} />
</Story>
