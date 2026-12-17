// Saved report definitions live only for the demo page's lifetime.
import { text } from "../lib/insights";
import type { ReportPage, SavedDocument } from "../lib/reportDocuments";
import type { Wire } from "../lib/routes";
import { dayOf } from "../lib/zoneDays";
import { demoQuestionAnswer } from "./questionAnswer";
import { reflectionWriteup } from "./reflectionWriteup";
import { definition, resolve } from "./reportDefinitions";
import { evidence } from "./reportEvidence";
import { builtinChart } from "./reportMonths";
import { reportPage } from "./reportPage";

const saved = new Map<string, SavedDocument>();
let serial = 1;

function documentPage(report: SavedDocument, now: number): ReportPage {
  const period = resolve(report.definition, now);
  const { context, example } = evidence(report.definition, period, now);
  const base = reportPage(
    context,
    example && Date.parse(period.end) <= now ? reflectionWriteup(period) : null,
    {
      month: dayOf(Date.parse(period.start), period.time_zone),
      time_zone: period.time_zone,
    },
  );
  const scope_key = JSON.stringify([report.definition.scope, period]);
  return {
    prepared: { report, period, scope_key, preset: null },
    data: {
      ...base.data,
      sections: report.definition.sections.flatMap((section) => {
        if (section.type !== "builtin" || !section.enabled) return [];
        const result =
          base.data.sections.find((item) => item.kind === section.kind)?.result ?? null;
        return [
          {
            id: section.id,
            kind: section.kind,
            result: result ? { ...result, saved: { ...result.saved, scope_key } } : null,
          },
        ];
      }),
    },
  };
}

function current(request: Record<string, unknown>): SavedDocument {
  const found = saved.get(text(request.id));
  if (!found || found.revision !== request.expected_revision)
    throw new Error("This report changed. Reopen it before trying again.");
  return found;
}

export function documentDemo(
  path: string,
  request: Record<string, unknown>,
  now: number,
  pinned: (id: string, revision: number) => Wire["Definition"],
  chart: (page: ReportPage, section: Extract<Wire["ReportSection"], { type: "chart" }>) => unknown,
) {
  if (path === "/api/insights/documents") {
    if (request.action === "list") return { status: 200, body: { reports: [...saved.values()] } };
    if (request.action === "get")
      return {
        status: 200,
        body: { reports: saved.has(text(request.id)) ? [saved.get(text(request.id))] : [] },
      };
    const existing = request.id == null ? null : current(request);
    if (request.action === "delete") {
      if (!existing) throw new Error("Choose a saved report.");
      saved.delete(existing.id);
      return { status: 200, body: { reports: [], deleted: existing.id } };
    }
    if (request.action !== "save" && request.action !== "duplicate")
      throw new Error("Choose a report action.");
    if (request.action === "duplicate" && !existing)
      throw new Error("Choose a report to duplicate.");
    const input =
      request.action === "duplicate" && existing
        ? { ...existing.definition, name: text(request.name) }
        : request.definition;
    // Previously pinned definitions survive edits to the source saved chart.
    const parsePinned = (id: string, revision: number) => {
      const held = existing?.definition.sections.find(
        (section) =>
          section.type === "chart" &&
          section.chart_id === id &&
          section.chart_revision === revision,
      );
      return structuredClone(held?.type === "chart" ? held.definition : pinned(id, revision));
    };
    const parsed = definition(input, parsePinned);
    const isNew = !existing || request.action === "duplicate";
    if (isNew && saved.size >= 1000) throw new Error("The demo report limit is reached.");
    const next: SavedDocument = {
      id: isNew ? String(serial++).padStart(32, "0") : existing.id,
      revision: isNew ? 1 : existing.revision + 1,
      format_version: 1,
      created_at: isNew ? new Date(now).toISOString() : existing.created_at,
      updated_at: new Date(now).toISOString(),
      definition: parsed,
    };
    saved.set(next.id, next);
    return { status: 200, body: { reports: [structuredClone(next)] } };
  }
  if (!path.startsWith("/api/insights/documents/") || request.preset != null) return null;
  const report = current(request);
  const page = documentPage(report, now);
  if (path.endsWith("/read")) return { status: 200, body: page };
  if (request.expected_scope_key !== page.prepared.scope_key)
    throw new Error("This report scope changed. Reopen it.");
  const section = report.definition.sections.find(
    (section) => section.id === request.section_id && section.enabled,
  );
  if (!section) throw new Error("Choose an enabled report section.");
  if (path.endsWith("/writing")) return { status: 200, body: { state: "idle" } };
  if (path.endsWith("/question")) return question(report, section, request);
  if (!path.endsWith("/chart")) return null;
  if (request.expected_source_revision !== page.data.context.source_revision)
    throw new Error("This report's evidence changed. Refresh it.");
  if (section.type === "chart") return { status: 200, body: chart(page, section) };
  const { example } = evidence(report.definition, page.prepared.period, now);
  return builtinChart(page, request, now, example);
}

/** A question section answered: waiting for a budget the first time it
 * reads chats, keeping its plan in the report the first time it runs. */
function question(
  report: SavedDocument,
  section: Wire["ReportSection"],
  request: Record<string, unknown>,
) {
  if (section.type !== "question") throw new Error("Choose an enabled question section.");
  if (request.consent !== true)
    throw new Error("Confirm sending this question to your configured model service.");
  if (request.alternative != null && !section.plan)
    throw new Error("Answer the question before choosing another reading.");
  const variant =
    request.alternative != null && request.approved !== "demo-approval"
      ? "waiting"
      : section.plan
        ? "saved"
        : "answered";
  const answer = demoQuestionAnswer(section.question, variant);
  if (section.period === "all_history") answer.scope = { ...answer.scope, start: null, end: null };
  if (section.plan) return { status: 200, body: { answer, revision: report.revision } };
  const next: SavedDocument = {
    ...report,
    revision: report.revision + 1,
    updated_at: new Date().toISOString(),
    definition: {
      ...report.definition,
      sections: report.definition.sections.map((item) =>
        item.id === section.id && item.type === "question"
          ? { ...item, plan: answer.plan, planned_at: new Date().toISOString() }
          : item,
      ),
    },
  };
  saved.set(next.id, next);
  return { status: 200, body: { answer, revision: next.revision } };
}

const savedQuestions = new Map<string, Wire["SavedQuestion"]>();

/** Saved questions, for the demo page's lifetime. */
export function questionDemo(path: string, request: Record<string, unknown>) {
  if (path === "/api/insights/questions/wrong") return { status: 200, body: {} };
  if (path === "/api/insights/questions/save") {
    const plan = request.plan as Wire["QuestionPlan"];
    const id = String(savedQuestions.size + 1).padStart(32, "0");
    const held: Wire["SavedQuestion"] = {
      format_version: 1,
      id,
      phrasings: [String(request.question)],
      phrasing_digests: ["0".repeat(64)],
      interpretation: plan.interpretation,
      steps: plan.steps,
      shape: "0".repeat(64),
      saved_at: new Date().toISOString(),
      saved_by: "person",
    };
    savedQuestions.set(id, held);
    return { status: 200, body: held };
  }
  if (path === "/api/insights/questions/saved") {
    if (request.action === "delete") savedQuestions.delete(String(request.id));
    return { status: 200, body: { questions: [...savedQuestions.values()] } };
  }
  return null;
}
