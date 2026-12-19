import { queryOptions } from "@tanstack/svelte-query";
import { isAgent, read } from "./api";
import { stableRead } from "./queries";
import type { Answer, Wire } from "./routes";
import type { Agent } from "./types";

/** Service readiness and this machine's ingestion status. */
export interface Status {
  readonly ready: boolean;
  readonly server: Wire["ServerConnection"] | null;
  readonly chats: number | null;
  readonly messages: number | null;
  readonly machines: readonly {
    readonly id: string;
    readonly revision: number;
    readonly chats: number;
    readonly messages: number;
    readonly wordsReady: boolean;
    readonly meaningReady: boolean;
  }[];
  readonly uploads: Answer<"/api/status">["uploads"];
  /** Machines whose history an upgrade asks to be read again, this one first. */
  readonly rereads: readonly {
    readonly here: boolean;
    readonly summary: string;
    readonly command: string;
  }[];
  readonly uploadError: string | null;
  readonly exporters?: Answer<"/api/status">["exporters"];
  readonly exporterError?: string | null;
  readonly connectors: NonNullable<Answer<"/api/status">["connectors"]>;
  readonly watching: boolean;
  readonly configuration: {
    readonly path: string;
    readonly loaded: boolean;
    readonly providers: readonly { readonly agent: Agent; readonly roots: readonly string[] }[];
    readonly sinceDays: number | null;
    readonly recordsEnabled: boolean;
    readonly redactOutput: boolean;
    readonly redactPublication: boolean;
  };
}

export function parseStatus(body: Answer<"/api/status">): Status {
  const config = body.configuration;
  const history = body.history;
  const machines = (history?.nodes ?? []).map((node) => ({
    id: node.node_id,
    revision: node.revision,
    chats: node.chats,
    messages: node.messages,
    wordsReady: node.lexical_current === true,
    meaningReady: node.views_current === true,
  }));
  return {
    ready: body.ready,
    server: body.server ?? null,
    chats: history ? machines.reduce((sum, machine) => sum + machine.chats, 0) : null,
    messages: history ? machines.reduce((sum, machine) => sum + machine.messages, 0) : null,
    machines,
    uploads: body.uploads,
    rereads: (body.rereads ?? []).map(({ here, summary, command }) => ({ here, summary, command })),
    uploadError: body.upload_error ?? null,
    exporters: body.exporters ?? [],
    exporterError: body.exporter_error ?? null,
    connectors: body.connectors ?? [],
    watching: body.watcher?.running === true,
    configuration: {
      path: config.path,
      loaded: config.loaded,
      providers: Object.entries(config.providers).flatMap(([agent, entry]) =>
        isAgent(agent) && entry ? [{ agent, roots: entry.roots }] : [],
      ),
      sinceDays: config.index.since_days ?? null,
      recordsEnabled: config.records.enabled,
      redactOutput: config.redaction.output,
      redactPublication: config.redaction.publication,
    },
  };
}

export const statusOptions = queryOptions({
  ...stableRead,
  queryKey: ["status"],
  queryFn: async ({ signal }) =>
    parseStatus(await read("/api/status", new URLSearchParams(), signal)),
});
