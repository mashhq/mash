import { execFile } from "node:child_process";
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import process from "node:process";
import { promisify } from "node:util";
import { test as base, expect } from "@playwright/test";
import { original, source, statement } from "./service-history";
import { Process, unusedPort } from "./service-process";

const execute = promisify(execFile);
// The protocol this checkout speaks, from its one definition: every route but
// the readiness probe refuses a request that names none.
const protocol = ((): string => {
  const source = readFileSync(
    new URL("../../crates/mash-model/src/service_protocol.rs", import.meta.url),
    "utf8",
  );
  const value = /^pub const PROTOCOL: u32 = (\d+);$/m.exec(source)?.[1];
  if (!value) throw new Error("No PROTOCOL in crates/mash-model/src/service_protocol.rs");
  return value;
})();
const token = "browser-acceptance-laptop-token-32-characters";
const secondToken = "browser-acceptance-desktop-token-32-characters";
const required = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is required for disposable service browser acceptance`);
  return value;
};

class Service {
  readonly server: Process;
  readonly dashboard: Process;
  readonly environment: NodeJS.ProcessEnv;

  constructor(
    readonly root: string,
    readonly address: string,
    readonly url: string,
    private readonly binary: string,
    serverBinary: string,
  ) {
    this.environment = {
      ...process.env,
      MASH_USAGE: "0",
      MASH_BROWSER_TOKEN: token,
      MASH_BROWSER_SECOND_TOKEN: secondToken,
    };
    this.server = new Process(
      serverBinary,
      ["--server-config", join(root, "server.toml")],
      this.environment,
      join(root, "server.log"),
    );
    this.dashboard = new Process(
      binary,
      [
        "--config",
        this.configuration("laptop"),
        "--models-dir",
        join(root, "absent-models"),
        "dash",
        "--listen",
        new URL(url).host,
      ],
      this.environment,
      join(root, "dashboard.log"),
    );
  }

  private configuration(machine: string): string {
    return join(this.root, machine, "config.toml");
  }

  async index(machine: string, extended = false): Promise<void> {
    await source(join(this.root, machine, "history"), machine, extended);
    const result = await execute(
      this.binary,
      [
        "--config",
        this.configuration(machine),
        "--models-dir",
        join(this.root, "absent-models"),
        "index",
      ],
      { env: this.environment, timeout: 60_000 },
    );
    await writeFile(join(this.root, `${machine}-index.json`), result.stdout);
    const body: unknown = JSON.parse(result.stdout);
    expect(body).toMatchObject({ rejected_sources: 0 });
  }

  async start(): Promise<void> {
    await this.server.start(`${this.address}/v1/freshness`, token);
  }

  async memory(message: string, chat: string): Promise<void> {
    const response = await fetch(`${this.address}/v1/records/mutate`, {
      method: "POST",
      headers: {
        authorization: `Bearer ${token}`,
        "content-type": "application/json",
        "x-mash-protocol": protocol,
      },
      body: JSON.stringify({
        operation_id: "browser-memory",
        change: {
          action: "create",
          scope: { kind: "chat", id: chat },
          body: {
            statement,
            rationale: "",
            review: "established",
            recorded_by: "browser acceptance fixture",
            effective_at: null,
            details: { kind: "preference", state: "active", conditions: [] },
          },
          evidence: [
            {
              message_id: message,
              quote: original,
              purpose: "endorsement",
              expected_fingerprint: null,
            },
          ],
        },
      }),
    });
    const body: unknown = await response.json();
    expect(response.ok, JSON.stringify(body)).toBe(true);
  }
}

export const test = base.extend<{ service: Service }>({
  service: async ({ browserName }, use, info) => {
    const binary = required("MASH_TEST_CLI_BINARY");
    const serverBinary = required("MASH_TEST_SERVER_BINARY");
    const insights = required("MASH_TEST_INSIGHTS_EXECUTABLE");
    for (const name of [
      "MASH_TEST_POSTGRES_URL",
      "MASH_TEST_ANALYTICS_POSTGRES_URL",
      "MASH_TEST_QDRANT_URL",
      "MASH_TEST_QDRANT_GRPC_URL",
    ])
      required(name);
    const root = info.outputPath("processes");
    await mkdir(root, { recursive: true });
    const group = `browser-${browserName}-${randomUUID()}`;
    const address = `http://127.0.0.1:${await unusedPort()}`;
    const url = `http://127.0.0.1:${await unusedPort()}`;
    const versions = await Promise.all(
      [binary, serverBinary].map(async (path) => {
        const { stdout } = await execute(path, ["--version-info"]);
        const version: unknown = JSON.parse(stdout);
        return { path, version };
      }),
    );
    await writeFile(
      join(root, "binaries.json"),
      `${JSON.stringify({ group, versions }, null, 2)}\n`,
    );
    await writeFile(
      join(root, "server.toml"),
      `version=1
listen=${JSON.stringify(new URL(address).host)}
data_dir=${JSON.stringify(join(root, "data"))}
database_url_env='MASH_TEST_POSTGRES_URL'
analytics_database_url_env='MASH_TEST_ANALYTICS_POSTGRES_URL'
qdrant_url_env='MASH_TEST_QDRANT_URL'
qdrant_grpc_url_env='MASH_TEST_QDRANT_GRPC_URL'
[views.build]
representations='lexical-only'
[[nodes]]
group_id='${group}'
node_id='laptop'
token_env='MASH_BROWSER_TOKEN'
[[nodes]]
group_id='${group}'
node_id='desktop'
token_env='MASH_BROWSER_SECOND_TOKEN'
`,
    );
    for (const machine of ["laptop", "desktop"]) {
      const history = join(root, machine, "history");
      await source(history, machine);
      await writeFile(
        join(root, machine, "config.toml"),
        `version=1
[providers.claude-code]
roots=[${JSON.stringify(history)}]
[attachments]
share_files=true
[analytics]
executable=${JSON.stringify(insights)}
[server]
api_url='${address}'
group_id='${group}'
node_id='${machine}'
token_env='${machine === "laptop" ? "MASH_BROWSER_TOKEN" : "MASH_BROWSER_SECOND_TOKEN"}'
`,
      );
    }
    const service = new Service(root, address, url, binary, serverBinary);
    try {
      await service.start();
      await service.index("desktop");
      await service.dashboard.start(`${url}/api/health`);
      const tools = await fetch(`${url}/api/console/tools`);
      expect(tools.ok).toBe(true);
      await writeFile(join(root, "tools.json"), `${JSON.stringify(await tools.json(), null, 2)}\n`);
      await use(service);
    } finally {
      await service.dashboard.stop();
      await service.server.stop();
    }
  },
});

export { expect };
