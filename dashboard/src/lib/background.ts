// Background annotation: the Mash service keeping chats' notes current by
// itself as they go quiet, within the daily and monthly limits the person
// set, only after they approved its estimate. The page reads where it
// stands (one quiet line, details on request) and relays the person's
// decisions: approve, pause, resume, leave a project, agent or chat out, or
// take that back. It never sends anything to a model itself.

import { cost, tokens } from "./annotations";
import { read } from "./api";
import type { Answer, Changed, Wire } from "./routes";
import { check } from "./session.svelte";
import { send } from "./transport";

export type Background = Answer<"/api/annotations/background">;
export type BackgroundEstimate = Changed<"/api/annotations/background/estimate">;
export type Exclusion = Wire["AnnotationExclusion"];
export type BackgroundChange = Wire["BackgroundAnnotationChange"];

export const backgroundKey = ["annotations", "background"] as const;

/** Where background annotation stands, with its queue and spend. */
export function backgroundStatus(signal: AbortSignal): Promise<Background> {
  return read("/api/annotations/background", new URLSearchParams(), signal);
}

async function post<
  P extends "/api/annotations/background/estimate" | "/api/annotations/background/change",
>(path: P, body: BackgroundChange | Record<string, never>): Promise<Changed<P>> {
  const response = await send(path, {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(90_000),
  }).catch(() => {
    throw new Error("Mash did not answer. Nothing was changed.");
  });
  if (!response.ok) {
    if (response.status === 401) void check();
    let detail = `Mash could not do that (${response.status}).`;
    try {
      detail = ((await response.json()) as Wire["Failure"]).error.message;
    } catch {
      /* A failure without a reason keeps the plain line. */
    }
    throw new Error(detail);
  }
  return (await response.json()) as Changed<P>;
}

/** What approving this version would mean; nothing is sent. */
export function backgroundEstimate(): Promise<BackgroundEstimate> {
  return post("/api/annotations/background/estimate", {});
}

/** The person's decision; answers with where it then stands. */
export function changeBackground(change: BackgroundChange): Promise<Background> {
  return post("/api/annotations/background/change", change);
}

const plural = (value: number, noun: string): string =>
  `${value.toLocaleString()} ${noun}${value === 1 ? "" : "s"}`;

/** When a reached limit lets it go on, as the reader's local day and time. */
function when(at: number): string {
  return new Date(at).toLocaleString(undefined, {
    weekday: "short",
    hour: "numeric",
    minute: "2-digit",
  });
}

/** The quiet line under the setting: where it stands, in a few words. */
export function backgroundLine(status: Background | undefined): string {
  if (!status) return "";
  switch (status.state) {
    case "off":
      return "";
    case "unapproved":
      return "Waiting for you to review its estimate; nothing is sent until you approve it.";
    case "paused":
      return status.paused?.by === "service"
        ? `Paused by the service: ${status.paused.reason ?? "the model service refused its requests."}`
        : "Paused.";
    case "limited":
      return `At its spend limit; goes on ${status.resumes_at ? when(status.resumes_at) : "when it resets"}.`;
    case "working":
      return status.sending.length
        ? `Noting ${plural(status.sending.length, "chat")}, ${status.ready.toLocaleString()} more quiet ${status.ready === 1 ? "chat" : "chats"} left.`
        : `${plural(status.ready, "quiet chat")} to note.`;
    case "waiting":
      return status.active
        ? `Up to date; ${plural(status.active, "chat")} will be noted once quiet.`
        : "Up to date.";
  }
}

/**
 * Spend in a period against its limits: "about 12k of 200k tokens, $0.04
 * charged of $0.50"; dollars estimated from listed prices read "about".
 */
export function spendLine(spend: Background["today"]): string {
  if (!spend) return "";
  const used = spend.input_tokens + spend.output_tokens;
  const price = cost(spend.cost_usd, !spend.cost_estimated);
  const limit = spend.cost_limit_usd != null ? ` of $${spend.cost_limit_usd.toFixed(2)}` : "";
  return `${tokens(used)} of ${tokens(spend.limit).replace("about ", "")}${price ? `, ${price}${limit}` : ""}`;
}

/** The estimate as one sentence: what is sent, what it costs, how long it takes. */
export function estimateSentence(estimate: BackgroundEstimate): string {
  if (estimate.chats === 0)
    return "Every chat already has notes; it would note new ones as they go quiet.";
  const price = cost(estimate.cost_usd);
  const days = estimate.days <= 1 ? "within a day" : `over about ${plural(estimate.days, "day")}`;
  return `${plural(estimate.chats, "chat")} to ${estimate.service}, ${tokens(estimate.input_tokens + estimate.output_tokens)}${price ? `, ${price}` : ""}, ${days} at your daily limit, each once it has been quiet for ${plural(estimate.idle_minutes, "minute")}.`;
}

/** What an exclusion names, in words. */
export function exclusionLabel(exclusion: Exclusion, agentName: (agent: string) => string): string {
  switch (exclusion.kind) {
    case "agent":
      return `Agent: ${agentName(exclusion.value)}`;
    case "project":
      return `Project: ${exclusion.label ?? exclusion.value}`;
    case "chat":
      return `Chat: ${exclusion.label ?? exclusion.value}`;
  }
}
