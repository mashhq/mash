// Full reports compose prose and charts. Reads and layout edits never generate text.
import { insightRequest } from "./insights";
import type { QuestionProgress } from "./questionProgress";
import { reportQuestionStream } from "./reportQuestionStream";
import type { Changed, Sent, Wire, WritePath } from "./routes";
import { serviceRequestId } from "./services.svelte";

export type ReportDefinition = Wire["DocumentDefinition"];
export type SavedDocument = Wire["SavedDocument"];
export type ReportPage = Wire["ReportDocumentPage"];
export type ReportSection = Wire["ReportSection"];
export type SectionKind = Wire["ReportSectionKind"];
export type SectionContent = Wire["ReportSectionDraft"];
export type SectionWriting = Wire["ReportSectionWriting"];
export type WrittenKind = SectionContent["kind"];

export const sectionNames = {
  summary: "Summary",
  numbers: "At a glance",
  topics: "What you worked on",
  chat_map: "Chat map",
  priorities: "What you prioritized",
  observations: "Where you work well",
  projects: "Habits by project",
  memories: "What you settled",
  leaned_on: "What agents leaned on",
  friction: "Friction and fixes",
  automations: "You keep asking for this",
  questions: "A moment to reflect",
  time_pattern: "A pattern in your time",
  activity: "Activity",
} as const satisfies Record<SectionKind, string>;

const monthKinds = [
  "summary",
  "numbers",
  "topics",
  "chat_map",
  "priorities",
  "observations",
  "projects",
  "memories",
  "leaned_on",
  "friction",
  "automations",
  "questions",
  "time_pattern",
  "activity",
] as const satisfies readonly SectionKind[];

export function monthDefinition(timeZone: string): ReportDefinition {
  return {
    name: "Your month",
    scope: { exclude_subagents: true },
    period: { mode: "month", month: null, offset: -1 },
    time_zone: timeZone,
    sections: monthKinds.map((kind) => ({
      type: "builtin",
      id: kind,
      kind,
      enabled: true,
      width: "normal",
    })),
  };
}

export function isWritten(kind: SectionKind): kind is WrittenKind {
  return (
    kind !== "numbers" &&
    kind !== "activity" &&
    kind !== "chat_map" &&
    kind !== "memories" &&
    kind !== "leaned_on"
  );
}

type DocumentPath = Extract<
  WritePath,
  `/api/insights/documents${string}` | `/api/insights/questions/${string}` | "/api/insights/reports"
>;

async function request<P extends DocumentPath>(
  path: P,
  body: Sent<P>,
  signal: AbortSignal,
): Promise<Changed<P>> {
  return (await insightRequest(path.slice("/api/insights/".length), signal, body)) as Changed<P>;
}

export function documents(action: Wire["DocumentAction"], signal = new AbortController().signal) {
  return request("/api/insights/documents", action, signal);
}

/** Definitions are pinned when inserted; cached chart results are never reused in another scope. */
export async function savedCharts(signal: AbortSignal): Promise<Wire["Saved"][]> {
  return (await request("/api/insights/reports", { action: "list" }, signal)).reports;
}

export function insertChart(definition: ReportDefinition, chart: Wire["Saved"]): ReportDefinition {
  return {
    ...definition,
    sections: [
      ...definition.sections,
      {
        type: "chart",
        id: `chart-${newAttempt()}`,
        chart_id: chart.id,
        chart_revision: chart.revision,
        definition: structuredClone(chart.definition),
        enabled: true,
        width: "wide",
      },
    ],
  };
}

export function readDocument(report: SavedDocument, signal: AbortSignal): Promise<ReportPage> {
  return request(
    "/api/insights/documents/read",
    { id: report.id, expected_revision: report.revision },
    signal,
  );
}

/** The built-in month is a report preset; opening it never saves a definition. */
export function readMonth(
  preset: Wire["ReportMonthPreset"],
  signal: AbortSignal,
): Promise<ReportPage> {
  return request("/api/insights/documents/month", preset, signal);
}

export function monthWriting(preset: Wire["ReportMonthPreset"], signal: AbortSignal) {
  return request("/api/insights/documents/month/writing", preset, signal);
}

/** Only the built-in monthly preset may request its first writing on opening. */
export function startMonth(preset: Wire["ReportMonthPreset"]) {
  return request("/api/insights/documents/month/generate", preset, new AbortController().signal);
}

function identity(page: ReportPage, sectionId: string) {
  return {
    id: page.prepared.report.id,
    expected_revision: page.prepared.report.revision,
    ...(page.prepared.preset ? { preset: page.prepared.preset } : {}),
    expected_scope_key: page.prepared.scope_key,
    section_id: sectionId,
  };
}

export function readChart(
  page: ReportPage,
  sectionId: string,
  signal: AbortSignal,
  hour?: Wire["ActivityHour"],
) {
  return request(
    "/api/insights/documents/chart",
    {
      ...identity(page, sectionId),
      expected_source_revision: page.data.context.source_revision,
      ...(hour ? { hour } : {}),
    },
    signal,
  );
}

export function writingStatus(
  page: ReportPage,
  sectionId: string,
  signal: AbortSignal,
): Promise<SectionWriting> {
  return request("/api/insights/documents/writing", identity(page, sectionId), signal);
}

/** Only call on an explicit generation action. Retain the ID if the response is lost. */
export function generateSection(
  page: ReportPage,
  sectionId: string,
  attempt: string,
): Promise<SectionWriting> {
  return request(
    "/api/insights/documents/generate",
    {
      ...identity(page, sectionId),
      attempt,
      consent: true,
    },
    new AbortController().signal,
  );
}

export function newAttempt(): string {
  return serviceRequestId().replaceAll("-", "");
}

export function moveSection(
  definition: ReportDefinition,
  id: string,
  direction: -1 | 1,
): ReportDefinition {
  const sections = [...definition.sections];
  const index = sections.findIndex((section) => section.id === id);
  const other = index + direction;
  const selected = sections[index];
  const displaced = sections[other];
  if (!selected || !displaced) return definition;
  sections[index] = displaced;
  sections[other] = selected;
  return { ...definition, sections };
}

export type QuestionSection = Extract<ReportSection, { type: "question" }>;
export type QuestionPeriod = NonNullable<QuestionSection["period"]>;
export type ReportQuestion = Wire["ReportQuestionAnswer"];
export type QuestionAnswer = Wire["QuestionAnswer"];
export type QuestionBudget = Wire["QuestionBudget"];
export type QuestionPlan = Wire["QuestionPlan"];
export type SavedQuestion = Wire["SavedQuestion"];

/** A new question section; its plan is written the first time it is answered. */
export function insertQuestion(definition: ReportDefinition, question: string): ReportDefinition {
  return {
    ...definition,
    sections: [
      ...definition.sections,
      {
        type: "question",
        id: `question-${newAttempt()}`,
        question: question.trim(),
        period: "report",
        enabled: true,
        width: "wide",
      },
    ],
  };
}

/** A different time range needs a fresh plan, including fresh date slots. */
export function changeQuestionPeriod(
  definition: ReportDefinition,
  id: string,
  period: QuestionPeriod,
): ReportDefinition {
  return {
    ...definition,
    sections: definition.sections.map((section) => {
      if (
        section.id !== id ||
        section.type !== "question" ||
        (section.period ?? "report") === period
      )
        return section;
      const changed = { ...section, period };
      delete changed.plan;
      delete changed.planned_at;
      return changed;
    }),
  };
}

/** Only on the person's press: plans once, runs the cheapest steps and has
 * the model read them, which can take minutes. `approved` is a budget's
 * token; `alternative` re-asks by the kept plan's other reading. */
export async function answerQuestion(
  page: ReportPage,
  sectionId: string,
  options: {
    approved?: string;
    alternative?: number;
    signal: AbortSignal;
    progress: (value: QuestionProgress) => void;
  },
): Promise<ReportQuestion> {
  return reportQuestionStream(
    {
      id: page.prepared.report.id,
      expected_revision: page.prepared.report.revision,
      expected_scope_key: page.prepared.scope_key,
      section_id: sectionId,
      consent: true,
      approved: options.approved ?? null,
      alternative: options.alternative ?? null,
    },
    options.signal,
    options.progress,
  );
}

/** Save the question's method, never its answer. */
export function saveQuestion(question: string, plan: QuestionPlan): Promise<SavedQuestion> {
  return request("/api/insights/questions/save", { question, plan }, new AbortController().signal);
}

/** The saved questions; with `remove`, after deleting that one. */
export function savedQuestions(signal: AbortSignal, remove?: string) {
  return request(
    "/api/insights/questions/saved",
    remove ? { action: "delete", id: remove } : { action: "list" },
    signal,
  );
}

/** The person says the answer was wrong; kept for the evaluation only. */
export function answerWasWrong(question: string, plan: QuestionPlan, note: string | null) {
  return request(
    "/api/insights/questions/wrong",
    { question, plan, note },
    new AbortController().signal,
  );
}

function money(value: number | null | undefined): string | null {
  if (value == null) return null;
  return value < 0.01 ? "under one cent" : `about US$${value.toFixed(2)}`;
}

/** What reading chats would take, in a line. */
export function budgetLine(budget: QuestionBudget): string {
  const count = (value: number, noun: string) =>
    `${value.toLocaleString()} ${noun}${value === 1 ? "" : "s"}`;
  const likely = money(budget.likely_cost_usd);
  const most = money(budget.max_cost_usd);
  const spend =
    likely && most
      ? `likely ${likely}, at most ${most}`
      : `likely ${budget.likely_tokens.toLocaleString()} tokens, at most ${budget.max_tokens.toLocaleString()}`;
  const reading = budget.chapters > 0 ? ` and read up to ${count(budget.chapters, "chapter")}` : "";
  return `A model would test ${count(budget.candidates, "candidate chapter")} in ${count(budget.candidate_chats, "chat")} (from ${budget.seeds.join(", ")})${reading}: ${spend}.`;
}
