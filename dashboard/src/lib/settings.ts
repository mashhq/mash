// The settings a person changes from the dashboard, as the server offers
// them. History locations are found by the machine itself; the page only says
// which agents to index.
import { queryOptions } from "@tanstack/svelte-query";
import { isAgent } from "./api";
import { stableRead } from "./queries";
import type { Answer } from "./routes";
import { get, post } from "./services.svelte";
import type { Agent } from "./types";

export interface Settings {
  readonly path: string;
  /** Names the file's contents; a change is made against one revision. */
  readonly revision: string;
  /** False when this dashboard shows settings but does not accept changes. */
  readonly editable: boolean;
  readonly agents: readonly {
    readonly agent: Agent;
    readonly indexed: boolean;
    readonly roots: readonly string[];
  }[];
  readonly sinceDays: number | null;
  readonly memoryCapture: boolean;
  readonly hideInResults: boolean;
  readonly hideWhenPublishing: boolean;
  /** The assistant's switch and models, when the file configures a service. */
  readonly assistant: AssistantChoice | null;
  /** The time zone Insights counts in, and whether the file names it. */
  readonly homeTimeZone: HomeTimeZone;
}
interface HomeTimeZone {
  /** An IANA time zone name. */
  readonly name: string;
  /** The file names it; otherwise it is this machine's zone, or UTC when that is unknown. */
  readonly source: "configured" | "machine" | "fallback";
}
interface AssistantChoice {
  readonly enabled: boolean;
  readonly model: string;
  /** The model that writes Your month; empty, Mashy's own model writes it. */
  readonly reflectionModel: string;
  /** Whether the Mash service on this computer annotates with the same service. */
  readonly annotate: boolean;
}
/** What the page has chosen, which may differ from the file. */
export interface Draft {
  agents: Partial<Record<Agent, boolean>>;
  sinceDays: number | null;
  memoryCapture: boolean;
  hideInResults: boolean;
  hideWhenPublishing: boolean;
  assistant: {
    enabled: boolean;
    model: string;
    reflectionModel: string;
    annotate: boolean;
  } | null;
  /** Insights' home time zone; null leaves it to the machine's own zone. */
  timeZone: string | null;
}

export function parseSettings(body: Answer<"/api/services/settings">): Settings {
  return {
    path: body.path,
    revision: body.revision,
    editable: body.editable,
    agents: Object.entries(body.agents).flatMap(([agent, row]) =>
      isAgent(agent) && row ? [{ agent, indexed: row.indexed, roots: row.roots }] : [],
    ),
    sinceDays: body.since_days ?? null,
    memoryCapture: body.memory_capture,
    hideInResults: body.hide_credentials.output,
    hideWhenPublishing: body.hide_credentials.publication,
    assistant: body.assistant
      ? {
          enabled: body.assistant.enabled,
          model: body.assistant.model,
          reflectionModel: body.assistant.reflection_model ?? "",
          annotate: body.assistant.annotate ?? false,
        }
      : null,
    homeTimeZone: { name: body.home_time_zone.time_zone, source: body.home_time_zone.source },
  };
}

export const settingsOptions = queryOptions({
  ...stableRead,
  queryKey: ["settings"],
  queryFn: async ({ signal }) => parseSettings(await get("/api/services/settings", signal)),
});

export function draftOf(settings: Settings): Draft {
  return {
    agents: Object.fromEntries(settings.agents.map((entry) => [entry.agent, entry.indexed])),
    sinceDays: settings.sinceDays,
    memoryCapture: settings.memoryCapture,
    hideInResults: settings.hideInResults,
    hideWhenPublishing: settings.hideWhenPublishing,
    assistant: settings.assistant ? { ...settings.assistant } : null,
    timeZone: configuredZone(settings),
  };
}

/** The zone the file names, or null when Insights follows the machine's. */
function configuredZone(settings: Settings): string | null {
  return settings.homeTimeZone.source === "configured" ? settings.homeTimeZone.name : null;
}

/** The IANA time zones to choose Insights' home zone from, as this browser knows them. */
export function timeZoneChoices(current: string): readonly string[] {
  const known =
    typeof Intl.supportedValuesOf === "function" ? Intl.supportedValuesOf("timeZone") : [];
  return [...new Set(["UTC", current, ...known])].sort();
}

/** Whether this browser knows `name` as a time zone; the server checks the spelling. */
function isTimeZone(name: string): boolean {
  try {
    new Intl.DateTimeFormat("en-US", { timeZone: name });
    return name.length > 0;
  } catch {
    return false;
  }
}

export interface Difference {
  /** The setting's row on the page. */
  readonly key: string;
  readonly label: string;
  readonly from: string;
  readonly to: string;
}
const onOff = (value: boolean) => (value ? "on" : "off");
const range = (days: number | null) => (days === null ? "all history" : `the last ${days} days`);
const zone = (name: string | null) => name ?? "this machine's zone";
/** What saving the draft would change, in the words the page uses. */
export function differences(
  settings: Settings,
  draft: Draft,
  names: Readonly<Partial<Record<Agent, string>>>,
): Difference[] {
  const changed: Difference[] = [];
  for (const entry of settings.agents) {
    const wanted = draft.agents[entry.agent] ?? entry.indexed;
    if (wanted !== entry.indexed)
      changed.push({
        key: `agent:${entry.agent}`,
        label: `index ${names[entry.agent] ?? agentInfo(entry.agent).name}`,
        from: onOff(entry.indexed),
        to: onOff(wanted),
      });
  }
  const row = (key: string, label: string, from: string, to: string) => {
    if (from !== to) changed.push({ key, label, from, to });
  };
  row("range", "history range", range(settings.sinceDays), range(draft.sinceDays));
  row("memory", "memory capture", onOff(settings.memoryCapture), onOff(draft.memoryCapture));
  row(
    "results",
    "hide credentials in results",
    onOff(settings.hideInResults),
    onOff(draft.hideInResults),
  );
  row(
    "publishing",
    "hide credentials before upload",
    onOff(settings.hideWhenPublishing),
    onOff(draft.hideWhenPublishing),
  );
  row("timezone", "Insights time zone", zone(configuredZone(settings)), zone(draft.timeZone));
  if (settings.assistant && draft.assistant) {
    row("mashy", "Mashy", onOff(settings.assistant.enabled), onOff(draft.assistant.enabled));
    row("model", "Mashy's model", settings.assistant.model, draft.assistant.model.trim());
    const writer = (name: string): string => name || "Mashy's model";
    row(
      "reflection-model",
      "Your month's model",
      writer(settings.assistant.reflectionModel),
      writer(draft.assistant.reflectionModel.trim()),
    );
    row(
      "annotate",
      "annotate chats",
      onOff(settings.assistant.annotate),
      onOff(draft.assistant.annotate),
    );
  }
  return changed;
}

/** Why the draft cannot be saved as it stands, or an empty string. */
export function problem(settings: Settings, draft: Draft): string {
  if (!settings.agents.some((entry) => draft.agents[entry.agent] ?? entry.indexed))
    return "Keep at least one agent's history indexed.";
  if (
    draft.sinceDays !== null &&
    !(Number.isSafeInteger(draft.sinceDays) && draft.sinceDays >= 1 && draft.sinceDays <= 36_500)
  )
    return "History range must be between 1 and 36,500 days.";
  if (draft.timeZone !== null && !isTimeZone(draft.timeZone))
    return "Choose a time zone from the list, such as Europe/Berlin.";
  const model = draft.assistant?.model.trim();
  if (draft.assistant && (!model || model.length > 200))
    return "Mashy's model must be a name of at most 200 characters.";
  if (draft.assistant && draft.assistant.reflectionModel.trim().length > 200)
    return "Your month's model must be a name of at most 200 characters.";
  return "";
}

/** Model services Mashy can be pointed at from the dashboard, by their API base. */
export const assistantServices = [
  {
    id: "openrouter",
    name: "OpenRouter",
    baseUrl: "https://openrouter.ai/api/v1",
    model: "anthropic/claude-haiku-5.5",
    keys: "https://openrouter.ai/keys",
  },
  {
    id: "anthropic",
    name: "Anthropic",
    baseUrl: "https://api.anthropic.com/v1",
    model: "claude-haiku-5-5",
    keys: "https://console.anthropic.com/settings/keys",
  },
  {
    id: "openai",
    name: "OpenAI",
    baseUrl: "https://api.openai.com/v1",
    // OpenAI's model names change often, so the person names the one to use.
    model: "",
    keys: "https://platform.openai.com/api-keys",
  },
] as const;

/**
 * Points Mashy at a model service and saves its API key on the machine
 * running the dashboard. Without `service`, only the key changes.
 */
export async function setUpAssistant(
  settings: Settings,
  key: string,
  service?: { readonly baseUrl: string; readonly model: string },
): Promise<Settings> {
  return parseSettings(
    await post("/api/services/assistant", {
      revision: settings.revision,
      key: key.trim(),
      // Left out, the service and model already configured are kept.
      base_url: service ? service.baseUrl.trim() : null,
      model: service ? service.model.trim() : null,
    }),
  );
}

export async function saveSettings(settings: Settings, draft: Draft): Promise<Settings> {
  return parseSettings(
    await post("/api/services/settings", {
      revision: settings.revision,
      agents: draft.agents,
      since_days: draft.sinceDays,
      memory_capture: draft.memoryCapture,
      hide_credentials: { output: draft.hideInResults, publication: draft.hideWhenPublishing },
      assistant: draft.assistant
        ? {
            enabled: draft.assistant.enabled,
            model: draft.assistant.model.trim(),
            reflection_model: draft.assistant.reflectionModel.trim() || null,
            annotate: draft.assistant.annotate,
          }
        : null,
      time_zone: draft.timeZone,
    }),
  );
}

import { agentInfo } from "./agents";
