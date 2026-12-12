// Typed references: the pull requests, issues, commits and files a chat made,
// edited, read or mentioned, taken by the service from exact shapes in its
// dialogue and tool calls, never from tool output text. Beside a chat they
// are summed up in one quiet line ("Opened #340 · 3 commits · edited 14
// files") that opens to the list; a reference's page lists every chat that
// touched it. A missing reference is not proof a chat never touched it.
import { read, summaryOf } from "./api";
import type { Answer, Wire } from "./routes";
import type { ChatSummary } from "./types";

export type ReferenceKind = Wire["ChatReferenceKind"];
export type Relation = Wire["ChatReferenceRelation"];

/** One identifier as one message showed it. */
export interface Reference {
  readonly kind: ReferenceKind;
  /** The repository's address, or a folder for a chat outside one. */
  readonly repository: string;
  /** `github.com/owner/repo#N`, a commit's SHA, or a repository-relative path. */
  readonly key: string;
  readonly relation: Relation;
  readonly messageId: string;
}

/** One identifier a chat touched, with how and where. */
export interface Touched {
  readonly kind: ReferenceKind;
  readonly repository: string;
  readonly key: string;
  /** How the chat related to it, strongest first. */
  readonly relations: readonly Relation[];
  /** The first message for each relation, in the same order. */
  readonly evidence: readonly { readonly relation: Relation; readonly messageId: string }[];
}

export const kinds: readonly ReferenceKind[] = ["pull_request", "issue", "commit", "file"];
const strength: readonly Relation[] = ["made", "edited", "read", "mentioned"];

function reference(row: Wire["ChatReference"]): Reference {
  return {
    kind: row.kind,
    repository: row.repository,
    key: row.key,
    relation: row.relation,
    messageId: row.message_id,
  };
}

export interface ChatReferences {
  readonly references: readonly Reference[];
  /** The chat has more than the service sends. */
  readonly truncated: boolean;
}

export function parseChatReferences(body: Answer<"/api/references">): ChatReferences {
  return { references: body.references.map(reference), truncated: body.truncated === true };
}

export async function chatReferences(
  id: string,
  node: string,
  signal: AbortSignal,
): Promise<ChatReferences> {
  return parseChatReferences(
    await read("/api/references", new URLSearchParams({ id, node }), signal),
  );
}

/** Each identifier once, in the order the chat first touched it. */
export function touched(references: readonly Reference[]): Touched[] {
  const found = new Map<string, Reference[]>();
  for (const row of references) {
    const id = `${row.kind}\n${row.repository}\n${row.key}`;
    found.set(id, [...(found.get(id) ?? []), row]);
  }
  return [...found.values()].flatMap((rows) => {
    const [first] = rows;
    if (!first) return [];
    const evidence = strength.flatMap((relation) => {
      const at = rows.find((row) => row.relation === relation);
      return at ? [{ relation, messageId: at.messageId }] : [];
    });
    return [
      {
        kind: first.kind,
        repository: first.repository,
        key: first.key,
        relations: evidence.map((entry) => entry.relation),
        evidence,
      },
    ];
  });
}

/** The message showing the strongest way any of `items` was touched. */
export function strongestEvidence(items: readonly Touched[]): string {
  for (const relation of strength)
    for (const item of items) {
      const found = item.evidence.find((entry) => entry.relation === relation);
      if (found) return found.messageId;
    }
  return "";
}

/** How a reference is shown short: `#340`, `abc1234`, a file's name. */
export function shortName(kind: ReferenceKind, key: string): string {
  switch (kind) {
    case "pull_request":
    case "issue":
      return `#${key.split("#").pop() ?? key}`;
    case "commit":
      return key.slice(0, 7);
    case "file":
      return key.split("/").pop() || key;
  }
}

/** A repository address without its host: `owner/name`. */
export function repositoryName(repository: string): string {
  return repository.replace(/^github\.com\//, "");
}

const nouns: Record<ReferenceKind, readonly [string, string]> = {
  pull_request: ["pull request", "pull requests"],
  issue: ["issue", "issues"],
  commit: ["commit", "commits"],
  file: ["file", "files"],
};
const verbs: Record<ReferenceKind, Partial<Record<Relation, string>>> = {
  pull_request: { made: "opened" },
  issue: { made: "opened" },
  commit: { made: "committed" },
  file: { edited: "edited", read: "read" },
};

/** One kind's phrase, by the strongest way the chat touched any of them. */
function phrase(kind: ReferenceKind, items: readonly Touched[]): string | undefined {
  const top = strength.find((relation) => items.some((item) => item.relations[0] === relation));
  if (!top) return undefined;
  const verb = verbs[kind][top];
  const counted = verb ? items.filter((item) => item.relations[0] === top) : items;
  const only = counted.length === 1 ? counted[0] : undefined;
  const [one, many] = nouns[kind];
  const what = only
    ? shortName(kind, only.key)
    : `${counted.length.toLocaleString()} ${counted.length === 1 ? one : many}`;
  return verb ? `${verb} ${what}` : what;
}

/** "Opened #340 · 3 commits · edited 14 files": one phrase a kind. */
export function summaryLine(items: readonly Touched[]): string {
  const phrases = kinds.flatMap((kind) => {
    const said = phrase(
      kind,
      items.filter((item) => item.kind === kind),
    );
    return said ? [said] : [];
  });
  const line = phrases.join(" · ");
  return line.charAt(0).toUpperCase() + line.slice(1);
}

/** How a reference is named in a heading: "Pull request #340", "Commit abc1234". */
export function referenceTitle(kind: ReferenceKind, key: string): string {
  const [one] = nouns[kind];
  const name = kind === "file" ? key : shortName(kind, key);
  return `${one.charAt(0).toUpperCase()}${one.slice(1)} ${name}`;
}

export const kindLabels: Record<ReferenceKind, string> = {
  pull_request: "Pull requests",
  issue: "Issues",
  commit: "Commits",
  file: "Files",
};

/** How a chat related to a reference, in the words its kind takes. */
export function relationWord(kind: ReferenceKind, relation: Relation): string {
  return verbs[kind][relation] ?? relation;
}

/** One chat that touched a reference, with how. */
export interface TouchingChat {
  readonly chat: ChatSummary;
  readonly references: readonly Touched[];
}
export interface ReferencePage {
  readonly chats: readonly TouchingChat[];
  readonly nextOffset: number | null;
}

export function parseReferencePage(body: Answer<"/api/reference">): ReferencePage {
  return {
    chats: body.chats.map((row) => ({
      // Every row names its machine, so none falls back to this one.
      chat: summaryOf(row, ""),
      references: touched((row.references ?? []).map(reference)),
    })),
    nextOffset: body.next_offset ?? null,
  };
}

export async function referencePage(
  kind: ReferenceKind,
  key: string,
  offset: number,
  signal: AbortSignal,
): Promise<ReferencePage> {
  const params = new URLSearchParams({ kind, key, offset: String(offset) });
  return parseReferencePage(await read("/api/reference", params, signal));
}
