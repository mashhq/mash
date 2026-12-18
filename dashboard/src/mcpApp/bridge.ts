// The iframe channel. Messages go only to its App host, independently of the
// authenticated Mash client's connection to the history service.
const version = "2026-01-26";
const activityTool = "insights_activity_chart";

export function record(value: unknown): Record<string, unknown> | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return;
  return value as Record<string, unknown>;
}

interface Events {
  ready: (canCall: boolean) => void;
  input: (args: unknown) => void;
  result: (result: unknown) => void;
  error: (message: string) => void;
}

export function connect(events: Events) {
  let origin: string | undefined;
  let nextId = 0;
  let observer: ResizeObserver | undefined;
  const pending = new Map<
    number,
    {
      resolve: (value: unknown) => void;
      reject: (error: Error) => void;
      deadline: ReturnType<typeof setTimeout>;
    }
  >();

  function send(message: Record<string, unknown>) {
    // Sandboxed parent origins can be opaque. Check the source WindowProxy
    // for every reply and pin the reported origin after the first response.
    window.parent.postMessage(
      { jsonrpc: "2.0", ...message },
      origin && origin !== "null" ? origin : "*",
    );
  }

  function request(method: string, params: Record<string, unknown>) {
    const id = ++nextId;
    return new Promise<unknown>((resolve, reject) => {
      const deadline = setTimeout(() => {
        pending.delete(id);
        reject(new Error("The host did not respond."));
      }, 15_000);
      pending.set(id, { resolve, reject, deadline });
      send({ id, method, params });
    });
  }

  function receive(event: MessageEvent<unknown>) {
    if (event.source !== window.parent || (origin !== undefined && event.origin !== origin)) return;
    const message = record(event.data);
    if (message?.jsonrpc !== "2.0") return;
    const { id, method, params } = message;
    const reply = typeof id === "number" ? pending.get(id) : undefined;
    if (reply && typeof id === "number" && method === undefined) {
      origin ??= event.origin;
      pending.delete(id);
      clearTimeout(reply.deadline);
      if (message.error) reply.reject(new Error("The host could not complete the request."));
      else reply.resolve(message.result);
    }
    if (origin === undefined) return;
    switch (method) {
      case "ui/notifications/tool-input":
        events.input(record(params)?.arguments);
        break;
      case "ui/notifications/tool-result":
        events.result(params);
        break;
      case "ui/notifications/tool-cancelled":
        events.error("The host cancelled the Mash request.");
        break;
      case "ui/resource-teardown":
        if (typeof id === "number" || typeof id === "string") {
          send({ id, result: {} });
          close();
        }
        break;
    }
  }

  function close() {
    window.removeEventListener("message", receive);
    observer?.disconnect();
    for (const { deadline, reject } of pending.values()) {
      clearTimeout(deadline);
      reject(new Error("The host closed the chart."));
    }
    pending.clear();
  }

  if (window.parent === window) {
    events.error("Open this chart from an MCP Apps host.");
  } else {
    window.addEventListener("message", receive);
    void request("ui/initialize", {
      protocolVersion: version,
      appInfo: { name: "Mash Insights activity", version: "1.0.0" },
      appCapabilities: {},
    })
      .then((result) => {
        const response = record(result);
        if (response?.protocolVersion !== version)
          throw new Error("This host uses an unsupported chart protocol.");
        events.ready(record(record(response.hostCapabilities)?.serverTools) !== undefined);
        send({ method: "ui/notifications/initialized" });
        observer = new ResizeObserver(() => {
          send({
            method: "ui/notifications/size-changed",
            params: { height: document.body.scrollHeight },
          });
        });
        observer.observe(document.body);
      })
      .catch((error: unknown) => {
        events.error(error instanceof Error ? error.message : "The Mash chart could not connect.");
      });
  }

  return {
    close,
    details: (args: Record<string, unknown>) =>
      request("tools/call", { name: activityTool, arguments: { ...args, detail: true } }),
  };
}
