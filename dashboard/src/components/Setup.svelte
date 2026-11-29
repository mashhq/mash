<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import ArrowLeftIcon from "phosphor-svelte/lib/ArrowLeftIcon";
import ArrowRightIcon from "phosphor-svelte/lib/ArrowRightIcon";
import ArrowsClockwiseIcon from "phosphor-svelte/lib/ArrowsClockwiseIcon";
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import CheckIcon from "phosphor-svelte/lib/CheckIcon";
import GearSixIcon from "phosphor-svelte/lib/GearSixIcon";
import PlayIcon from "phosphor-svelte/lib/PlayIcon";
import WarningIcon from "phosphor-svelte/lib/WarningIcon";
import { tick } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { Switch } from "$lib/components/ui/switch";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { agents as agentInfo } from "../lib/agents";
import { asset } from "../lib/asset";
import { mashCommand } from "../lib/command";
import { catalogOptions } from "../lib/queries";
import { settingsOptions } from "../lib/settings";
import {
  type Answers,
  answersOf,
  days as dayLimits,
  type FirstRun,
  firstRunKey,
  firstRunOptions,
  type Integration,
  type Outcome,
  problem,
  runSetup,
  selectedHistories,
  shortPath,
  skipSetup,
  stepWord,
  summary,
} from "../lib/setup";
import { inDesktopApp } from "../lib/shareLink";
import { statusOptions } from "../lib/status";
import type { Agent } from "../lib/types";
import AgentMark from "./AgentMark.svelte";
import CommandLine from "./CommandLine.svelte";
import SharedServer from "./SharedServer.svelte";
import Skeleton from "./Skeleton.svelte";

// Open on the detected choices. The guided steps are available for editing.
// Nothing is written until the reader confirms, and the machine finds its
// own history locations.
const queryClient = useQueryClient();
// Inside the desktop app `mash` may not be on PATH: prefer a button here, and
// name the app's own mash in commands (lib/command.ts).
const desktop = inDesktopApp();
const setup = createQuery(() => firstRunOptions);
const file = $derived(setup.data);
const searchServiceReady = $derived(file?.qdrant.state === "reachable");
const names = Object.fromEntries(
  Object.entries(agentInfo).map(([agent, info]) => [agent, info.name]),
) as Record<Agent, string>;

const steps = ["histories", "range", "agents", "review"] as const;
const stepNames = {
  histories: "Choose histories",
  range: "History range",
  agents: "Connect your agents",
  review: "Review and start",
} as const;
/** A short fact beside a step, from what this machine reported. */
function stepHint(name: (typeof steps)[number]): string {
  if (!file || !answers) return "";
  if (name === "histories") return `${file.histories.length} found`;
  if (name === "range") return answers.sinceDays === null ? "all" : `${answers.sinceDays} days`;
  if (name === "agents") return answers.connect.length ? `${answers.connect.length} chosen` : "";
  return "";
}
// Where this computer's chats are searched: here only, or also on a shared
// index this computer joins with a join string.
let reach = $state<"local" | "join">("local");
const titles = {
  histories: "Which histories should Mash index?",
  range: "How far back?",
  agents: "Connect Mash to your agents?",
  review: "Set up Mash",
} as const;
const helps = {
  histories:
    "Found on this machine in their usual locations. Mash reads them and never changes them.",
  range:
    "Mash selects history by when it was updated. That history can include older messages. You can widen the range later.",
  agents:
    "A connected agent can look up your indexed chats. The Mash plugin can also add chat excerpts automatically. The agent may send what it receives to its model provider.",
  review: "Review what Mash will read before you start. Your original chats stay untouched.",
} as const;
let at = $state<number | null>(null);
const step = $derived(at === null ? "review" : (steps[at] ?? "review"));
let heading: HTMLHeadingElement | undefined = $state();
async function goToStep(next: number | null): Promise<void> {
  at = next;
  await tick();
  heading?.focus();
}

let answers = $state<Answers | null>(null);
let based = $state<string | null>(null);
// Start from the file's choices, and again if the file changes underneath.
$effect(() => {
  if (file && file.revision !== based && !outcome) {
    answers = answersOf(file);
    based = file.revision;
  }
});
let custom = $state(90);
const blocked = $derived(file && answers ? problem(file, answers) : "");
const review = $derived(file && answers ? summary(file, answers, names) : []);
const histories = $derived(file && answers ? selectedHistories(file, answers) : []);
const canKeepIndex = $derived.by(() => {
  if (!file?.configured || !answers || file.sinceDays !== answers.sinceDays) return false;
  const { agents } = answers;
  return file.histories.every((entry) => (agents[entry.agent] ?? entry.indexed) === entry.indexed);
});
const installedAgents = $derived(file?.integrations.filter((entry) => entry.installed) ?? []);

let running = $state(false);
let failure = $state("");
let outcome = $state<Outcome | null>(null);
let savedIndex = $state<"requested" | "deferred" | "kept">("deferred");
const indexRun = $derived(savedIndex === "requested" ? file?.index : undefined);
const indexed = $derived(indexRun?.state === "finished" && indexRun.ok);
const openChats = $derived(indexed || savedIndex === "kept");
async function run(index: boolean): Promise<void> {
  if (!file?.editable || !answers || running || blocked || (index && !searchServiceReady)) return;
  const indexChoice = index ? "requested" : canKeepIndex ? "kept" : "deferred";
  running = true;
  failure = "";
  try {
    const done = await runSetup(file, answers, index);
    savedIndex = indexChoice;
    outcome = done.outcome;
    queryClient.setQueryData(firstRunKey, done.setup);
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: statusOptions.queryKey }),
      queryClient.invalidateQueries({ queryKey: settingsOptions.queryKey }),
    ]);
  } catch (error) {
    failure = error instanceof Error ? error.message : "Setup did not finish.";
    // Part of it may have been done; show the machine as it now is.
    await queryClient.invalidateQueries({ queryKey: firstRunKey });
  } finally {
    running = false;
  }
}
// When the first index ends, the chat lists and status are worth rereading.
let watched = $state("");
$effect(() => {
  const state = file?.index.state ?? "";
  if (watched === "running" && state === "finished") {
    void queryClient.invalidateQueries({ queryKey: catalogOptions.queryKey });
    void queryClient.invalidateQueries({ queryKey: statusOptions.queryKey });
  }
  watched = state;
});

function toggleConnect(agent: Integration): void {
  if (!answers) return;
  answers.connect = answers.connect.includes(agent)
    ? answers.connect.filter((entry) => entry !== agent)
    : [...answers.connect, agent];
}
</script>

{#snippet command(text: string)}
  <div style:margin-top="6px"><CommandLine {text} /></div>
{/snippet}
{#snippet searchServiceProblem(service: FirstRun["qdrant"])}
  <div class="card warn">
    <p style:display="flex" style:gap="7px" style:align-items="flex-start" style:font-weight="var(--weight-strong)"><Icon icon={WarningIcon} size={16} style="flex:none;margin-top:2px" state="strong" /><span>{service.state === "rejected" ? "Mash could not use the configured search service." : "Start the search service (Qdrant) before indexing. Run this in a terminal on this machine, then check again."}</span></p>
    {#if service.state === "rejected"}
      {#if service.message}<p class="meta" style:overflow-wrap="anywhere">{service.message}</p>{/if}
      <a class="a" href="https://getmash.io/troubleshooting/#qdrant-connection-failed">Check the search service</a>
    {:else}
      {@render command(mashCommand("qdrant install"))}
    {/if}
    <div><button class="btn" type="button" style:margin-top="8px" disabled={setup.isFetching || running} onclick={() => setup.refetch()}><Icon icon={ArrowsClockwiseIcon} size={14} />{setup.isFetching ? "Checking…" : "Check search service again"}</button></div>
    <p class="meta" style:margin-top="6px" style:overflow-wrap="anywhere">Search service address <code>{service.url}</code></p>
  </div>
{/snippet}
{#snippet toggle(label: string, on: boolean, flip: () => void, disabled = false)}
  <Switch aria-label={label} {disabled} bind:checked={() => on, flip} />
{/snippet}
{#snippet connectAgent(entry: FirstRun["integrations"][number], on: boolean, editable: boolean)}
  <div class="setup-row" class:off={!entry.installed}>
    <AgentMark agent={entry.agent} />
    <span class="setup-who"><strong>{agentInfo[entry.agent].name}</strong><small>{entry.installed ? (entry.connected ? "already connected" : entry.agent === "cursor" ? "it is installed" : "its command-line tool is installed") : entry.agent === "cursor" ? "it was not found here" : "its command-line tool was not found here"}</small></span>
    {@render toggle(`Connect ${agentInfo[entry.agent].name}`, on, () => toggleConnect(entry.agent), !entry.installed || !editable || running)}
  </div>
{/snippet}
{#snippet connectionHelp()}
  <p class="meta">You can search without connecting an agent. Turning a switch off leaves any existing connection in place. <a class="a" href="https://getmash.io/agents/#disconnect-an-agent" target="_blank" rel="noreferrer">Remove an agent connection</a></p>
{/snippet}

<main class="setup">
  <header class="setup-top">
    <span class="setup-brand"><span class="brand"><img src={asset("mash-mark.svg")} alt="" /><span>mash<i class="pat" aria-hidden="true"></i></span></span><span class="setup-word">Setup</span></span>
    {#if file && !running}
      <a class="a" href="#/" onclick={skipSetup}>{file.configured || outcome ? "Back to the dashboard" : "Skip to the dashboard"}</a>
    {/if}
  </header>

  <div class="setup-body" class:guided={!!file && !!answers && !outcome}>
    {#if file && answers && !outcome}
      {@const current = at ?? steps.length - 1}
      <aside class="setup-side">
        <p class="setup-hi"><img src={asset("mashy.png")} alt="" /><span><strong>Hi, I’m Mashy.</strong><span>{steps.length} steps and your chats are ready to search.</span></span></p>
        <ol class="setup-steps" aria-label="Setup steps">
          {#each steps as name, index (name)}
            {@const done = index < current}
            <li class:done aria-current={index === current ? "step" : undefined}>
              <span class="n">{#if done}<Icon icon={CheckIcon} size={13} aria-label="done" />{:else}{index + 1}{/if}</span><span class="setup-sn">{stepNames[name]}</span>{#if stepHint(name)}<small>{stepHint(name)}</small>{/if}
            </li>
          {/each}
        </ol>
      </aside>
    {/if}
  <div class="setup-col">

    {#if setup.isPending}<Skeleton rows={4} />{/if}
    {#if setup.error}<p class="card tight warn" role="alert">{file ? "Could not refresh setup" : "Setup can't be shown right now"}: {setup.error.message}</p>{/if}

    {#if file && answers && !outcome}
      <p class="setup-eyebrow">Step {(at ?? steps.length - 1) + 1} of {steps.length}</p>
      <h1 class="setup-q" tabindex="-1" bind:this={heading}>{titles[step]}</h1>
      <p class="meta setup-help">{helps[step]}</p>
      {#if !file.editable}
        <p class="card tight warn setup-help">This dashboard can be reached from other machines and was not started with a services configuration, so it does not run setup. Open the dashboard on the machine itself, or run <code class="i">mash init</code> there.</p>
      {:else if file.configured && step === "review"}
        <p class="meta setup-help">This machine is already set up. Saving replaces the configuration with these choices and keeps the previous file beside it.</p>
      {/if}

      <section class="setup-card" class:cream={step === "review"} aria-label={titles[step]}>
        {#if step === "histories"}
          {#each file.histories as entry (entry.agent)}
            {@const on = answers.agents[entry.agent] ?? entry.indexed}
            <div class="setup-row" class:off={!on}>
              <AgentMark agent={entry.agent} />
              <span class="setup-who"><strong>{agentInfo[entry.agent].name}</strong><small title={entry.roots.join("\n")}>{entry.roots.map((root) => shortPath(root)).join(", ")}</small></span>
              {@render toggle(`Index ${agentInfo[entry.agent].name}`, on, () => { if (answers) answers.agents[entry.agent] = !on; }, !file.editable)}
            </div>
          {/each}
          {#if !file.histories.length}
            <p class="meta warn" style:padding="14px 0">No agent history was found in its usual location on this machine. Use an agent here first, or write the configuration file by hand.</p>
          {/if}
        {:else if step === "range"}
          <div class="setup-pick">
            <ToggleGroup.Root type="single" aria-label="History range" bind:value={() => (answers?.sinceDays === 90 ? "90" : answers?.sinceDays === null ? "all" : "other"), (range) => { if (answers && range) answers.sinceDays = range === "90" ? 90 : range === "all" ? null : custom === 90 ? 30 : custom; }}>
              <ToggleGroup.Item value="90">last 90 days</ToggleGroup.Item>
              <ToggleGroup.Item value="all">all history</ToggleGroup.Item>
              <ToggleGroup.Item value="other">another number of days</ToggleGroup.Item>
            </ToggleGroup.Root>
            {#if answers.sinceDays !== null && answers.sinceDays !== 90}
              <span class="meta">the last <input class="field" type="number" min={dayLimits.least} max={dayLimits.most} aria-label="Days of history" style:width="92px" style:margin="0 4px" value={answers.sinceDays} oninput={(event) => { custom = event.currentTarget.valueAsNumber; if (answers) answers.sinceDays = Number.isNaN(custom) ? 0 : custom; }} /> days</span>
            {/if}
            <span class="meta">All history takes longer to index the first time.</span>
          </div>
        {:else if step === "agents"}
          {#each file.integrations as entry (entry.agent)}
            {@render connectAgent(entry, answers.connect.includes(entry.agent), file.editable)}
          {/each}
        {:else}
          <dl class="kvs">
            {#each review as line (line.label)}<dt>{line.label}</dt><dd>{line.value}</dd>{/each}
          </dl>
          {#if answers.sinceDays !== null}
            <p class="meta">{helps.range}</p>
          {/if}
          {#if histories.length}
            <details class="disclose">
              <summary class="a">Show history folders</summary>
              <ul class="meta" style:overflow-wrap="anywhere" style:padding-left="18px">
                {#each histories as entry (entry.agent)}
                  {#each entry.roots as root (root)}<li><code>{root}</code></li>{/each}
                {/each}
              </ul>
            </details>
          {/if}
        {/if}
      </section>

      {#if step === "agents"}
        {@render connectionHelp()}
      {:else if step === "review"}
        {#if file.editable && installedAgents.length && at === null}
          <details class="fold lite">
            <summary><Icon icon={CaretRightIcon} class="cv" size={14} />Choose agents to connect</summary>
            <div>
              <p class="meta">{helps.agents}</p>
              {#each installedAgents as entry (entry.agent)}
                {@render connectAgent(entry, answers.connect.includes(entry.agent), file.editable)}
              {/each}
              {@render connectionHelp()}
            </div>
          </details>
        {/if}
        {#if answers.connect.length && file.editable}
          <p class="meta">Mash uses each selected agent's own commands to add Mash tools and try to install the plugin.</p>
        {/if}
        {#if file.shared}
          <p class="card tight cream">This machine is already set to send indexed chats to your shared server.</p>
        {:else if file.editable && at === null}
          <fieldset class="card tight setup-reach">
            <legend class="set-l">Where should this computer’s chats be searched?</legend>
            <label><input type="radio" name="reach" value="local" bind:group={reach} /> <span><strong>On this computer only</strong><br /><span class="meta">Mash indexes chats here. Nothing leaves this computer.</span></span></label>
            <label><input type="radio" name="reach" value="join" bind:group={reach} /> <span><strong>Join a shared index</strong><br /><span class="meta">You have a join string from the machine that runs your Mash server.</span></span></label>
          </fieldset>
          {#if reach === "join"}<SharedServer joinable notes={false} />{/if}
        {/if}
        {#if !file.configured && file.editable}
          <p class="card tight mashy-card note"><img src={asset("mashy.png")} alt="" /><span>Want to ask questions about your chats? <a class="a" href="https://getmash.io/configuration/#the-dashboard-assistant" target="_blank" rel="noreferrer">Set up Mashy</a> with your own model service and API key.</span></p>
        {/if}
        {#if !searchServiceReady}
          {@render searchServiceProblem(file.qdrant)}
        {/if}
      {/if}

      {#if blocked && step !== "agents"}<p class="card tight warn" role="alert">{blocked}</p>{/if}
      {#if failure}<p class="fail" role="alert">{failure}</p>{/if}
      <div class="setup-acts">
        {#if step === "review" && searchServiceReady}
          <p class="ok setup-ready"><Icon icon={CheckIcon} size={16} />The search service is ready.</p>
        {/if}
        <span class="sp"></span>
        {#if at !== null}
          {@const previous = at > 0 ? at - 1 : null}
          <button class="btn" type="button" disabled={running} onclick={() => goToStep(previous)}><Icon icon={ArrowLeftIcon} size={15} />{previous === null ? "Back to review" : "Back"}</button>
        {:else if at === null && file.editable}
          <button class="btn" type="button" disabled={running || !file.histories.length} onclick={() => goToStep(0)}><Icon icon={GearSixIcon} size={14} />Customize setup</button>
        {/if}
        {#if at !== null && step !== "review"}
          {@const next = at + 1}
          <button class="btn p" type="button" disabled={step !== "agents" && !!blocked} onclick={() => goToStep(next)}>{step === "agents" ? "Review setup" : "Next"}<Icon icon={ArrowRightIcon} size={15} state="strong" /></button>
        {:else if file.editable}
          {#if !searchServiceReady || at !== null || file.configured}
            <button class="btn" class:p={!searchServiceReady || canKeepIndex} type="button" disabled={running || !!blocked || setup.isFetching} onclick={() => run(false)}><Icon icon={CheckIcon} size={14} />Set up without indexing</button>
          {/if}
          {#if searchServiceReady}
            <button class="btn" class:p={!canKeepIndex} type="button" disabled={running || !!blocked || setup.isFetching} onclick={() => run(true)}><Icon icon={PlayIcon} size={14} />Set up and index</button>
          {/if}
        {/if}
      </div>
      {#if running}<p class="meta" role="status">Writing the configuration and connecting agents. Connecting an agent can take a minute.</p>{/if}
    {/if}

    {#if outcome && file}
      <h1 class="setup-q">Setup is saved</h1>
      <p class="meta setup-help" style:overflow-wrap="anywhere">Configuration {outcome.written ? "written to" : "kept at"} {outcome.path}{#if outcome.previous}; the previous file is at {outcome.previous}{/if}</p>

      {#if savedIndex !== "kept"}
        <section class="setup-card" aria-label="First index">
          <div class="setup-pick">
            <strong>First index</strong>
            {#if indexRun?.state === "running"}
              <p class="meta" role="status">Indexing your history in the background. This screen follows it; you can also open the dashboard now, and chats appear as they are saved.</p>
            {:else if indexRun?.state === "finished"}
              {#if indexRun.ok}
                <p class="ok" role="status" style:display="flex" style:gap="7px" style:align-items="center"><Icon icon={CheckIcon} size={16} />Indexed {(indexRun.chats ?? 0).toLocaleString()} chats and {(indexRun.messages ?? 0).toLocaleString()} messages.</p>
                {#if indexRun.message}<p class="meta warn" style:overflow-wrap="anywhere">{indexRun.message}</p>{/if}
              {:else}
                <p class="warn" role="alert" style:overflow-wrap="anywhere">Indexing stopped: {indexRun.message ?? "it did not say why."}</p>
              {/if}
            {:else if indexRun?.state === "skipped"}
              <p class="warn" role="alert" style:overflow-wrap="anywhere">Indexing was not started: {indexRun.reason}</p>
            {:else}
              <p class="meta">Indexing was skipped.</p>
            {/if}
            {#if !indexed && indexRun?.state !== "running"}
              {#if searchServiceReady && desktop}
                <div><button class="btn p" type="button" disabled={running || !file.editable} onclick={() => run(true)}><Icon icon={PlayIcon} size={14} state="strong" />{running ? "Starting…" : "Index now"}</button></div>
              {:else if searchServiceReady}
                <p class="meta">Run this in a terminal on this machine to index your history.</p>
                {@render command("mash index")}
              {:else}
                {@render searchServiceProblem(file.qdrant)}
              {/if}
            {/if}
          </div>
        </section>
      {/if}

      {#if indexed}
        <details class="fold">
          <summary>Search by meaning</summary>
          {#if !file.modelsInstalled}
            <p class="meta">Start by installing the optional local models in your terminal.</p>
            {@render command(mashCommand("models install"))}
          {/if}
          <p class="meta"><a class="a" href="https://getmash.io/indexing/#enable-semantic-search" target="_blank" rel="noreferrer">Configure and index for search by meaning</a>. You can choose which search the dashboard uses.</p>
        </details>
      {/if}

      {#if outcome.agents.length}
        {#if outcome.agents.some((agent) => stepWord(agent.mcp).ok)}
          <p class="meta">Start a new session in the connected agent, then <a class="a" href="https://getmash.io/agents/#try-it" target="_blank" rel="noreferrer">ask it to find a past chat</a>.</p>
        {/if}
        <section class="setup-card" aria-label="Connected agents">
          {#each outcome.agents as agent (agent.agent)}
            {@const mcp = stepWord(agent.mcp)}
            {@const plugin = stepWord(agent.plugin)}
            <div class="setup-row">
              <AgentMark agent={agent.agent} size="sm" />
              <span class="setup-who"><strong>{agentInfo[agent.agent].name}</strong><small><span class={mcp.ok ? "ok" : "warn"}>search tools: {mcp.word}</span> · <span class={plugin.ok ? "ok" : "warn"}>plugin: {plugin.word}</span></small></span>
            </div>
            {#each [agent.mcp, agent.plugin] as part, index (index)}
              {#if part.state === "failed" || part.state === "stale"}
                <p class="meta warn" style:margin-top="6px" style:overflow-wrap="anywhere">{part.message} To do it yourself, run:</p>
                {@render command(part.command)}
              {/if}
            {/each}
            <details class="fold" style:margin="6px 0 10px">
              <summary>What changed for {agentInfo[agent.agent].name}, and how to undo it</summary>
              <div>
                <p class="meta" style:overflow-wrap="anywhere">{agent.agent === "cursor" ? "Cursor has no command for this, so Mash wrote its own entries in" : "Its own tool edited"}: {agent.files.join(", ")}</p>
                {#each agent.undo as undo (undo)}{@render command(undo)}{/each}
              </div>
            </details>
          {/each}
        </section>
      {/if}

      {#if outcome.next.length}
        <details class="fold">
          <summary>Next steps ({outcome.next.length})</summary>
          <ul class="meta" style:padding-left="18px" style:display="grid" style:gap="6px">
            {#each outcome.next as line (line)}<li style:overflow-wrap="anywhere">{line}</li>{/each}
          </ul>
        </details>
      {/if}

      <div class="setup-acts">
        <span class="sp"></span>
        <a class="btn p" href={openChats ? "#/search" : "#/"} onclick={skipSetup}><Icon icon={ArrowRightIcon} size={14} state="strong" />{openChats ? "Open your chats" : "Open the dashboard"}</a>
      </div>
      <p class="meta setup-help">Sharing with other machines and backfilling memory are set up from the terminal with <code class="i">{mashCommand("init")}</code>.</p>
    {/if}
  </div>
  </div>
</main>
