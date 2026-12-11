<script lang="ts">
import ArrowRightIcon from "phosphor-svelte/lib/ArrowRightIcon";
import Icon from "$lib/components/Icon.svelte";
import { themeIllustration } from "../lib/themeIllustrations";
import ChartView from "./ChartView.svelte";

let {
  kind,
  unit = "chat",
  categories = false,
  disabled = false,
  onclick,
}: {
  kind: "topics" | "clusters";
  unit?: "chat" | "turn";
  categories?: boolean;
  disabled?: boolean;
  onclick: () => void;
} = $props();
const title = $derived(
  kind === "topics"
    ? categories
      ? "Explore my categories"
      : "What have I been working on?"
    : `Find related ${unit}s`,
);
const points = $derived(themeIllustration(kind));
</script>

<article>
  <div class="illustration"><span>Illustration</span><ChartView kind={kind === "topics" ? "stacked_area" : "scatter"} {points} axes={false} title={kind === "topics" ? "Illustration of themes changing over time" : "Illustration of chats grouped by similarity"} height={180} showLegend={false} /></div>
  <div class="body"><h2>{title}</h2><p>{kind === "topics" ? categories ? "Find conversations matching the subjects you named." : "Recurring themes and how they’ve changed." : "Conversations about similar work, side by side."}</p><button class:p={kind === "topics"} class="btn" type="button" {disabled} {onclick}>{kind === "topics" ? categories ? "Match my categories" : "See themes" : `Find related ${unit}s`}<Icon icon={ArrowRightIcon} size={16} /></button></div>
</article>

<style>
  article { overflow: hidden; min-width: 0; border: var(--border-strong); border-radius: var(--radius-9); background: var(--surface-raised); }
  .illustration { position: relative; padding-top: 25px; background: var(--surface-well); }
  .illustration > span { position: absolute; top: 14px; left: 18px; color: var(--text-faint); font-size: 10px; text-transform: uppercase; letter-spacing: 0.06em; }
  .body { padding: 22px; }
  h2 { font-size: 18px; letter-spacing: -0.02em; margin: 0 0 8px; color: var(--text-strong); }
  p { color: var(--text-muted); font-size: 14px; line-height: 1.6; margin: 0 0 24px; }
  button { min-height: 40px; }
  @media (max-width: 600px) { .body { padding: 20px; } button { width: 100%; } }
</style>
