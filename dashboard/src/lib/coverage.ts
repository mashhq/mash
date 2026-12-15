/** How many of a result's chats have the derived fields it reads, by state. */
export interface FieldCoverage {
  readonly field: string;
  readonly chats: number;
  readonly current: number;
  readonly stale: number;
  readonly missing: number;
  readonly excluded: number;
  readonly failed: number;
}

const STATES = ["current", "stale", "missing", "excluded", "failed"] as const;

const FIELD_NAMES: Readonly<Record<string, string>> = {
  sessions: "Sessions",
  activity_spans: "Busy time",
  programs: "Programs",
  references: "References",
  annotations: "Annotations",
};

function count(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0)
    throw new Error("Mash returned an invalid coverage count.");
  return value;
}

export function parseCoverage(value: unknown): readonly FieldCoverage[] {
  if (!Array.isArray(value)) throw new Error("Mash returned invalid coverage.");
  return value.map((item) => {
    if (!item || typeof item !== "object" || Array.isArray(item))
      throw new Error("Mash returned invalid coverage.");
    const row = item as Record<string, unknown>;
    if (typeof row.field !== "string") throw new Error("Mash returned invalid coverage.");
    const states = Object.fromEntries(
      STATES.map((state) => [state, count(row[state] ?? 0)]),
    ) as Record<(typeof STATES)[number], number>;
    return { field: row.field, chats: count(row.chats), ...states };
  });
}

/** The one quiet line a result shows when some of its chats lack a derived
 * field, and what each field lacks; `null` when every chat has all of them. */
export function coverageNote(coverage: readonly FieldCoverage[] | undefined): {
  readonly line: string;
  readonly details: readonly string[];
  /** Whether a field Mash derives by itself is incomplete. */
  readonly derived: boolean;
} | null {
  const incomplete = (coverage ?? []).filter((field) => field.current < field.chats);
  if (incomplete.length === 0) return null;
  const least = incomplete.reduce((low, field) => (field.current < low.current ? field : low));
  const number = (value: number) => value.toLocaleString();
  return {
    line: `Covers ${number(least.current)} of ${number(least.chats)} chats`,
    details: incomplete.map((field) => {
      const parts = [
        field.stale &&
          (field.field === "annotations"
            ? `${number(field.stale)} changed since they were annotated`
            : `${number(field.stale)} made by an older rule`),
        field.missing &&
          `${number(field.missing)} ${field.field === "annotations" ? "not annotated" : "not derived yet"}`,
        field.excluded && `${number(field.excluded)} excluded`,
        field.failed && `${number(field.failed)} failed`,
      ].filter(Boolean);
      return `${FIELD_NAMES[field.field] ?? field.field}: ${number(field.current)} of ${number(field.chats)} chats current; ${parts.join(", ")}.`;
    }),
    derived: incomplete.some((field) => field.field !== "annotations"),
  };
}

/** How a report section was made. */
export type SectionMethodKind = "counted" | "clustered" | "written";

export function sectionMethod(kind: string): SectionMethodKind {
  if (kind === "chat_map") return "clustered";
  if (["numbers", "activity", "memories", "leaned_on"].includes(kind)) return "counted";
  return "written";
}

/** The distinct chats a written section cites, by source and chat. */
export function citedChats(value: unknown): number {
  const seen = new Set<string>();
  const walk = (item: unknown): void => {
    if (Array.isArray(item)) {
      for (const entry of item) walk(entry);
    } else if (item && typeof item === "object") {
      const row = item as Record<string, unknown>;
      if (typeof row.source_id === "string" && typeof row.chat_id === "string")
        seen.add(`${row.source_id}\u0000${row.chat_id}`);
      for (const entry of Object.values(row)) walk(entry);
    }
  };
  walk(value);
  return seen.size;
}
