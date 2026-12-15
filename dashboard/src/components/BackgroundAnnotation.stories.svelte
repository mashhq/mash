<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyBackground } from "../stories/fixtures";
import BackgroundAnnotation from "./BackgroundAnnotation.svelte";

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
