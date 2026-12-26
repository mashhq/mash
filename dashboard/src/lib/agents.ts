import type { Agent, NativeAgent } from "./types";

export interface AgentInfo {
  readonly name: string;
  /** Its vendored provider logo (public/agents) as SVG markup filled with the
   * current colour, so a mark takes the colour of the element around it. */
  readonly logo: string;
  /** Its brand colour, the fill of its tile: a token from src/theme/tokens.css. */
  readonly tint: string;
  /** The colour of the logo on that tile: white, or dark where the tile is light. */
  readonly ink: string;
}

// The logos are inlined rather than drawn as <img> or a CSS mask: an <img>
// cannot take a colour, and a mask through an inline custom property drew
// nothing in Safari on iOS.
const files = import.meta.glob<string>("../../public/agents/*.svg", {
  query: "?raw",
  import: "default",
  eager: true,
});

/** The logo in `file` (under public/agents), filled with the current colour. */
function logo(file: string): string {
  const svg = Object.entries(files).find(([path]) => path.endsWith(`/agents/${file}`))?.[1];
  if (svg === undefined) throw new Error(`No agent logo named ${file}`);
  return svg
    .replace(/<title>.*?<\/title>/s, "")
    .replace(/\s(width|height|style|fill|role)="[^"]*"/g, "")
    .replace("<svg", '<svg fill="currentColor" aria-hidden="true" focusable="false"');
}

/** Turn an element into an agent's small mark, as AgentMark draws it. */
export function paintMark(mark: HTMLElement, info: AgentInfo): void {
  mark.className = "mark sm";
  mark.setAttribute("aria-hidden", "true");
  mark.style.background = info.tint;
  mark.style.color = info.ink;
  if (info.logo) mark.innerHTML = info.logo;
  else mark.textContent = info.name.slice(0, 1).toUpperCase();
}

export const agents: Readonly<Record<NativeAgent, AgentInfo>> = {
  "claude-code": {
    name: "Claude Code",
    logo: logo("claude.svg"),
    tint: "var(--agent-claude-code)",
    ink: "var(--agent-on)",
  },
  codex: {
    name: "Codex",
    logo: logo("openai.svg"),
    tint: "var(--agent-codex)",
    ink: "var(--agent-on-neutral)",
  },
  opencode: {
    name: "OpenCode",
    logo: logo("opencode.svg"),
    tint: "var(--agent-opencode)",
    ink: "var(--agent-on)",
  },
  copilot: {
    name: "GitHub Copilot",
    logo: logo("githubcopilot.svg"),
    tint: "var(--agent-copilot)",
    ink: "var(--agent-on)",
  },
  cursor: {
    name: "Cursor",
    logo: logo("cursor.svg"),
    tint: "var(--agent-cursor)",
    ink: "var(--agent-on-neutral)",
  },
  antigravity: {
    name: "Antigravity",
    logo: logo("antigravity.svg"),
    tint: "var(--agent-antigravity)",
    ink: "var(--agent-on)",
  },
  grok: {
    name: "Grok Build",
    logo: logo("grok.svg"),
    tint: "var(--agent-grok)",
    ink: "var(--agent-on)",
  },
};

export function isAgent(value: string): value is Agent {
  return (
    Object.hasOwn(agents, value) ||
    value === "custom" ||
    /^custom:[a-z0-9][a-z0-9_-]{0,63}$/.test(value)
  );
}

/** Recover the exporter name from the canonical chat identity. */
export function customAgent(chat: string): Agent {
  const name = chat.startsWith("custom:") ? chat.split(":", 2)[1] : undefined;
  const agent = `custom:${name ?? ""}`;
  return isAgent(agent) ? agent : "custom";
}

/** Custom agents keep the exporter's name and use the theme's neutral mark. */
export function agentInfo(agent: Agent): AgentInfo {
  if (agent === "custom" || agent.startsWith("custom:")) {
    return {
      name: agent === "custom" ? "Custom agents" : agent.slice(7),
      logo: "",
      tint: "var(--surface-rail)",
      ink: "var(--text-body)",
    };
  }
  return agents[agent as NativeAgent];
}

/** The agent a recorder's name stands for, by its id ("claude-code") or the
 * name shown for it ("Claude Code"), or undefined for anyone else. */
export function agentNamed(recorder: string): Agent | undefined {
  const wanted = recorder.trim().toLowerCase();
  if (wanted.startsWith("custom:") && isAgent(wanted)) return wanted;
  return (Object.keys(agents) as NativeAgent[]).find(
    (agent) => agent === wanted || agents[agent].name.toLowerCase() === wanted,
  );
}

/** The service's concrete adapter kind for a displayed agent choice. */
export function providerOf(agent: Agent): NativeAgent | "custom" {
  return Object.hasOwn(agents, agent) ? (agent as NativeAgent) : "custom";
}
