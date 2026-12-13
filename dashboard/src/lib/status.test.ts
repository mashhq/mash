import { describe, expect, it } from "vitest";
import * as wire from "./status";
import { trimmed } from "./trimmed";

const parseStatus = (body: unknown) => wire.parseStatus(trimmed(body));

const body = {
  ready: true,
  server: {
    url: "http://api:8788",
    node: "xenia",
    group: "personal",
    state: "ready",
    message: null,
  },
  history: {
    nodes: [
      {
        node_id: "xenia",
        revision: 12,
        chats: 3,
        messages: 40,
        lexical_current: true,
        views_current: true,
      },
    ],
  },
  uploads: { pending_commands: 2, pending_sources: 1, acknowledged: 8, history_revision: 12 },
  upload_error: null,
  configuration: {
    path: "/config/mash/config.toml",
    loaded: true,
    providers: { codex: { roots: ["/h/.codex/sessions"] }, "future-agent": { roots: ["/x"] } },
    index: { since_days: 90 },
    embeddings: { backend: "remote", token_env: "MASH_EMBEDDING_TOKEN" },
    qdrant: { url: "http://127.0.0.1:6333", vector_search: { algorithm: "hnsw" } },
    views: { query: { ranking: "contextual-rerank" } },
    records: { enabled: true },
    redaction: { output: true, publication: false },
    server: { group_id: "personal", node_id: "xenia", api_url: "http://api:8788", token_env: "T" },
  },
};

describe("status", () => {
  it("keeps local exporter errors, and accepts status before exporter reports existed", () => {
    expect(parseStatus(body).exporters).toEqual([]);
    const report = {
      exporter: "reference",
      checked_at: 12,
      files: 2,
      rejected: 1,
      problems: [{ file: "chat.json", reason: "incomplete history" }],
      omitted_problems: 0,
    };
    expect(parseStatus({ ...body, exporters: [report] }).exporters).toEqual([report]);
  });
  it("keeps what the settings page shows and drops credential details", () => {
    const status = parseStatus(body);
    expect(status.configuration.providers).toEqual([
      { agent: "codex", roots: ["/h/.codex/sessions"] },
    ]);
    expect(status.server).toMatchObject({
      group: "personal",
      node: "xenia",
      url: "http://api:8788",
    });
    expect(JSON.stringify(status)).not.toContain("TOKEN");
    expect(status.configuration.sinceDays).toBe(90);
    expect(status.chats).toBe(3);
    expect(status.messages).toBe(40);
    expect(status.uploads?.pending_commands).toBe(2);
  });
  it("keeps unknown server counts distinct from an empty history", () => {
    const unavailable = parseStatus({ ...body, ready: false, server: null, history: null });
    expect(unavailable.server).toBeNull();
    expect(unavailable.chats).toBeNull();
    const empty = parseStatus({ ...body, history: { nodes: [] } });
    expect(empty.chats).toBe(0);
  });

  it("names history an upgrade asks to be read again, and nothing otherwise", () => {
    expect(parseStatus(body).rereads).toEqual([]);
    const reread = {
      node_id: "xenia",
      sources: 3,
      total: 10,
      here: true,
      command: "mash index",
      summary: "3 of 10 sources on this computer were read by an earlier release of Mash.",
    };
    expect(parseStatus({ ...body, rereads: [reread] }).rereads).toEqual([
      { here: true, command: "mash index", summary: reread.summary },
    ]);
  });
});
