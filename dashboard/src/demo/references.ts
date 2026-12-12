// The demo's typed references, found in its made-up chats by a small version
// of the service's rules: files from Edit, Write and Read calls, a commit and
// a pull request a `git commit` or `gh pr create` call printed, and GitHub
// links and "committed as" SHAs said in dialogue.
import type { Answer } from "../lib/routes";
import type { DemoChat } from "./writing";

type Row = Answer<"/api/references">["references"][number];

const edits = new Set(["Edit", "Write", "MultiEdit"]);
const GITHUB = /https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/(pull|issues)\/(\d+)/g;
const SAID_COMMIT = /\bcommitted as\s+`?([0-9a-f]{7,40})\b/gi;

/** The chat's repository as the service spells it, or its folder. */
function repositoryOf(chat: DemoChat): string {
  const address = chat.repository.replace(/^https?:\/\//, "").replace(/\.git$/, "");
  return address || chat.project;
}

function filePath(input: unknown): string | undefined {
  if (typeof input !== "object" || input === null || !("file_path" in input)) return undefined;
  return typeof input.file_path === "string" ? input.file_path : undefined;
}
function command(input: unknown): string {
  if (typeof input !== "object" || input === null || !("command" in input)) return "";
  return typeof input.command === "string" ? input.command : "";
}

/** One demo chat's references, in its messages' order. */
export function demoReferences(chat: DemoChat): Row[] {
  const repository = repositoryOf(chat);
  const rows: Row[] = [];
  const add = (row: Omit<Row, "repository">, at = repository) => {
    if (
      !rows.some(
        (seen) => seen.kind === row.kind && seen.key === row.key && seen.relation === row.relation,
      )
    )
      rows.push({ ...row, repository: at });
  };
  chat.messages.forEach((message, position) => {
    const message_id = `${chat.id}-${position}`;
    const call = message.call;
    if (call) {
      const path = filePath(call.input);
      if (path && edits.has(call.name))
        add({ kind: "file", key: path, relation: "edited", message_id });
      if (path && call.name === "Read")
        add({ kind: "file", key: path, relation: "read", message_id });
    }
    if (message.role === "tool" && message.answers !== undefined) {
      const asked = command(chat.messages[message.answers]?.call?.input);
      const result_id = message_id;
      const made = /^\[[\w./-]+ ([0-9a-f]{7,40})\]/.exec(message.content);
      if (asked.startsWith("git commit") && made?.[1])
        add({ kind: "commit", key: made[1], relation: "made", message_id: result_id });
      const opened = /^https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/pull\/(\d+)$/.exec(
        message.content.trim(),
      );
      if (asked.startsWith("gh pr create") && opened) {
        const address = `github.com/${opened[1]}`;
        add(
          {
            kind: "pull_request",
            key: `${address}#${opened[2]}`,
            relation: "made",
            message_id: result_id,
          },
          address,
        );
      }
      return;
    }
    for (const found of message.content.matchAll(GITHUB)) {
      const address = `github.com/${found[1]}`;
      const kind = found[2] === "pull" ? "pull_request" : "issue";
      add({ kind, key: `${address}#${found[3]}`, relation: "mentioned", message_id }, address);
    }
    for (const found of message.content.matchAll(SAID_COMMIT))
      if (found[1])
        add({ kind: "commit", key: found[1].toLowerCase(), relation: "mentioned", message_id });
  });
  return rows;
}

/** Whether a reference answers a filter: a commit by its prefix, a file by its path's end. */
export function matches(row: Row, kind: string, key: string): boolean {
  if (row.kind !== kind) return false;
  if (kind === "commit") return row.key.startsWith(key.toLowerCase());
  if (kind === "file") return row.key === key || row.key.endsWith(`/${key}`);
  return row.key === key;
}
