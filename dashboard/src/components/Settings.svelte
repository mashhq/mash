<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import CheckIcon from "phosphor-svelte/lib/CheckIcon";
import CopyIcon from "phosphor-svelte/lib/CopyIcon";
import PencilSimpleIcon from "phosphor-svelte/lib/PencilSimpleIcon";
import WarningIcon from "phosphor-svelte/lib/WarningIcon";
import Icon from "$lib/components/Icon.svelte";
import { Switch } from "$lib/components/ui/switch";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { agentInfo, agents } from "../lib/agents";
import { runStatus, serviceLine } from "../lib/annotations";
import { assistantModelsOptions, assistantOptions } from "../lib/assistant";
import { homeTimeZoneOptions } from "../lib/homeTimeZone";
import { router } from "../lib/route.svelte";
import {
  type Draft,
  differences,
  draftOf,
  problem,
  saveSettings,
  settingsOptions,
  timeZoneChoices,
} from "../lib/settings";
import { statusOptions } from "../lib/status";
import AgentMark from "./AgentMark.svelte";
import AssistantKeyForm from "./AssistantKeyForm.svelte";
import BackgroundAnnotation from "./BackgroundAnnotation.svelte";
import QueryError from "./QueryError.svelte";
import ServerConnection from "./ServerConnection.svelte";
import SettingsNav from "./SettingsNav.svelte";
import SettingsSaveBar from "./SettingsSaveBar.svelte";
import Skeleton from "./Skeleton.svelte";
import ToneIcon from "./ToneIcon.svelte";
import Wrapped from "./Wrapped.svelte";

// Settings a person has a reason to change are controls; the rest of the
// configuration is shown as it is. Nothing is written until the reader
// saves, and history locations are never typed here: the machine
// finds them itself.
const queryClient = useQueryClient();
const status = createQuery(() => statusOptions);
const assistant = createQuery(() => assistantOptions);
const settings = createQuery(() => settingsOptions);
// Whether the service annotates now and what it spent: the quiet line
// under the setting, and whether a change waits for the service to restart.
const annotating = createQuery(() => ({
  queryKey: ["annotations", "run"],
  queryFn: ({ signal }: { signal: AbortSignal }) => runStatus(signal),
  enabled: !!settings.data?.assistant,
}));
const annotationLine = $derived(
  settings.data?.assistant ? serviceLine(annotating.data, settings.data.assistant.annotate) : "",
);
const config = $derived(status.data?.configuration);
const file = $derived(settings.data);
// The file to edit for anything the page does not change, with a way to copy it.
const path = $derived(file?.path ?? config?.path ?? "");
let copied = $state(false);
async function copyConfigPath(): Promise<void> {
  try {
    await navigator.clipboard.writeText(path);
    copied = true;
  } catch {
    copied = false;
  }
}
// The service is asked for its models only where one could be chosen.
const models = createQuery(() => ({
  ...assistantModelsOptions,
  enabled: !!settings.data?.assistant && settings.data.editable,
}));
const names = Object.fromEntries(Object.entries(agents).map(([agent, info]) => [agent, info.name]));

let draft = $state<Draft | null>(null);
let based = $state("");
// A fresh copy of the file's settings whenever the file itself changes.
$effect(() => {
  if (file && file.revision !== based) {
    draft = draftOf(file);
    based = file.revision;
  }
});
const changed = $derived(file && draft ? differences(file, draft, names) : []);
const touched = $derived(new Set(changed.map((change) => change.key)));
const blocked = $derived(file && draft ? problem(file, draft) : "");
let saving = $state(false);
let failure = $state("");
let saved = $state(0);
let days = $state(90);

function discard(): void {
  if (file) draft = draftOf(file);
  failure = "";
}
// Bondito is set up here by choosing a service and pasting its API key. The
// key is saved on the machine running the dashboard and never shown again.
let replacingKey = $state(false);
// The sections in page order, for the list beside them. A route naming one
// (Bondito links to "assistant" when it is not set up) brings it into view
// once everything above it has loaded, so it does not move after.
const sections = [
  { id: "agents", label: "Agent histories" },
  { id: "indexing", label: "Indexing" },
  { id: "search", label: "Search" },
  { id: "privacy", label: "Privacy" },
  { id: "insights", label: "Insights" },
  { id: "assistant", label: "Bondito" },
  { id: "sync", label: "Machines and sync" },
  { id: "storage", label: "Storage" },
] as const;
$effect(() => {
  const route = router.current;
  if (route.page !== "settings" || !route.section) return;
  if (status.isPending || settings.isPending) return;
  document.getElementById(`set-${route.section}`)?.scrollIntoView({ block: "start" });
});
async function save(): Promise<void> {
  if (!file || !draft || saving || blocked || !changed.length) return;
  const count = changed.length;
  saving = true;
  failure = "";
  try {
    const next = await saveSettings(file, draft);
    queryClient.setQueryData(settingsOptions.queryKey, next);
    await queryClient.invalidateQueries({ queryKey: statusOptions.queryKey });
    await queryClient.invalidateQueries({ queryKey: assistantOptions.queryKey, exact: true });
    await queryClient.invalidateQueries({ queryKey: homeTimeZoneOptions.queryKey });
    saved = count;
  } catch (error) {
    failure = error instanceof Error ? error.message : "The settings were not saved.";
  } finally {
    saving = false;
  }
}
</script>

{#snippet title(name: string, description?: string)}
  <span class="set-t"><span>{name}</span>{#if description}<small>{description}</small>{/if}</span>
{/snippet}
{#snippet value(name: string, shown: string, description?: string)}
  <div class="set-row"><dt class="set-t"><span>{name}</span>{#if description}<small>{description}</small>{/if}</dt><dd class="set-v"><Wrapped value={shown} /></dd></div>
{/snippet}
{#snippet copyPath()}
  {#if path}<button class="btn sm" type="button" onclick={copyConfigPath}>{#if copied}<Icon icon={CheckIcon} size={13} />Copied{:else}<Icon icon={CopyIcon} size={13} />Copy path{/if}</button>{/if}
{/snippet}
{#snippet toggle(label: string, on: boolean, flip: () => void, description?: string)}
  <Switch aria-label={label} aria-describedby={description} bind:checked={() => on, () => { saved = 0; flip(); }} />
{/snippet}
{#snippet changedPill(key: string)}
  {#if touched.has(key)}<span class="pill warn"><Icon icon={PencilSimpleIcon} size={11} />changed</span>{/if}
{/snippet}
{#snippet heading(name: string, note?: string)}
  <div class="hd set-hd"><h2 class="h2">{name}</h2>{#if note}<span class="meta">{note}</span>{/if}</div>
{/snippet}

<div class="hd set-top">
  <div>
    <h1 class="h1">Settings</h1>
    <p class="meta set-path"><span class="mono"><Wrapped value={path || "Ragabond configuration"} /></span> {@render copyPath()} <a class="a" href="https://ragabond.ai/dashboard-settings/" target="_blank" rel="noreferrer">Settings guide</a></p>
  </div>
  {#if status.data}
    <span class="pill" class:ok={status.data.ready} class:warn={!status.data.ready}>
      {#if status.data.ready}<Icon icon={CheckIcon} size={13} />Search ready{:else}<Icon icon={WarningIcon} size={13} state="strong" />Search needs attention{/if}
    </span>
  {/if}
</div>

<div class="set-layout">
<SettingsNav {sections} />
<div class="set-main">
{#if file && !file.editable}
  <p class="card tight">Shown from this machine's configuration file. This dashboard can be reached from other machines and was not started with a services configuration, so it does not change settings. Open the dashboard on the machine itself, or edit the file named above. <a class="a" href="https://ragabond.ai/dashboard-settings/#if-settings-are-read-only" target="_blank" rel="noreferrer">Why settings are read-only</a></p>
{:else if file}
  <p class="meta">These are this machine's settings. Choose <strong>Save to file</strong> to write your changes.</p>
{/if}

{#if status.isPending || settings.isPending}<Skeleton rows={5} />{/if}
<QueryError title="Couldn’t load settings" query={status} />
{#if settings.error}<p class="meta warn st" role="alert"><ToneIcon tone="warn" size={13} /><span>Settings can't be changed right now: {settings.error.message}</span></p>{/if}
{#if status.data && config}
  {#if !config.loaded}
    <p class="card tight warn"><ToneIcon tone="warn" size={15} /><span>Ragabond has no configuration file yet. <a class="a" href="#/setup">Set up Ragabond here</a>.</span></p>
  {/if}
  {#if status.data.server?.state === "unavailable"}
    <p class="card tight warn" role="alert"><ToneIcon tone="warn" size={15} /><span>{status.data.server.message ?? "Your Ragabond server is unavailable."}</span></p>
  {/if}

  <section class="sec" id="set-agents">
    <div class="hd set-hd">
      <h2 class="h2">Agent histories</h2>
      {#if config.loaded && file?.editable}<a class="a" href="#/setup" style:font-size="12.5px">Connect an agent</a>{/if}
    </div>
    {#if file && draft}
      {#if file.agents.length}
        <div class="card pad0 list">
          {#each file.agents as entry (entry.agent)}
            {@const on = draft.agents[entry.agent] ?? entry.indexed}
            <div class="set-a" class:off={!on} class:changed={touched.has(`agent:${entry.agent}`)}>
              <AgentMark agent={entry.agent} />
              <span class="set-n">{agentInfo(entry.agent).name}</span>
              <span class="set-p"><Wrapped value={entry.roots.join(", ")} /></span>
              <span class="set-s">{@render changedPill(`agent:${entry.agent}`)}<span class="meta set-st" class:set-on={on}><ToneIcon tone={on ? "ok" : "idle"} size={13} />{on ? "indexed" : "not indexed"}</span>{#if file.editable}{@render toggle(`Index ${agentInfo(entry.agent).name}`, on, () => { if (draft) draft.agents[entry.agent] = !on; }, "history-sources-help")}{/if}</span>
            </div>
          {/each}
        </div>
      {/if}
      {#if file.editable && file.agents.length}
        <p id="history-sources-help" class="meta">These switches control which histories Ragabond reads from now on. Connected agents can still look up chats already indexed. <a class="a" href="https://ragabond.ai/agents/#disconnect-an-agent" target="_blank" rel="noreferrer">Remove an agent connection</a></p>
      {:else if !file.agents.length}
        <p class="meta">Ragabond found no agent histories on this machine.</p>
      {/if}
    {:else}
      <div class="card pad0 list">
        {#each config.providers as provider (provider.agent)}
          <div class="set-a"><AgentMark agent={provider.agent} /><span class="set-n">{agentInfo(provider.agent).name}</span><span class="set-p">{provider.roots.join(", ")}</span></div>
        {/each}
      </div>
    {/if}
  </section>

  <section class="sec" id="set-indexing">
    {@render heading("Indexing", "Applies to this machine")}
    {#if file && draft && file.editable}
      <div class="card set-list">
        <div class="set-row stack" class:changed={touched.has("range")}>
          {@render title("History range", "How far back Ragabond reads.")}
          <span class="set-c">
            <ToggleGroup.Root type="single" aria-label="History range" aria-describedby="history-range-help" bind:value={() => (draft?.sinceDays === null ? "all" : "recent"), (range) => { if (!draft || !range) return; saved = 0; if (range === "all") draft.sinceDays = null; else if (draft.sinceDays === null) draft.sinceDays = file.sinceDays ?? days; }}>
              <ToggleGroup.Item value="all">all history</ToggleGroup.Item>
              <ToggleGroup.Item value="recent">recent updates</ToggleGroup.Item>
            </ToggleGroup.Root>
            {#if draft.sinceDays !== null}
              <span class="meta">the last <input class="field" type="number" min="1" max="36500" aria-label="Days of history" aria-describedby="history-range-help" style:width="72px" style:margin="0 4px" value={draft.sinceDays} oninput={(event) => { saved = 0; days = event.currentTarget.valueAsNumber; if (draft) draft.sinceDays = Number.isNaN(days) ? 0 : days; }} /> days</span>
            {/if}
            {@render changedPill("range")}
            <span id="history-range-help" class="meta set-help">
              The range applies to future indexing. Chats already indexed stay searchable.
              <a class="a" href="https://ragabond.ai/privacy/#remove-a-chat" target="_blank" rel="noreferrer">How to remove an indexed chat</a>
            </span>
          </span>
        </div>
        <div class="set-row" class:changed={touched.has("memory")}>
          {@render title("Memory capture", "Agents save decisions and preferences as you state them.")}
          <span class="set-c">{@render changedPill("memory")}{@render toggle("Memory capture", draft.memoryCapture, () => { if (draft) draft.memoryCapture = !draft.memoryCapture; })}</span>
        </div>
      </div>
    {:else}
      <dl class="card set-list">
        {@render value("History range", config.sinceDays === null ? "all history" : `the last ${config.sinceDays} days`, "How far back Ragabond reads.")}
        {@render value("Memory capture", config.recordsEnabled ? "on" : "off", "Agents save decisions and preferences as you state them.")}
      </dl>
    {/if}
  </section>

  <section class="sec" id="set-search">
    {@render heading("Search", "Maintained by your Ragabond server")}
    <dl class="card set-list">
      {#each status.data.machines as machine (machine.id)}
        {@render value(machine.id, machine.wordsReady ? "Word search ready" : "Search catching up", `History revision ${machine.revision.toLocaleString()} · ${machine.chats.toLocaleString()} chats`)}
      {:else}
        {@render value("Search", status.data.server?.state === "ready" ? "Waiting for the first history upload" : "Server unavailable")}
      {/each}
    </dl>
  </section>

  <section class="sec" id="set-privacy">
    {@render heading("Privacy")}
    {#if file && draft && file.editable}
      <div class="card set-list">
        <div class="set-row" class:changed={touched.has("results")}>
          {@render title("Hide credentials in results", "Mask API keys and tokens that agents printed in chats.")}
          <span class="set-c">{@render changedPill("results")}{@render toggle("Hide credentials in results", draft.hideInResults, () => { if (draft) draft.hideInResults = !draft.hideInResults; })}</span>
        </div>
        <div class="set-row" class:changed={touched.has("publishing")}>
          {@render title("Hide credentials before upload", "Mask them before history is sent to your Ragabond server.")}
          <span class="set-c">
            {@render changedPill("publishing")}
            {@render toggle("Hide credentials before upload", draft.hideWhenPublishing, () => { if (draft) draft.hideWhenPublishing = !draft.hideWhenPublishing; })}
          </span>
          {#if draft.hideWhenPublishing !== file.hideWhenPublishing}
            <span class="set-h">
              The next upload applies this setting to this machine's indexed history.
              {#if !draft.hideWhenPublishing}That copy can include credentials found in chats.{/if}
            </span>
          {/if}
        </div>
        <p class="meta set-foot">Credentials are never shown here. The configuration names the environment variables that hold them.</p>
      </div>
    {:else}
      <dl class="card set-list">
        {@render value("Hide credentials in results", config.redactOutput ? "on" : "off")}
        {@render value("Hide credentials before upload", config.redactPublication ? "on" : "off")}
        <p class="meta set-foot">Credentials are never shown here. The configuration names the environment variables that hold them.</p>
      </dl>
    {/if}
  </section>

  <section class="sec" id="set-insights">
    {@render heading("Insights")}
    {#if file && draft && file.editable}
      <div class="card set-list">
        <div class="set-row stack" class:changed={touched.has("timezone")}>
          {@render title("Home time zone", "Your month counts months, days and hours in this zone, on every device.")}
          <span class="set-c">
            <input class="field" list="time-zones" aria-label="Home time zone" aria-describedby="time-zone-help" placeholder="This machine's zone" autocomplete="off" autocapitalize="off" spellcheck="false" style:width="min(100%, 280px)" value={draft.timeZone ?? ""} oninput={(event) => { saved = 0; if (draft) draft.timeZone = event.currentTarget.value.trim() || null; }} />
            <datalist id="time-zones">{#each timeZoneChoices(file.homeTimeZone.name) as name (name)}<option value={name}></option>{/each}</datalist>
            {@render changedPill("timezone")}
            <span id="time-zone-help" class="meta set-help">{#if file.homeTimeZone.source === "configured"}Leave it empty to use this machine's zone.{:else if file.homeTimeZone.source === "machine"}Empty, Insights uses this machine's zone, {file.homeTimeZone.name}.{:else}Empty, Insights uses UTC: Ragabond could not tell this machine's zone.{/if}</span>
          </span>
        </div>
      </div>
    {:else if file}
      <dl class="card set-list">
        {@render value("Home time zone", `${file.homeTimeZone.name}${file.homeTimeZone.source === "configured" ? "" : file.homeTimeZone.source === "machine" ? " (this machine's zone)" : " (this machine's zone is unknown)"}`, "Your month counts months, days and hours in this zone, on every device.")}
      </dl>
    {/if}
  </section>

  <section class="sec" id="set-assistant">
    <div class="hd set-hd">
      <h2 class="h2">Bondito</h2>
      <a class="a" href="https://ragabond.ai/configuration/#the-dashboard-assistant" target="_blank" rel="noreferrer" style:font-size="12.5px">Set up Bondito</a>
    </div>
    <div class="card set-list">
      {#if file?.assistant && draft?.assistant && file.editable}
        <div class="set-row" class:changed={touched.has("mashy")}>
          {@render title("Bondito", "Answers questions from your history, and sends the model the chat text it reads.")}
          <span class="set-c">{@render changedPill("mashy")}{@render toggle("Bondito", draft.assistant.enabled, () => { if (draft?.assistant) draft.assistant.enabled = !draft.assistant.enabled; })}</span>
        </div>
        <div class="set-row" class:changed={touched.has("model")}>
          {@render title("Bondito's model", models.data?.length ? `${models.data.length.toLocaleString()} offered by the configured service.` : models.error ? "The service did not list its models; type a name." : "As the configured service names it.")}
          <span class="set-c">
            {@render changedPill("model")}
            <input class="field" list="assistant-models" aria-label="Bondito's model" autocomplete="off" autocapitalize="off" spellcheck="false" style:width="min(100%, 280px)" value={draft.assistant.model} oninput={(event) => { saved = 0; if (draft?.assistant) draft.assistant.model = event.currentTarget.value; }} />
            <datalist id="assistant-models">{#each models.data ?? [] as model (model)}<option value={model}></option>{/each}</datalist>
          </span>
        </div>
        <div class="set-row" class:changed={touched.has("reflection-model")}>
          {@render title("Your month's model", "Writes Your month, once a month; a stronger model than Bondito's often reads it better. Empty, Bondito's model writes it.")}
          <span class="set-c">
            {@render changedPill("reflection-model")}
            <input class="field" list="assistant-models" aria-label="Your month's model" placeholder={draft.assistant.model || "Bondito's model"} autocomplete="off" autocapitalize="off" spellcheck="false" style:width="min(100%, 280px)" value={draft.assistant.reflectionModel} oninput={(event) => { saved = 0; if (draft?.assistant) draft.assistant.reflectionModel = event.currentTarget.value; }} />
          </span>
        </div>
        <div class="set-row" class:changed={touched.has("annotate")}>
          {@render title("Annotate chats", "Lets the Ragabond service on this computer use this model service to note each chat's goal, outcome, snags and choices, only when you start a run and confirm its estimate.")}
          <span class="set-c">{@render changedPill("annotate")}{@render toggle("Annotate chats", draft.assistant.annotate, () => { if (draft?.assistant) draft.assistant.annotate = !draft.assistant.annotate; })}</span>
        </div>
        {#if annotationLine}<div class="set-foot"><p class="meta">{annotationLine}</p></div>{/if}
        {#if draft.assistant.annotate}
          <div class="set-row" class:changed={touched.has("background")}>
            {@render title("Background annotation", "Notes each chat by itself once it has been quiet for a while, within the token limits below. Nothing is sent until you approve its estimate.")}
            <span class="set-c">{@render changedPill("background")}{@render toggle("Background annotation", draft.assistant.background.on, () => { if (draft?.assistant) draft.assistant.background.on = !draft.assistant.background.on; })}</span>
          </div>
          {#if draft.assistant.background.on}
            {#each [["dailyTokenLimit", "Tokens a day", 1_000], ["monthlyTokenLimit", "Tokens a month", 1_000], ["idleMinutes", "Quiet minutes first", 5]] as const as [field, label, least] (field)}
              <div class="set-row">
                {@render title(label)}
                <span class="set-c"><input class="field" type="number" min={least} step="1" aria-label={label} style:width="140px" value={draft.assistant.background[field]} oninput={(event) => { saved = 0; if (draft?.assistant) draft.assistant.background[field] = Number(event.currentTarget.value); }} /></span>
              </div>
            {/each}
            {#each [["dailyCostLimitUsd", "Dollars a day"], ["monthlyCostLimitUsd", "Dollars a month"]] as const as [field, label] (field)}
              <div class="set-row">
                {@render title(label, "Optional. Counted from what the service says it charged, else from its listed prices.")}
                <span class="set-c"><input class="field" type="number" min="0.01" step="0.01" placeholder="No limit" aria-label={label} style:width="140px" value={draft.assistant.background[field] ?? ""} oninput={(event) => { saved = 0; if (draft?.assistant) draft.assistant.background[field] = event.currentTarget.value === "" ? null : Number(event.currentTarget.value); }} /></span>
              </div>
            {/each}
          {/if}
          {#if file.assistant.background.on}<div class="set-foot"><BackgroundAnnotation editable={file.editable} /></div>{/if}
        {/if}
        <div class="set-foot">
          {#if file.assistant.enabled && assistant.data && !assistant.data.enabled}
            <p class="meta warn">Bondito has no API key on this computer yet.</p>
            <AssistantKeyForm settings={file} withService={false} id="settings-mashy" />
          {:else if replacingKey}
            <AssistantKeyForm settings={file} withService={false} id="settings-mashy" oncancel={() => (replacingKey = false)} onsaved={() => (replacingKey = false)} />
          {:else}
            <p class="meta">Bondito uses your model service and API key on the computer running the dashboard. <button class="a" type="button" onclick={() => (replacingKey = true)}>Replace the API key</button></p>
          {/if}
        </div>
      {:else}
        <dl class="set-dl set-mashy">
          {@render value("Bondito", assistant.data?.enabled ? "on" : "off", "Answers questions about your history.")}
          {#if file?.assistant}{@render value("Bondito's model", file.assistant.model, "Used only when you ask Bondito something.")}{@render value("Your month's model", file.assistant.reflectionModel || file.assistant.model, "Writes Your month.")}{@render value("Annotate chats", file.assistant.annotate ? "on" : "off", annotationLine || "Only when you start a run.")}{@render value("Background annotation", file.assistant.background.on ? "on" : "off", file.assistant.background.on ? `Up to ${file.assistant.background.dailyTokenLimit.toLocaleString()} tokens a day and ${file.assistant.background.monthlyTokenLimit.toLocaleString()} a month.` : "Only runs you start.")}{:else if assistant.data?.model}{@render value("Bondito's model", assistant.data.model, "Used only when you ask Bondito something.")}{/if}
        </dl>
        {#if file?.assistant?.background.on}<div class="set-foot"><BackgroundAnnotation editable={false} /></div>{/if}
        {#if !file?.assistant && !assistant.data?.enabled}
          <div class="set-foot">
            {#if file?.editable}
              <p class="meta">Bondito answers questions about your history. Choose a model service and paste its API key to turn it on.</p>
              <AssistantKeyForm settings={file} withService={true} id="settings-mashy" />
            {:else}
              <p class="meta">Bondito is optional. To use it, set it up from the dashboard on the computer that runs it.</p>
            {/if}
          </div>
        {/if}
      {/if}
    </div>
  </section>

  <section class="sec" id="set-sync">
    {@render heading("Machines and sync")}
    <dl class="card set-list">
      {@render value("Watching for new chats", status.data.watching ? "running" : "not running", "Indexes chats as your agents write them.")}
      {#if status.data.uploads}
        {@render value("Pending uploads", status.data.uploads.pending_commands.toLocaleString())}
        {@render value("Acknowledged uploads", status.data.uploads.acknowledged.toLocaleString())}
        {@render value("Acknowledged history revision", status.data.uploads.history_revision.toLocaleString())}
      {:else}
        {@render value("Uploads", status.data.uploadError ? "Status unavailable" : "No uploads recorded")}
      {/if}
      {#if status.data.uploadError}<p class="meta warn" role="alert">{status.data.uploadError}</p>{/if}
    </dl>
    <ServerConnection joinable />
  </section>

  <section class="sec" id="set-storage">
    {@render heading("Storage")}
    <dl class="card set-list">
      {@render value("History database", "PostgreSQL", "Managed by your Ragabond server.")}
      {@render value("Chats", status.data.chats?.toLocaleString() ?? "Unavailable")}
      {@render value("Messages stored", status.data.messages?.toLocaleString() ?? "Unavailable")}
    </dl>
    <p class="meta">Search and storage are configured on the Ragabond server. <a class="a" href="https://ragabond.ai/configuration/" target="_blank" rel="noreferrer">Configuration guide</a></p>
  </section>
{/if}


{#if file?.editable && (changed.length || saved || failure)}
  <SettingsSaveBar {changed} {blocked} {saving} {failure} {saved} {discard} {save} />
{/if}
</div>
</div>

<style>
  /* An agent history's state: the status dot the agent cards use, with its word. */
  .set-st {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-weight: var(--weight-label);
  }
  .set-st.set-on {
    color: var(--text-strong);
  }
</style>
