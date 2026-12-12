// How a demo chat is written: its messages, and a chat in a place on a
// machine. The chats themselves are in history.ts.
import type { Agent } from "../lib/types";
import type { Place } from "./places";
import type { DemoSubagent } from "./subagents";

export interface DemoMessage {
  readonly role: "user" | "assistant" | "tool";
  readonly content: string;
  readonly call?: { readonly name: string; readonly input: unknown };
  /** Set on a tool's output: the position of the call it answers. */
  readonly answers?: number;
}
export interface DemoChat {
  readonly id: string;
  readonly title: string;
  readonly agent: Agent;
  readonly machine: string;
  readonly project: string;
  readonly repository: string;
  /** How long before the page was opened the chat last changed. */
  readonly daysAgo: number;
  readonly messages: readonly DemoMessage[];
  /** Set on a chat an agent started as a subagent. */
  readonly subagent?: DemoSubagent;
}

export const user = (content: string): DemoMessage => ({ role: "user", content });
export const agent = (content: string): DemoMessage => ({ role: "assistant", content });
/** A tool call and its output, as the two messages an agent's history holds. */
export function tool(name: string, input: unknown, output: string): DemoMessage[] {
  return [
    { role: "assistant", content: "", call: { name, input } },
    { role: "tool", content: output, answers: -1 },
  ];
}

export function chat(
  id: string,
  title: string,
  by: Agent,
  machine: string,
  project: Place,
  daysAgo: number,
  messages: readonly (DemoMessage | DemoMessage[])[],
): DemoChat {
  return {
    id,
    title,
    agent: by,
    machine,
    project: project.path,
    repository: project.repository,
    daysAgo,
    messages: messages
      .flat()
      .map((message, position) =>
        message.answers === undefined ? message : { ...message, answers: position - 1 },
      ),
  };
}
