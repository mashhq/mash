<script lang="ts">
import ArrowLeftIcon from "phosphor-svelte/lib/ArrowLeftIcon";
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import PlusIcon from "phosphor-svelte/lib/PlusIcon";
import TrashIcon from "phosphor-svelte/lib/TrashIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import * as Select from "$lib/components/ui/select";
import { Switch } from "$lib/components/ui/switch";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import {
  defaultThemeControls,
  parseThemeControls,
  parseThemePresentation,
  type ThemePresentation,
} from "../lib/themeControls";
import { supportDays } from "../lib/themeScope";
import type { ThemeOptions } from "../lib/themes";
import { wordcloudPalette } from "../theme/wordcloud";

let {
  options,
  presentation,
  onapply,
  onclose,
  initialSection = "",
  categoriesOnly = false,
}: {
  options: ThemeOptions;
  presentation: ThemePresentation;
  onapply: (options: ThemeOptions, presentation: ThemePresentation) => void;
  onclose: () => void;
  initialSection?: string;
  categoriesOnly?: boolean;
} = $props();
let controls = $state(defaultThemeControls());
let section = $state("");
let action = $state<"topics" | "clusters">("topics");
let mode = $state("discover");
let text = $state<"user" | "dialogue">("user");
let topicCount = $state(8);
let topicCountMode = $state("auto");
let groupCount = $state(8);
let seed = $state(0);
let sampleSize = $state<number | undefined>();
let focusEnabled = $state(false);
let focusDescription = $state("");
let focusThreshold = $state(0.35);
let excludes = $state("");
let labelExcludes = $state("");
let examples = $state<Record<string, string>>({});
let showUngrouped = $state(true);
let showExcluded = $state(false);
let colorMode = $state<"single" | "multicolor">("single");
let wordColors = $state<ThemePresentation["word_colors"]>([]);
let failure = $state("");
let phaseShare = $state(0.15);
let phaseUnits = $state(1);
let lastOptions: ThemeOptions | null = null;
let lastSection: string | null = null;
let lastPresentation: ThemePresentation | null = null;
const assignments = $derived(mode !== "categories" && controls.topic_algorithm === "bertopic");
const topicMethod = $derived(
  controls.topic_algorithm === "bertopic"
    ? "BERTopic"
    : `Retired ${controls.topic_algorithm.toUpperCase()}`,
);
const clusterMethod = $derived(
  controls.cluster_algorithm === "semantic"
    ? "Semantic · experimental"
    : controls.cluster_algorithm === "kmeans"
      ? "KMeans · fixed groups"
      : "HDBSCAN · full embeddings",
);
const projectionName = $derived(
  controls.projection === "tsne" ? "t-SNE" : controls.projection.toUpperCase(),
);
const sections = [
  ["input", "What to read"],
  ["focus", "Focus"],
  ["words", "Words and paths"],
  ["qualification", "What counts as a theme"],
  ["phases", "What counts as a phase"],
  ["categories", "My categories"],
  ["method", "Method"],
  ["display", "Display"],
] as const;
$effect(() => {
  if (
    lastOptions === options &&
    lastSection === initialSection &&
    lastPresentation === presentation
  )
    return;
  lastOptions = options;
  lastSection = initialSection;
  lastPresentation = presentation;
  controls = parseThemeControls(options.controls);
  section = initialSection;
  action = options.action === "clusters" ? "clusters" : "topics";
  mode =
    categoriesOnly || controls.categories.length || initialSection === "categories"
      ? "categories"
      : "discover";
  examples = Object.fromEntries(
    controls.categories.map((category) => [category.id, category.examples.join("\n")]),
  );
  text = options.text;
  topicCount = typeof options.topic_count === "number" ? options.topic_count : 8;
  topicCountMode =
    options.topic_count === "auto" || controls.topic_algorithm !== "bertopic" ? "auto" : "fixed";
  groupCount = typeof options.group_count === "number" ? options.group_count : 8;
  if (controls.cluster_algorithm === "auto" && typeof options.group_count === "number")
    controls.cluster_algorithm = "kmeans";
  seed = options.seed;
  sampleSize = options.sample_size ?? undefined;
  focusEnabled = controls.focus !== null;
  focusDescription = controls.focus?.description ?? "";
  focusThreshold = controls.focus?.min_similarity ?? 0.35;
  excludes = controls.exclude_terms.join("\n");
  labelExcludes = controls.label_exclude_terms.join("\n");
  showUngrouped = presentation.show_ungrouped;
  showExcluded = presentation.show_excluded;
  colorMode = presentation.wordcloud_color_mode;
  wordColors = presentation.word_colors.map((word) => ({ ...word }));
  phaseShare = options.timeline?.min_share ?? 0.15;
  phaseUnits = options.timeline?.min_units ?? 1;
});
function lines(value: string): string[] {
  return value
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}
function summary(key: string): string {
  switch (key) {
    case "input":
      return `${text === "user" ? "Your messages" : "Full dialogue"}${controls.exclude_subagents ? " · main chats" : ""}${controls.exclude_repeated_paragraphs ? " · repeated passages removed" : ""}${controls.exclude_runtime_notices ? " · runtime notices removed" : ""}`;
    case "focus":
      return focusEnabled ? focusDescription || "Describe a focus" : "Everything in the selection";
    case "words":
      return `${lines(excludes).length} input exclusions · ${lines(labelExcludes).length} label exclusions`;
    case "qualification":
      return `${controls.qualification.min_chats}+ chats · ${controls.qualification.min_days}+ days${assignments ? " · assigned dialogue" : ` · association ${controls.qualification.min_weight}`}`;
    case "phases":
      return `${Math.round(phaseShare * 100)}% activity share · ${phaseUnits}+ ${options.unit}s per period`;
    case "categories":
      return mode === "categories"
        ? `${controls.categories.length} named categories`
        : "Discover themes automatically";
    case "method":
      return action === "topics"
        ? `${mode === "categories" ? "Local similarity" : topicMethod} · seed ${seed}`
        : `${controls.cluster_algorithm === "kmeans" ? `${groupCount} groups` : "Automatic groups"} · ${projectionName}`;
    default:
      return `${showUngrouped ? "Show" : "Hide"} ungrouped · ${showExcluded ? "show" : "hide"} excluded themes`;
  }
}
function apply(): void {
  failure = "";
  try {
    const next = parseThemeControls({
      ...controls,
      exclude_terms: lines(excludes),
      label_exclude_terms: lines(labelExcludes),
      focus: focusEnabled
        ? { description: focusDescription, min_similarity: focusThreshold }
        : null,
      categories:
        action === "topics" && mode === "categories"
          ? controls.categories.map((category) => ({
              ...category,
              examples: lines(examples[category.id] ?? ""),
            }))
          : [],
      min_cluster_size: controls.cluster_algorithm === "kmeans" ? null : controls.min_cluster_size,
      min_samples: controls.cluster_algorithm === "kmeans" ? null : controls.min_samples,
    });
    if (action === "topics" && mode === "categories" && next.categories.length === 0)
      throw new Error("Add at least one category with a name and description.");
    onapply(
      {
        ...options,
        action,
        text,
        controls: next,
        topic_count: assignments && topicCountMode === "auto" ? "auto" : topicCount,
        group_count: next.cluster_algorithm === "kmeans" ? groupCount : "auto",
        seed,
        sample_size: sampleSize ?? null,
        ...(options.timeline
          ? { timeline: { ...options.timeline, min_share: phaseShare, min_units: phaseUnits } }
          : {}),
      },
      parseThemePresentation({
        ...presentation,
        show_ungrouped: showUngrouped,
        show_excluded: showExcluded,
        wordcloud_color_mode: colorMode,
        word_colors: wordColors,
      }),
    );
    onclose();
  } catch (reason) {
    failure =
      reason instanceof Error
        ? reason.message.replace("Mash returned", "Check")
        : "Check these settings.";
  }
}
</script>

<Dialog.Root open onOpenChange={(open) => { if (!open) onclose(); }}>
  <Dialog.Content class="w-[min(650px,96vw)] max-h-[92dvh] overflow-auto p-0" aria-describedby={undefined}>
    <header>{#if section}<button class="btn icon" type="button" aria-label="All settings" onclick={() => section = ""}><Icon icon={ArrowLeftIcon} size={18} /></button>{/if}<Dialog.Title>{sections.find(([key]) => key === section)?.[1] ?? "Refine your view"}</Dialog.Title><Dialog.Close class="btn icon close" aria-label="Close settings"><Icon icon={XIcon} size={18} /></Dialog.Close></header>
    <form onsubmit={(event) => { event.preventDefault(); apply(); }}>
      <div class="body">
        {#if !section}
          <p>Choose what matters. Settings stay with your saved chart.</p>
          <div class="rows">{#each sections.filter(([key]) => (action === "topics" || !["qualification", "categories"].includes(key)) && (key !== "phases" || options.timeline) && (key !== "display" || !options.timeline)) as [key, title] (key)}<button class="setting" type="button" onclick={() => section = key}><span><strong>{title}</strong><small>{summary(key)}</small></span><Icon icon={CaretRightIcon} size={16} /></button>{/each}</div>
        {:else if section === "input"}
          <label>Dialogue to analyse<Select.Root type="single" value={text} onValueChange={(value) => { if (value === "user" || value === "dialogue") text = value; }}><Select.Trigger aria-label="Dialogue to analyse">{text === "user" ? "Your messages" : "Full dialogue"}</Select.Trigger><Select.Content><Select.Item value="user" label="Your messages" /><Select.Item value="dialogue" label="Full dialogue" /></Select.Content></Select.Root></label>
          <label class="switch"><span><strong>Exclude subagent chats</strong><small>Uses the agent's recorded subagent marker.</small></span><Switch bind:checked={controls.exclude_subagents} /></label>
          <label class="switch"><span><strong>Remove repeated passages</strong><small>Removes paragraphs of 80+ characters repeated in at least three selected chats. Whitespace is normalized.</small></span><Switch bind:checked={controls.exclude_repeated_paragraphs} /></label>
          <label class="switch"><span><strong>Remove runtime notices</strong><small>Removes recognized agent-session notices from the analysis text. Quoted and code examples stay included.</small></span><Switch bind:checked={controls.exclude_runtime_notices} aria-label="Remove runtime notices" /></label>
        {:else if section === "focus"}
          <label class="switch"><span><strong>Focus on a subject</strong><small>Keep dialogue that matches your description using local embeddings.</small></span><Switch bind:checked={focusEnabled} /></label>
          {#if focusEnabled}<label>Subject<textarea bind:value={focusDescription} maxlength="4000" required placeholder="Improving search, indexing and retrieval performance" rows="4"></textarea></label><label>Minimum similarity<input type="number" min="0" max="1" step="0.01" bind:value={focusThreshold} required /></label><p>Higher values keep closer matches. Selection previews show counts before this filter. Excluded chats remain available as evidence.</p>{/if}
        {:else if section === "words"}
          <h3>Analysis input</h3><p>These exclusions change the text used to find themes and groups.</p>
          <label>Words or phrases<textarea bind:value={excludes} rows="4" placeholder="One word or phrase per line"></textarea></label>
          <label class="switch"><span>Remove file paths</span><Switch bind:checked={controls.exclude_paths} /></label>
          <h3>Labels and word clouds</h3><p>These exclusions change the words displayed for existing results.</p>
          <label>Words or phrases to hide<textarea bind:value={labelExcludes} rows="4" placeholder="One word or phrase per line"></textarea></label>
          <label class="switch"><span>Hide words extracted from file paths</span><Switch bind:checked={controls.label_exclude_paths} /></label>
          <p>Up to 100 literal words or phrases per list. Matches ignore case and respect word boundaries.</p>
        {:else if section === "qualification"}
          <p>A theme qualifies when its supporting dialogue meets every condition. {options.timeline ? "Qualified themes can appear as phases on the timeline." : "You can inspect excluded themes after the run."}</p>
          <div class="fields"><label>Minimum chats<input type="number" min="1" max="100000" bind:value={controls.qualification.min_chats} required /></label><label>Minimum active days<input type="number" min="0" max="100000" bind:value={controls.qualification.min_days} required /></label><label>Minimum projects<input type="number" min="0" max="100000" bind:value={controls.qualification.min_projects} required /></label>{#if !assignments}<label>Minimum association<input type="number" min="0" max="1" step="0.01" bind:value={controls.qualification.min_weight} required /></label>{/if}</div>
          <p>Support counts distinct chats, {supportDays(options)} and known projects. Zero days or projects means any.</p>
          <p>{#if mode === "categories"}A chat or turn counts as support when its cosine similarity reaches both the minimum association and category thresholds.{:else if assignments}Each assigned chat or turn counts as one supporting item.{:else if controls.qualification.min_weight === 0}Any positive topic weight counts as support.{:else}A chat or turn counts as support when this theme has at least {Math.round(controls.qualification.min_weight * 100)}% of its topic weight. Lower-scoring matches remain available under View all.{/if}</p>
        {:else if section === "phases" && options.timeline}
          <p>A phase joins adjacent periods where a qualified theme reaches both thresholds.</p>
          <div class="fields">
            <label>Minimum activity share<input type="number" min="0" max="1" step="0.01" bind:value={phaseShare} required /></label>
            <label>Minimum supporting {options.unit}s per period<input type="number" min="1" max="100000" step="1" bind:value={phaseUnits} required /></label>
          </div>
          <p>Activity share runs from 0 to 1. These thresholds apply to each {options.timeline.interval}. Theme qualification applies across the full selection.</p>
        {:else if section === "categories"}
          {#if !categoriesOnly}<ToggleGroup.Root type="single" value={mode} onValueChange={(value) => { if (value) mode = value; }} aria-label="Theme discovery"><ToggleGroup.Item value="discover">Discover themes</ToggleGroup.Item><ToggleGroup.Item value="categories">Use my categories</ToggleGroup.Item></ToggleGroup.Root>{/if}
          {#if mode === "categories"}
            <p>Describe the subjects you care about. A chat may match several categories. Other chats remain unclassified.</p>
            {#each controls.categories as category, index (category.id)}<fieldset><div class="category-heading"><legend>Category {index + 1}</legend><button class="btn icon" type="button" aria-label={`Remove category ${index + 1}`} onclick={() => controls.categories.splice(index, 1)}><Icon icon={TrashIcon} size={16} /></button></div><label>Name<input bind:value={category.name} maxlength="200" required placeholder="Search and indexing" /></label><label>Description<textarea bind:value={category.description} rows="3" maxlength="4000" required placeholder="Improving retrieval, embedding inference and index performance"></textarea></label><label>Examples, one per line<textarea value={examples[category.id] ?? ""} oninput={(event) => examples[category.id] = event.currentTarget.value} rows="3" placeholder="Reducing the time to refresh an index"></textarea></label></fieldset>{/each}
            <button class="btn" type="button" disabled={controls.categories.length >= 50} onclick={() => controls.categories.push({ id: crypto.randomUUID(), name: "", description: "", examples: [] })}><Icon icon={PlusIcon} size={16} />Add category</button>
            <label>Minimum category similarity<input type="number" min="0" max="1" step="0.01" bind:value={controls.category_threshold} required /></label><p>Matches use local embeddings. Similarity scores range from −1 to 1. This cutoff accepts scores from 0 to 1.</p>
          {:else}<p>Ragabond finds recurring subjects from the selected dialogue. Use qualification settings to decide which subjects deserve to appear.</p>{/if}
        {:else if section === "method"}
          {#if action === "topics" && mode !== "categories"}<label>Topic model<Select.Root type="single" value={controls.topic_algorithm} onValueChange={(value) => { if (value === "bertopic") controls.topic_algorithm = value; }}><Select.Trigger aria-label="Topic model">{topicMethod}</Select.Trigger><Select.Content class="z-80"><Select.Item value="bertopic" label="BERTopic · semantic groups" /></Select.Content></Select.Root></label>
            {#if controls.topic_algorithm !== "bertopic"}<p>NMF and LDA fitting has been retired. Existing saved results remain readable.</p>{/if}
            {#if assignments}<p>Groups chats or turns using local semantic embeddings. Each can belong to one theme or remain unassigned. Requires the optional BERTopic package on the machine running Insights.</p><ToggleGroup.Root type="single" value={topicCountMode} onValueChange={(value) => { if (value) topicCountMode = value; }} aria-label="Number of themes"><ToggleGroup.Item value="auto">Automatic</ToggleGroup.Item><ToggleGroup.Item value="fixed">Fixed count</ToggleGroup.Item></ToggleGroup.Root>{/if}
            {#if !assignments || topicCountMode === "fixed"}<label>Number of themes<input type="number" min="1" max="50" bind:value={topicCount} required /></label>{:else}<p>Finds dense groups and leaves other dialogue unassigned. Needs at least 5 usable chats or turns. Choose a fixed count for a smaller selection.</p>{/if}
          {:else if action === "clusters"}<label>Clustering method<Select.Root type="single" value={controls.cluster_algorithm} onValueChange={(value) => { if (value === "semantic" || value === "auto" || value === "hdbscan" || value === "kmeans") controls.cluster_algorithm = value; }}><Select.Trigger aria-label="Clustering method">{clusterMethod}</Select.Trigger><Select.Content><Select.Item value="semantic" label="Semantic · experimental" /><Select.Item value="hdbscan" label="HDBSCAN · full embeddings" /><Select.Item value="kmeans" label="KMeans · fixed groups" /></Select.Content></Select.Root></label>
            {#if controls.cluster_algorithm === "semantic"}<p>Finds groups using UMAP and HDBSCAN with local semantic embeddings. Other chats remain ungrouped.</p>{/if}
            {#if controls.cluster_algorithm === "kmeans"}<label>Number of groups<input type="number" min="1" max="50" bind:value={groupCount} required /></label>{:else}<div class="fields"><label>Minimum group size<input type="number" min="2" max="100000" value={controls.min_cluster_size ?? ""} oninput={(event) => controls.min_cluster_size = event.currentTarget.value === "" ? null : event.currentTarget.valueAsNumber} placeholder="Automatic" /></label><label>Minimum nearby points<input type="number" min="1" max="100000" value={controls.min_samples ?? ""} oninput={(event) => controls.min_samples = event.currentTarget.value === "" ? null : event.currentTarget.valueAsNumber} placeholder="Automatic" /></label></div>{/if}
            <label>Map projection<Select.Root type="single" value={controls.projection} onValueChange={(value) => { if (value === "pca" || value === "tsne" || value === "umap") controls.projection = value; }}><Select.Trigger aria-label="Map projection">{projectionName}</Select.Trigger><Select.Content><Select.Item value="umap" label="UMAP" /><Select.Item value="pca" label="PCA" /><Select.Item value="tsne" label="t-SNE" /></Select.Content></Select.Root></label><p>Projection changes the map layout. Group membership stays the same.</p>
          {:else}<p>Categories use cosine similarity against the local embedding of each description and its examples.</p>{/if}
          <div class="fields"><label>Random seed<input type="number" min="0" max="4294967295" bind:value={seed} required /></label><label>Sample size<input type="number" min="1" max="100000" bind:value={sampleSize} placeholder="Use all selected dialogue" /></label></div>
        {:else if section === "display"}
          {#if action === "topics"}
            <h3>Word-cloud colors</h3>
            <ToggleGroup.Root type="single" value={colorMode} onValueChange={(value) => { if (value === "single" || value === "multicolor") colorMode = value; }} aria-label="Word-cloud colors"><ToggleGroup.Item value="single">Single color</ToggleGroup.Item><ToggleGroup.Item value="multicolor">Multicolor</ToggleGroup.Item></ToggleGroup.Root>
            <div class="palette" aria-label={`${colorMode === "single" ? "Single color" : "Multicolor"} preview`}>{#each (colorMode === "single" ? [wordcloudPalette[0]] : wordcloudPalette) as color (color)}<i style:background={color}></i>{/each}</div>
            <p>Colors are decorative. Word size shows strength of association.</p>
            <h3>Colors for specific words</h3><p>Match the displayed word exactly, including capital letters. These colors apply in both modes.</p>
            {#each wordColors as word, index (index)}
              <div class="word-color"><label>Word {index + 1}<input bind:value={word.term} required placeholder="retrieval" /></label><label>Color {index + 1}<div class="color-value"><input type="color" aria-label={`Pick color ${index + 1}`} value={/^#[0-9a-fA-F]{6}$/.test(word.color) ? word.color : wordcloudPalette[0]} oninput={(event) => word.color = event.currentTarget.value} /><input bind:value={word.color} aria-label={`Hex color ${index + 1}`} required pattern={"#[0-9a-fA-F]{6}"} placeholder={wordcloudPalette[1]} /></div></label><button class="btn icon" type="button" aria-label={`Remove word color ${index + 1}`} onclick={() => wordColors.splice(index, 1)}><Icon icon={TrashIcon} size={16} /></button></div>
            {/each}
            <button class="btn" type="button" disabled={wordColors.length >= 100} onclick={() => wordColors.push({ term: "", color: wordcloudPalette[wordColors.length % wordcloudPalette.length] ?? wordcloudPalette[0] ?? "" })}><Icon icon={PlusIcon} size={16} />Add word color</button>
          {/if}
          <label class="switch"><span>Show ungrouped chats on the map</span><Switch bind:checked={showUngrouped} /></label><label class="switch"><span>Show themes below the qualification threshold</span><Switch bind:checked={showExcluded} /></label><p>Change a theme's display name from its result. Names stay attached to the same category or exact membership signature.</p>
        {/if}
        {#if failure}<p class="error" role="alert">{failure}</p>{/if}
      </div>
      <footer><span>Runs locally with your indexed history.</span><button class="btn p" type="submit">Apply settings</button></footer>
    </form>
  </Dialog.Content>
</Dialog.Root>

<style>
  header, footer { display: flex; align-items: center; gap: 12px; padding: 20px 24px; }
  header { border-bottom: var(--border-divider); }
  header :global(.close) { margin-left: auto; }
  .body { display: grid; gap: 20px; padding: 24px; }
  p, small, footer span { color: var(--text-muted); font-size: 13px; line-height: 1.65; margin: 0; }
  .rows { border: var(--border-outline); border-radius: var(--radius-7); overflow: hidden; }
  .setting { width: 100%; display: flex; align-items: center; justify-content: space-between; gap: 16px; padding: 18px; border: 0; border-bottom: var(--border-divider); background: var(--surface-raised); color: var(--text-body); font: inherit; text-align: left; cursor: pointer; }
  .setting:last-child { border-bottom: 0; }
  .setting:hover { background: var(--surface-hover); }
  .setting span, .switch span { display: grid; gap: 5px; }
  .setting small { overflow-wrap: anywhere; }
  strong { font-weight: var(--weight-label); font-size: 14px; color: var(--text-body); }
  label { display: grid; gap: 8px; color: var(--text-muted); font-size: 13px; min-width: 0; }
  input, textarea { width: 100%; min-width: 0; padding: 11px 12px; border: var(--border-strong); border-radius: var(--radius-field); background: var(--surface-field); color: var(--text-body); font: inherit; }
  textarea { resize: vertical; line-height: 1.6; }
  .switch { display: flex; flex-direction: row; align-items: center; justify-content: space-between; gap: 24px; padding: 10px 0; }
  .fields { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 18px; }
  .palette { display: flex; gap: 8px; }
  .palette i { width: 24px; height: 24px; border-radius: var(--radius-pill); border: var(--border-outline); }
  .word-color { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto; align-items: end; gap: 12px; }
  .color-value { display: flex; gap: 8px; }
  .color-value input[type="color"] { width: 44px; min-width: 44px; height: 44px; padding: 3px; cursor: pointer; }
  @media (max-width: 600px) { .word-color { grid-template-columns: minmax(0, 1fr) auto; } .word-color > label:first-child { grid-column: 1 / -1; } }
  h3 { margin: 8px 0 -12px; font-size: 15px; }
  fieldset { display: grid; gap: 16px; margin: 0; padding: 18px; border: var(--border-outline); border-radius: var(--radius-7); }
  .category-heading { display: flex; justify-content: space-between; align-items: center; }
  legend { color: var(--text-body); font-weight: var(--weight-label); }
  footer { position: sticky; bottom: 0; justify-content: space-between; border-top: var(--border-divider); background: var(--surface-raised); }
  .error { color: var(--text-body); }
  @media (max-width: 600px) { .body { padding: 18px; } header, footer { padding: 16px 18px; } footer span { display: none; } footer button { width: 100%; } .fields { grid-template-columns: 1fr; } }
</style>
