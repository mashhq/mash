// Fictional monthly evidence in the same report shape the server returns.
import type {
  ReportDefinition,
  ReportPage,
  SectionContent,
  SectionKind,
} from "../lib/reportDocuments";
import type { Wire } from "../lib/routes";

const kinds: SectionKind[] = [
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
];

export function reportContents(writeup: Wire["Writeup"]): SectionContent[] {
  return [
    { kind: "summary", headline: writeup.headline, summary: writeup.summary },
    { kind: "topics", topics: writeup.topics },
    { kind: "priorities", areas: writeup.areas },
    { kind: "observations", observations: writeup.observations },
    { kind: "projects", projects: writeup.projects },
    { kind: "friction", frictions: writeup.frictions },
    { kind: "automations", automations: writeup.automations },
    { kind: "questions", questions: writeup.questions },
    {
      kind: "time_pattern",
      time_pattern: writeup.time_pattern,
      time_pattern_icon: writeup.time_pattern_icon ?? null,
    },
  ];
}

export function reportPage(
  context: Wire["Context"],
  writeup: Wire["Writeup"] | null,
  preset: Wire["ReportMonthPreset"],
  state: "current" | "stale" = "current",
): ReportPage {
  const definition: ReportDefinition = {
    name: "Your month",
    scope: { exclude_subagents: true },
    time_zone: preset.time_zone,
    period: { mode: "month", month: preset.month, offset: -1 },
    sections: kinds.map((kind) => ({
      type: "builtin",
      id: kind,
      kind,
      enabled: true,
      width: "normal",
    })),
  };
  const scopeKey = `demo-month:${preset.month}:${preset.time_zone}`;
  const contents = writeup ? reportContents(writeup) : [];
  return {
    prepared: {
      preset,
      period: context.period,
      scope_key: scopeKey,
      report: {
        id: scopeKey,
        revision: 1,
        format_version: 1,
        created_at: context.period.start,
        updated_at: context.period.start,
        definition,
      },
    },
    data: {
      context,
      memory_fingerprint: null,
      sections: kinds.map((kind) => {
        const content = contents.find((item) => item.kind === kind);
        return {
          id: kind,
          kind,
          result:
            content && writeup
              ? {
                  state,
                  saved: {
                    format_version: 1,
                    scope_key: scopeKey,
                    content,
                    history_fingerprint: context.history_fingerprint,
                    memory_fingerprint: null,
                    chats: [],
                    records: [],
                    provenance: {
                      period: context.period,
                      generated_by: writeup.generated_by,
                      generated_at: writeup.generated_at,
                      source_revision: context.source_revision,
                    },
                  },
                }
              : null,
        };
      }),
    },
  };
}
