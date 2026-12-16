// Annotate: the service's model-written facts about a chat (its goal, how it
// ended, where it got stuck and the choices the person made), each citing a
// message. Nothing is sent until the person has seen the estimate and
// confirmed it; the service then annotates each chat once, and the page only
// follows the run and can cancel it. The service's own configuration names
// the model service, so the dashboard holds no key for it. The person may
// correct a chat's notes: a typed decision about the notes as the page read
// them, which no model sees.
import { read } from "./api";
import type { Answer, Changed, Sent, Wire } from "./routes";
import { check } from "./session.svelte";
import { send } from "./transport";

export type Estimate = Changed<"/api/annotations/estimate">;
export type Run = Wire["AnnotationRun"];
export type Annotation = Wire["ChatAnnotation"];
export type Fact = Annotation["facts"][number];
export type Correction = Wire["AnnotationCorrection"];
/** A chat's latest notes and the topics its topic phrases fall under. */
export type Notes = Answer<"/api/annotations/chat">;
export type ChatTopic = Wire["ChatTopic"];
export type ChatSubject = Wire["ChatSubject"];

/** What to annotate: a prepared report's chats, or chats named one by one. */
export type Target =
  | { readonly report: { readonly scope: Wire["ReportScope"]; readonly period: Wire["Period"] } }
  | { readonly chats: readonly { readonly id: string; readonly node: string }[] };

async function post<
  P extends "/api/annotations/estimate" | "/api/annotations/start" | "/api/annotations/cancel",
>(path: P, body: Sent<P>, timeoutMs: number): Promise<Changed<P>> {
  const response = await send(path, {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(timeoutMs),
  }).catch(() => {
    throw new Error("Mash did not answer. Nothing was sent to the model service.");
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

function request(target: Target, retryFailed: boolean): Sent<"/api/annotations/estimate"> {
  return "report" in target
    ? { report: target.report, retry_failed: retryFailed, token: null }
    : { chats: [...target.chats], retry_failed: retryFailed, token: null };
}

/** What a run would send and cost; nothing is sent to the model. */
export function estimate(target: Target, retryFailed: boolean): Promise<Estimate> {
  return post("/api/annotations/estimate", request(target, retryFailed), 90_000);
}

/** Start the run the estimate described; refused if the selection changed. */
export async function start(target: Target, retryFailed: boolean, token: string): Promise<Run> {
  const status = await post(
    "/api/annotations/start",
    { ...request(target, retryFailed), token },
    90_000,
  );
  if (!status.run) throw new Error("The run did not start.");
  return status.run;
}

/** Stop a run after the chat it is sending. */
export async function cancel(id: string): Promise<Run | undefined> {
  return (await post("/api/annotations/cancel", { id }, 20_000)).run ?? undefined;
}

/** Why a correction was not written, and whether the notes changed meanwhile. */
export class Refused extends Error {
  constructor(
    message: string,
    readonly stale: boolean,
  ) {
    super(message);
  }
}

/**
 * Correct a chat's notes as the page read them (`revision`), and answer with
 * the notes as they now stand. Refused, nothing is written: `stale` says the
 * notes changed since, so the page reads them again.
 */
export async function correct(
  chat: { readonly id: string; readonly node: string },
  revision: string,
  correction: Correction,
): Promise<Annotation | null> {
  const body = {
    operation_id: crypto.randomUUID(),
    id: chat.id,
    node: chat.node,
    revision,
    correction,
  };
  const response = await send("/api/annotations/correct", {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(20_000),
  }).catch(() => {
    throw new Refused("Mash did not answer. Read the notes again before correcting them.", true);
  });
  if (!response.ok) {
    if (response.status === 401) void check();
    let detail = `Mash could not do that (${response.status}).`;
    try {
      detail = ((await response.json()) as Wire["Failure"]).error.message;
    } catch {
      /* A failure without a reason keeps the plain line. */
    }
    throw new Refused(detail, response.status === 409);
  }
  const corrected = (await response.json()) as Changed<"/api/annotations/correct">;
  return corrected.annotation ?? null;
}

/** The goal categories and outcomes a correction may choose, in the page's words. */
export const goals = [
  "build_feature",
  "fix_bug",
  "refactor",
  "investigate",
  "review",
  "test",
  "document",
  "deploy_release",
  "configure_tooling",
  "research",
  "plan_design",
  "analyze_data",
  "other",
] as const satisfies readonly Extract<Fact["claim"], { facet: "goal" }>["category"][];
export const outcomes = [
  "done",
  "partly",
  "abandoned",
  "blocked",
  "unclear",
] as const satisfies readonly Extract<Fact["claim"], { facet: "outcome" }>["value"][];

export type RunStatus = Answer<"/api/annotations/run">;

/** Whether this group may annotate, and its run in progress, else its latest. */
export function runStatus(signal: AbortSignal): Promise<RunStatus> {
  return read("/api/annotations/run", new URLSearchParams(), signal);
}

/** One chat's latest annotation, or null when it has none. */
export function chatAnnotation(id: string, node: string, signal: AbortSignal): Promise<Notes> {
  return read("/api/annotations/chat", new URLSearchParams({ id, node }), signal);
}

/** Where a topic phrase was placed: its topics' titles, broadest first. */
export function topicPath(topics: readonly ChatTopic[] | undefined, phrase: string): string {
  const found = topics?.find((topic) => topic.phrase === phrase);
  if (!found?.path?.length) return "";
  return found.path.map((step) => step.title ?? "Unnamed topic").join(" › ");
}

const count = (value: number, noun: string): string =>
  `${value.toLocaleString()} ${noun}${value === 1 ? "" : "s"}`;

/** "about 1.2M tokens", rounded so it reads as the estimate it is. */
export function tokens(value: number): string {
  const rounded =
    value >= 1_000_000
      ? `${(value / 1_000_000).toFixed(1)}M`
      : value >= 1_000
        ? `${Math.round(value / 1_000)}k`
        : value.toLocaleString();
  return `about ${rounded} tokens`;
}

/**
 * "about $0.42" for an estimate from listed prices, "$0.42 charged" for what
 * the service said it charged, or nothing when there is neither.
 */
export function cost(usd: number | null | undefined, charged = false): string | undefined {
  if (usd === null || usd === undefined) return undefined;
  if (charged) return usd < 0.01 ? "under $0.01 charged" : `$${usd.toFixed(2)} charged`;
  return usd < 0.01 ? "under $0.01" : `about $${usd.toFixed(2)}`;
}

/** The estimate as one sentence: what is sent, what it costs, what is skipped. */
export function estimateLine(estimate: Estimate): string {
  const total = tokens(estimate.input_tokens + estimate.output_tokens);
  const price = cost(estimate.cost_usd);
  const notes =
    estimate.chapters > 0
      ? ` (${count(estimate.chapters, "chapter")} to note${estimate.chapters_kept ? `, ${estimate.chapters_kept.toLocaleString()} kept` : ""})`
      : "";
  const sent =
    estimate.to_annotate === 0
      ? groupsTopics(estimate)
        ? `No chats to send; topics to ${estimate.service}, ${total}${price ? `, ${price}` : ""}`
        : "Nothing to send"
      : `${count(estimate.to_annotate, "chat")}${notes} to ${estimate.service}, ${total}${price ? `, ${price}` : ""}`;
  const skipped = [
    estimate.current ? `${estimate.current.toLocaleString()} already annotated` : "",
    estimate.excluded ? `${estimate.excluded.toLocaleString()} left out` : "",
    estimate.failed_before ? `${estimate.failed_before.toLocaleString()} failed before` : "",
  ].filter(Boolean);
  return skipped.length ? `${sent} · ${skipped.join(", ")}` : sent;
}

/** Whether a run would build the group's topics or subjects again. */
export function groupsTopics(estimate: Estimate): boolean {
  return [estimate.topics, estimate.subjects].some(
    (part) => part?.rebuild === true && part.unavailable == null,
  );
}

/** The subject a choice's spelling was merged into, when it was named otherwise. */
export function subjectName(subjects: readonly ChatSubject[] | undefined, spelled: string): string {
  const title = subjects?.find((subject) => subject.variant === spelled)?.title;
  return title && title !== spelled ? title : "";
}

/**
 * What a run does of topics after its chats, as one quiet line: grouping
 * them again (with requests), placing new phrases in the topics there are
 * (without), or why topics cannot be grouped on this service.
 */
export function topicsLine(estimate: Estimate): string {
  const topics = estimate.topics;
  if (!topics) return "";
  if (topics.unavailable) return topics.unavailable;
  if (topics.rebuild)
    return `Then groups your chats' topic phrases into named topics: up to ${count(topics.topics, "topic")} in ${count(topics.requests, "request")}, ${tokens(topics.input_tokens + topics.output_tokens)}, included above.`;
  if (topics.expected > 0 || topics.unplaced > 0)
    return "New topic phrases join the topics there are, without a request.";
  return "";
}

/** What a run does of subjects: merging their spellings again, with requests. */
export function subjectsLine(estimate: Estimate): string {
  const subjects = estimate.subjects;
  if (!subjects?.rebuild || subjects.unavailable) return "";
  return `And merges the spellings of your choices' subjects (pg, Postgres) into one name each: ${count(subjects.requests, "request")}, ${tokens(subjects.input_tokens + subjects.output_tokens)}, included above.`;
}

/** Why the estimate cannot be started, if it cannot. */
export function blocked(estimate: Estimate): string | undefined {
  if (estimate.to_annotate === 0 && estimate.excluded === 0 && !groupsTopics(estimate))
    return "Every chat is already annotated.";
  if (estimate.to_annotate > estimate.run_limit)
    return `One run sends at most ${count(estimate.run_limit, "chat")}. Choose a shorter period or fewer projects.`;
  const limit = estimate.month_limit;
  if (
    typeof limit === "number" &&
    estimate.month_used + estimate.input_tokens + estimate.output_tokens > limit
  )
    return "This run would pass this month's token limit.";
  return undefined;
}

/**
 * The quiet line under the setting: whether the service annotates now, what
 * this month's runs spent, and whether a change waits for the service to
 * start again. `wanted` is the setting as saved.
 */
export function serviceLine(status: RunStatus | undefined, wanted: boolean): string {
  if (!status) return "";
  if (wanted !== status.enabled)
    return wanted
      ? "Takes effect when the Mash service starts again: run `mash services start`. If it still does not, the service has no key for the model service."
      : "The service still annotates until it starts again: run `mash services start`.";
  if (!status.enabled) return "";
  const month = status.month;
  const spent = month ? month.input_tokens + month.output_tokens : 0;
  const price = cost(month?.cost_usd, month ? !month.cost_estimated : false);
  const limit = month?.limit ? ` of ${tokens(month.limit).replace("about ", "")}` : "";
  const used = spent
    ? `This month: ${tokens(spent)}${limit}${price ? `, ${price}` : ""}`
    : "Nothing sent this month";
  return status.run ? `${used} · last run: ${runLine(status.run)}` : used;
}

/** Where a run is, as one line. */
export function runLine(run: Run): string {
  const done = run.done + run.failed + run.excluded;
  const spent = tokens(run.input_tokens + run.output_tokens);
  const price = cost(run.cost_usd, !run.cost_estimated && run.charged_cost_usd != null);
  const chapters = run.chapters_planned
    ? ` (${run.chapters_done.toLocaleString()} of ${run.chapters_planned.toLocaleString()} chapters)`
    : "";
  const progress = `${done.toLocaleString()} of ${run.planned.toLocaleString()} chats${chapters}`;
  const failed = run.failed ? `, ${run.failed.toLocaleString()} failed` : "";
  switch (run.state) {
    case "running":
      return `Annotating · ${progress}${failed}`;
    case "finished":
      return `Annotated ${run.done.toLocaleString()} chat${run.done === 1 ? "" : "s"}${failed} · ${spent}${price ? `, ${price}` : ""}${run.topics_message ? ` · ${run.topics_message}` : ""}`;
    case "cancelled":
      return `Cancelled after ${progress}${failed}`;
    case "stopped":
      return `Stopped after ${progress}${failed}${run.message ? `: ${run.message}` : ""}`;
    default:
      return `Interrupted after ${progress}: the service stopped while it ran`;
  }
}

/** The facts of one kind, in order. */
export function facts(annotation: Annotation, facet: Fact["claim"]["facet"]): Fact[] {
  return annotation.facts.filter((fact) => fact.claim.facet === facet);
}

const words: Record<string, string> = {
  build_feature: "Build a feature",
  fix_bug: "Fix a bug",
  refactor: "Refactor",
  investigate: "Investigate",
  review: "Review",
  test: "Test",
  document: "Document",
  deploy_release: "Deploy or release",
  configure_tooling: "Set up tooling",
  research: "Research",
  plan_design: "Plan or design",
  analyze_data: "Analyse data",
  other: "Other",
  done: "Done",
  partly: "Partly done",
  abandoned: "Abandoned",
  blocked: "Blocked",
  unclear: "Unclear",
  design: "Design",
  technology: "Technology",
  process: "Process",
};

/** A vocabulary word as the page shows it. */
export function label(value: string): string {
  return words[value] ?? value;
}

export type TopicList = Answer<"/api/topics">;
export type Topic = TopicList["topics"][number];

/** The group's topics, broadest first, with how they stand. */
export function topicList(signal: AbortSignal): Promise<TopicList> {
  return read("/api/topics", new URLSearchParams(), signal);
}

/** Each topic with its name as a path from its broadest topic down, for
 * choosing one: "Search › Qdrant collections". */
export function topicChoices(topics: readonly Topic[]): { id: string; label: string }[] {
  const byId = new Map(topics.map((topic) => [topic.id, topic]));
  const label = (topic: Topic): string => {
    const names: string[] = [];
    for (
      let at: Topic | undefined = topic;
      at;
      at = at.parent_id ? byId.get(at.parent_id) : undefined
    )
      names.unshift(at.title ?? "Unnamed topic");
    return names.join(" › ");
  };
  return topics
    .map((topic) => ({ id: topic.id, label: label(topic) }))
    .sort((a, b) => a.label.localeCompare(b.label));
}
