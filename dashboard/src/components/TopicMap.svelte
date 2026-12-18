<script lang="ts">
import type { StoredTopics } from "../lib/storedTopics";
import { type LayoutOutput, type LayoutPoint, layoutParameters } from "../lib/topicLayout";

let { result, onSelect }: { result: StoredTopics; onSelect: (id: string) => void } = $props();
let points = $state<readonly LayoutPoint[]>([]);
let error = $state("");
let pending = $state(false);
const topics = $derived(result.topics.filter((topic) => topic.level === 0));
const bounds = $derived.by(() => {
  const xs = points.map((point) => point.x);
  const ys = points.map((point) => point.y);
  return {
    x: Math.min(...xs),
    y: Math.min(...ys),
    width: Math.max(...xs) - Math.min(...xs) || 1,
    height: Math.max(...ys) - Math.min(...ys) || 1,
  };
});
$effect(() => {
  // Component-local cache lives only for this exact input. History invalidation unmounts it.
  const key = JSON.stringify([
    result.generation,
    result.source_revision,
    result.scope,
    result.recipe,
    layoutParameters,
  ]);
  points = [];
  error = "";
  pending = true;
  let worker: Worker;
  try {
    worker = new Worker(new URL("../lib/topicLayout.worker.ts", import.meta.url), {
      type: "module",
    });
  } catch {
    pending = false;
    error = "This browser could not start the map worker. The topic list is still available.";
    return;
  }
  const timer = setTimeout(() => {
    worker.terminate();
    pending = false;
    error = "Map layout exceeded 15 seconds. The topic list is still available.";
  }, 15_000);
  worker.onmessage = (event: MessageEvent<LayoutOutput>) => {
    if (event.data.key !== key) return;
    clearTimeout(timer);
    pending = false;
    if ("error" in event.data) error = event.data.error;
    else points = event.data.points;
    worker.terminate();
  };
  worker.onerror = () => {
    clearTimeout(timer);
    pending = false;
    error = "Map layout failed. The topic list is still available.";
    worker.terminate();
  };
  worker.postMessage({ key, topics });
  return () => {
    clearTimeout(timer);
    worker.terminate();
  };
});
</script>

<section class="grid gap-3" aria-label="Topic map">
  <h3 class="text-lg">Topic map</h3>
  <p class="text-sm text-(--text-muted)">Distances are a browser display approximation of selected topic centroids. Positions never change membership.</p>
  {#if pending}<p role="status">Laying out the map…</p>{/if}
  {#if error}<p role="status">{error}</p>{/if}
  {#if points.length}<div class="relative h-72 overflow-hidden rounded-(--radius-9) bg-(--surface-muted)">{#each points as point (point.id)}<button type="button" class="absolute max-w-36 truncate rounded-(--radius-field) bg-(--surface-raised) px-2 py-1 text-xs [border:var(--border-outline)]" style:left={`${5 + 75 * (point.x - bounds.x) / bounds.width}%`} style:top={`${5 + 80 * (point.y - bounds.y) / bounds.height}%`} onclick={() => onSelect(point.id)}>{topics.find((topic) => topic.id === point.id)?.title ?? "Unnamed topic"}</button>{/each}</div>{/if}
</section>
