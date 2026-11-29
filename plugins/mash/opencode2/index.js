// Mash for OpenCode 2: the Mash skills, and the recall other agents get from
// hooks/hooks.json. `mash init` installs this package with
// `opencode plugin add` and writes the skills and hook scripts it uses to
// ~/.mash/plugin/opencode, so they always match the installed `mash`.
// OpenCode 1 loads ../opencode/index.js instead; the two plugin APIs differ.
//
// The hook scripts are the ones every agent runs. Each is given the
// Claude-shaped JSON it already reads and answers with
// `hookSpecificOutput.additionalContext`. Everything here fails open: a
// missing folder or Python, a slow index or an unexpected event shape adds
// nothing and never throws into the session.
import { spawn } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { isAbsolute, join, resolve } from "node:path";

// What `mash init` wrote; the variable is for tests.
const bundle =
  process.env.MASH_OPENCODE_BUNDLE || join(homedir(), ".mash", "plugin", "opencode");
// Tells the scripts which agent sent the payload (`recall_common.HOST`).
const HOST = "opencode";
// The limits of hooks/hooks.json, in seconds.
const SESSION_START = 5;
const PROMPT = 5;
const FILE_READ = 3;
const OUTPUT_LIMIT = 1 << 20;
// Sessions remembered at once; older ones are dropped.
const REMEMBERED = 256;

/** Run one hook script and return its additional context, or "". */
function hook(script, payload, seconds) {
  return new Promise((done) => {
    let settled = false;
    let timer;
    const finish = (text) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      done(text);
    };
    try {
      const path = join(bundle, "hooks", script);
      // hooks/python.sh picks a working Python 3; Windows has no `sh`.
      const [program, args] =
        process.platform === "win32"
          ? ["python", [path]]
          : ["sh", [join(bundle, "hooks", "python.sh"), path]];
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
  map.delete(key);
  map.set(key, value);
  if (map.size > REMEMBERED) map.delete(map.keys().next().value);
}

/** The skills `mash init` wrote, as OpenCode's skill entries. */
function skills() {
  const found = [];
  const root = join(bundle, "skills");
  for (const entry of readdirSync(root, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    try {
      const path = join(root, entry.name, "SKILL.md");
      const text = readFileSync(path, "utf8");
      const header = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?/.exec(text);
      if (!header) continue;
      const field = (name) =>
        new RegExp(`^${name}:[ \\t]*(.+)$`, "m").exec(header[1])?.[1].trim();
      const name = field("name") || entry.name;
      found.push({
        id: name,
        name,
        description: field("description"),
        path,
        content: text.slice(header[0].length),
      });
    } catch {}
  }
  return found;
}

export default {
  id: "mash",
  async setup(context) {
    // Session ID -> the session-start hook's pending text, or null once shown.
    const starts = new Map();
    // Session ID -> what the current turn's model calls are also told.
    const turns = new Map();
    const directory = () => context?.location?.directory || process.cwd();

    const start = (sessionID, cwd) => {
      if (!starts.has(sessionID)) {
        const payload = {
          hook_event_name: "SessionStart",
          session_id: sessionID,
          cwd,
          mash_host: HOST,
        };
        remember(starts, sessionID, hook("session_start.py", payload, SESSION_START));
      }
      return starts.get(sessionID);
    };

    try {
      const list = skills();
      await context.skill.transform((editor) => {
        for (const skill of list) if (!editor.get(skill.id)) editor.add(skill);
      });
    } catch {}

    // The prompt itself is stored as the person wrote it: the recall goes to
    // the model with the turn's requests, not into the saved message.
    try {
      await context.session.hook("prompt", async (event) => {
        try {
          const sessionID = event?.sessionID;
          const prompt = event?.prompt?.text;
          if (typeof sessionID !== "string") return;
          turns.delete(sessionID);
          if (typeof prompt !== "string" || !prompt.trim()) return;
          const cwd = directory();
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
          if (text) remember(turns, sessionID, text);
        } catch {}
      });
      await context.session.hook("context", (event) => {
        try {
          const text = turns.get(event?.sessionID);
          if (text && Array.isArray(event.system)) event.system.push({ type: "text", text });
        } catch {}
      });
    } catch {}

    try {
      await context.tool.hook("execute.after", async (event) => {
        try {
          if (event?.tool !== "read" || event.status !== "completed") return;
          const file = event.input?.path;
          if (typeof file !== "string" || typeof event.sessionID !== "string") return;
          const cwd = directory();
          const payload = {
            hook_event_name: "PostToolUse",
            session_id: event.sessionID,
            cwd,
            tool_name: "Read",
            tool_input: { file_path: isAbsolute(file) ? file : resolve(cwd, file) },
            mash_host: HOST,
          };
          const text = await hook("file_context.py", payload, FILE_READ);
          if (!text) return;
          const content = event.result?.content;
          if (typeof content === "string") {
            event.result = { ...event.result, content: `${content}\n\n${text}` };
          } else if (Array.isArray(content)) {
            event.result = { ...event.result, content: [...content, { type: "text", text }] };
          }
        } catch {}
      });
    } catch {}
  },
};
