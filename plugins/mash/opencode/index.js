// Mash for OpenCode: the Mash skills, and the recall other agents get from
// hooks/hooks.json. `mash init` writes this folder and registers it with
// `opencode plugin -g`; edits here are replaced by the next `mash init`.
//
// The hook scripts are the ones every agent runs. Each is given the
// Claude-shaped JSON it already reads and answers with
// `hookSpecificOutput.additionalContext`. Everything here fails open: a
// missing Python, a slow index or an unexpected event shape adds nothing and
// never throws into the session.
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
// Tells the scripts which agent sent the payload (`recall_common.HOST`).
const HOST = "opencode";
// The limits of hooks/hooks.json, in seconds.
const SESSION_START = 5;
const PROMPT = 5;
const FILE_READ = 3;
const OUTPUT_LIMIT = 1 << 20;
// Sessions and tool calls remembered at once; older ones are dropped.
const REMEMBERED = 256;

/** Run one hook script and return its additional context, or "". */
function hook(script, payload, seconds) {
  return new Promise((resolve) => {
    let done = false;
    let timer;
    const finish = (text) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      resolve(text);
    };
    try {
      const path = join(here, "hooks", script);
      // hooks/python.sh picks a working Python 3; Windows has no `sh`.
      const [program, args] =
        process.platform === "win32"
          ? ["python", [path]]
          : ["sh", [join(here, "hooks", "python.sh"), path]];
      const child = spawn(program, args, {
        stdio: ["pipe", "pipe", "ignore"],
        windowsHide: true,
      });
      timer = setTimeout(() => {
        try {
          child.kill();
        } catch {}
        finish("");
      }, seconds * 1000);
      let output = "";
      child.stdout.on("data", (chunk) => {
        if (output.length < OUTPUT_LIMIT) output += chunk;
      });
      child.on("error", () => finish(""));
      child.stdin.on("error", () => {});
      child.on("close", () => {
        try {
          const text = JSON.parse(output)?.hookSpecificOutput?.additionalContext;
          finish(typeof text === "string" ? text : "");
        } catch {
          finish("");
        }
      });
      child.stdin.end(JSON.stringify(payload));
    } catch {
      finish("");
    }
  });
}

/** Keep a map from growing without bound over a long-running server. */
function remember(map, key, value) {
  map.set(key, value);
  if (map.size > REMEMBERED) map.delete(map.keys().next().value);
}

let counter = 0;
/** A part ID in OpenCode's own form, so it sorts after the parts before it. */
function partID() {
  counter = (counter + 1) % 0x1000;
  const stamp = (BigInt(Date.now()) * 0x1000n + BigInt(counter)) & 0xffffffffffffn;
  const alphabet = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
  let random = "";
  for (const byte of randomBytes(14)) random += alphabet[byte % 62];
  return `prt_${stamp.toString(16).padStart(12, "0")}${random}`;
}

export default async function mash(context) {
  // Session ID -> the session-start hook's pending text, or null once shown.
  const starts = new Map();
  // Sessions another session started: their prompts are not the person's.
  const children = new Set();
  // Tool call ID -> the file a read was asked for.
  const reads = new Map();

  const directory = (known) =>
    known || context?.directory || context?.worktree || process.cwd();

  const start = (sessionID, cwd) => {
    if (!starts.has(sessionID)) {
      const payload = {
        hook_event_name: "SessionStart",
        session_id: sessionID,
        cwd: directory(cwd),
        mash_host: HOST,
      };
      remember(starts, sessionID, hook("session_start.py", payload, SESSION_START));
    }
    return starts.get(sessionID);
  };

  return {
    config: async (config) => {
      try {
        const paths = config.skills?.paths ?? [];
        config.skills = { ...config.skills, paths: [...paths, join(here, "skills")] };
      } catch {}
    },

    event: async ({ event }) => {
      try {
        if (event?.type !== "session.created") return;
        const info = event.properties?.info ?? {};
        const sessionID = event.properties?.sessionID ?? info.id;
        if (typeof sessionID !== "string") return;
        if (info.parentID) {
          children.add(sessionID);
          if (children.size > REMEMBERED) children.delete(children.values().next().value);
          return;
        }
        start(sessionID, info.directory);
      } catch {}
    },

    "chat.message": async (input, output) => {
      try {
        const sessionID = input?.sessionID ?? output?.message?.sessionID;
        if (typeof sessionID !== "string" || children.has(sessionID)) return;
        if (!Array.isArray(output?.parts) || !output.message?.id) return;
        const prompt = output.parts
          .filter((part) => part?.type === "text" && !part.synthetic && !part.ignored)
          .map((part) => part.text)
          .join("\n");
        if (!prompt.trim()) return;
        const cwd = directory(output.message.path?.cwd);
        // A session resumed after OpenCode restarted had no created event.
        const started = start(sessionID, cwd);
        const payload = {
          hook_event_name: "UserPromptSubmit",
          session_id: sessionID,
          cwd,
          prompt,
          mash_host: HOST,
        };
        const [opening, recall] = await Promise.all([
          started ?? "",
          hook("prompt_recall.py", payload, PROMPT),
        ]);
        if (started) starts.set(sessionID, null);
        const text = [opening, recall].filter(Boolean).join("\n\n");
        if (!text) return;
        output.parts.push({
          id: partID(),
          sessionID,
          messageID: output.message.id,
          type: "text",
          text,
          synthetic: true,
        });
      } catch {}
    },

    // Some OpenCode releases give the arguments only before the tool runs.
    "tool.execute.before": async (input, output) => {
      try {
        if (input?.tool !== "read" || typeof input.callID !== "string") return;
        const file = output?.args?.filePath;
        if (typeof file === "string") remember(reads, input.callID, file);
      } catch {}
    },

    "tool.execute.after": async (input, output) => {
      try {
        if (input?.tool !== "read") return;
        const file = input.args?.filePath ?? reads.get(input.callID);
        reads.delete(input.callID);
        if (typeof file !== "string" || typeof output?.output !== "string") return;
        if (typeof input.sessionID !== "string") return;
        const payload = {
          hook_event_name: "PostToolUse",
          session_id: input.sessionID,
          cwd: directory(),
          tool_name: "Read",
          tool_input: { file_path: file },
          mash_host: HOST,
        };
        const text = await hook("file_context.py", payload, FILE_READ);
        if (text) output.output += `\n\n${text}`;
      } catch {}
    },
  };
}
