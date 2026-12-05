import { type ChildProcess, spawn } from "node:child_process";
import { once } from "node:events";
import { appendFile, open } from "node:fs/promises";
import { createServer } from "node:net";
import { setTimeout } from "node:timers/promises";

export async function unusedPort(): Promise<number> {
  const server = createServer();
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("No loopback port allocated");
  await new Promise<void>((resolve, reject) =>
    server.close((error) => (error ? reject(error) : resolve())),
  );
  return address.port;
}

export class Process {
  private child: ChildProcess | undefined;
  private startupError: Error | undefined;

  constructor(
    private readonly command: string,
    private readonly arguments_: string[],
    private readonly environment: NodeJS.ProcessEnv,
    private readonly log: string,
  ) {}

  async start(url: string, token?: string): Promise<void> {
    this.startupError = undefined;
    const log = await open(this.log, "a");
    try {
      this.child = spawn(this.command, this.arguments_, {
        env: this.environment,
        stdio: ["ignore", log.fd, log.fd],
      });
      this.child.on("error", (error) => {
        this.startupError = error;
      });
      await appendFile(
        this.log,
        `${JSON.stringify({ pid: this.child.pid, started_at: new Date().toISOString(), url })}\n`,
      );
    } finally {
      await log.close();
    }
    const deadline = Date.now() + 60_000;
    while (Date.now() < deadline) {
      if (this.startupError) throw this.startupError;
      if (this.child.exitCode !== null) throw new Error(`${this.command} exited. Read ${this.log}`);
      try {
        const response = await fetch(url, {
          headers: token ? { authorization: `Bearer ${token}` } : {},
          signal: AbortSignal.timeout(1000),
        });
        if (response.ok) return;
      } catch {
        // The child's listener is still starting.
      }
      await setTimeout(100);
    }
    throw new Error(`${url} did not become ready. Read ${this.log}`);
  }

  async stop(): Promise<void> {
    const child = this.child;
    if (!child?.pid || child.exitCode !== null || child.signalCode !== null) return;
    const exited = once(child, "exit");
    child.kill("SIGTERM");
    const timer = globalThis.setTimeout(() => {
      if (child.exitCode === null && child.signalCode === null) child.kill("SIGKILL");
    }, 5000);
    try {
      await exited;
    } finally {
      clearTimeout(timer);
    }
  }
}
