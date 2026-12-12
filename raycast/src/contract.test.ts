/**
 * The extension and Mash are released separately, so what the extension needs
 * from the `mash` it runs is written down in ../contract.json, and Mash's own
 * tests (cli/tests/raycast.rs) check that `mash` provides it. These tests hold
 * the extension to the same file: it runs only the commands listed, builds
 * only the links listed, and reads an answer made of the listed fields alone.
 * Change the file whenever the extension asks Mash for something new.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  appLink,
  chatLink,
  mashEnvironment,
  parseChats,
  parseStreamLine,
  parseView,
  recentChatsArguments,
  searchLink,
  streamArguments,
  viewArguments,
} from "./mash";
import { parseRecords, recordsArguments } from "./records";

interface Shape {
  readonly required?: Record<string, string>;
  readonly optional?: Record<string, string>;
  readonly values?: Record<string, unknown[]>;
}
interface Contract {
  readonly environment: Record<string, string>;
  readonly commands: { readonly name: string; readonly arguments: string[] }[];
  readonly answers: Record<string, Shape>;
  readonly links: { readonly name: string; readonly link: string }[];
}

const contract = JSON.parse(readFileSync(join(__dirname, "../contract.json"), "utf8")) as Contract;

const command = (name: string) => contract.commands.find((entry) => entry.name === name)?.arguments;
const link = (name: string) => contract.links.find((entry) => entry.name === name)?.link;

/**
 * An answer holding every field the contract lists for it and no other, one
 * row in each list. A string holds its own path, so a test can tell which
 * field a value was read from.
 */
function answer(name: string): Record<string, unknown> {
  const shape = contract.answers[name];
  const body: Record<string, unknown> = {};
  for (const [path, type] of Object.entries({ ...shape.required, ...shape.optional })) {
    const allowed = shape.values?.[path];
    const leaf: Record<string, unknown> = {
      string: allowed?.[0] ?? path,
      number: 3,
      boolean: true,
      array: shape.values?.[`${path}[]`]?.slice(0, 1) ?? [],
      any: [1],
    };
    let at = body;
    const segments = path.split(".");
    segments.forEach((segment, index) => {
      const list = segment.endsWith("[]");
      const key = list ? segment.slice(0, -2) : segment;
      if (index === segments.length - 1) {
        at[key] ??= leaf[type];
      } else if (list) {
        const rows = (at[key] ??= [{}]) as Record<string, unknown>[];
        rows[0] ??= {};
        at = rows[0];
      } else {
        at = (at[key] ??= {}) as Record<string, unknown>;
      }
    });
  }
  return body;
}

describe("the contract with Mash", () => {
  it("lists every command the extension runs, argument for argument", () => {
    expect(streamArguments("{query}", "all")).toEqual(command("search"));
    expect(streamArguments("{query}", "local", true)).toEqual(command("search-this-machine-with-subagents"));
    expect(recentChatsArguments()).toEqual(command("recent-chats"));
    expect(viewArguments({ messageId: "{message_id}" })).toEqual(command("view"));
    expect(viewArguments({ messageId: "{message_id}", machine: "{node}" })).toEqual(
      command("view-from-another-machine"),
    );
    expect(recordsArguments({ shared: false, offset: 0 })).toEqual(command("memory"));
    expect(recordsArguments({ shared: true })).toEqual(command("memory-from-every-machine"));
    expect(recordsArguments({ shared: true, cursor: "{cursor}" })).toEqual(
      command("memory-from-every-machine-next-page"),
    );
    expect(contract.commands).toHaveLength(8);
  });

  it("names the extension to Mash as the contract says", () => {
    expect(mashEnvironment({})).toEqual(contract.environment);
  });

  it("lists every mash:// link the extension builds", () => {
    const hit = { chatId: "chat-1", messageId: "m-2" };
    expect(appLink).toBe(link("app"));
    expect(searchLink("invoice exports")).toBe(link("search"));
    expect(chatLink({ ...hit, matched: false })).toBe(link("chat"));
    expect(chatLink({ ...hit, matched: true })).toBe(link("match"));
    expect(chatLink({ ...hit, matched: true, machine: "laptop" })).toBe(link("match-on-another-machine"));
    expect(contract.links).toHaveLength(5);
  });

  it("reads a whole search row from the listed fields alone", () => {
    const update = parseStreamLine(JSON.stringify(answer("search")));
    expect(update.done).toBe(true);
    expect(update.sources).toEqual([
      { label: "sources[].label", state: "searching", message: "sources[].message", timedOut: true },
    ]);
    expect(update.hits).toEqual([
      {
        chatId: "results[].chat_id",
        messageId: "results[].matches[].message_id",
        matched: true,
        title: "results[].subagent.label",
        agent: "results[].provider",
        project: "results[].project",
        projectName: "results[].project_name",
        updatedAt: new Date(3),
        passage: "results[].matches[].snippet",
        machine: "results[].node_id",
        subagent: true,
        matches: [{ messageId: "results[].matches[].message_id", passage: "results[].matches[].snippet" }],
      },
    ]);
    // Without the subagent's label a chat goes by its own title, and a
    // result found only by meaning is marked.
    const plain = answer("search") as { results: Record<string, unknown>[] };
    delete plain.results[0].subagent;
    plain.results[0].matched_by = ["meaning"];
    const [hit] = parseStreamLine(JSON.stringify(plain)).hits;
    expect(hit.title).toBe("results[].title");
    expect(hit.byMeaning).toBe(true);
  });

  it("reads a whole recent chat from the listed fields alone", () => {
    expect(parseChats(JSON.stringify(answer("chats")))).toEqual([
      {
        chatId: "chats[].chat_id",
        messageId: "chats[].lookup.view.id",
        matched: false,
        title: "chats[].subagent.label",
        agent: "chats[].provider",
        project: "chats[].project",
        projectName: "chats[].project_name",
        updatedAt: new Date(3),
        passage: "",
        subagent: true,
      },
    ]);
  });

  it("reads a whole message from the listed fields alone", () => {
    expect(parseView(JSON.stringify(answer("view")))).toEqual({
      messages: [{ id: "messages[].id", role: "messages[].role", content: "messages[].dialogue", ordinal: 3 }],
      total: 3,
    });
  });

  it("reads a whole memory from the listed fields alone", () => {
    const page = parseRecords(JSON.stringify(answer("memory")));
    expect(page.next).toBe(3);
    expect(page.cursor).toBe("next_cursor.node_id:3");
    expect(page.memories).toEqual([
      {
        id: "records[].id",
        kind: "decision",
        statement: "records[].revisions[].body.statement",
        rationale: "records[].revisions[].body.rationale",
        conditions: [],
        scope: "Personal",
        scopeKind: "personal",
        machine: "records[].node_id",
        recordedBy: "records[].revisions[].body.recorded_by",
        candidate: false,
        recordedAt: new Date(3),
        evidence: [
          {
            chatId: "records[].revisions[].evidence[].chat_id",
            messageId: "records[].revisions[].evidence[].message_id",
            quote: "records[].revisions[].evidence[].quote",
            role: "records[].revisions[].evidence[].source_role",
          },
        ],
      },
    ]);
  });

  it("reads Mash's error from the listed field", () => {
    const failed = JSON.stringify(answer("error"));
    expect(() => parseView(failed)).toThrow("error.message");
    expect(() => parseRecords(failed)).toThrow("error.message");
  });
});
