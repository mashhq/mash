// What the reflection's "one thing to try" hands on. The dashboard writes no
// files and saves nothing itself: each action becomes text the reader copies,
// or a prompt their agent opens with, where the agent asks before it writes.
import { type InstructionEvidence, memoryHandoff } from "./insightActions";
import {
  type Evidence,
  findChat,
  type ReflectionContext,
  type SuggestionAction,
} from "./reflection";

function cited(context: ReflectionContext, evidence: readonly Evidence[]): InstructionEvidence[] {
  return evidence.map((item) => ({ ...item, node: findChat(context, item)?.machine ?? "" }));
}

export interface ActionSheet {
  readonly title: string;
  readonly lede: string;
  /** What the sheet shows and copies. */
  readonly text: string;
  /** The prompt an agent opens with, to carry the action out after asking. */
  readonly prompt: string;
  /** A file the text can be saved as, for a skill. */
  readonly download?: string;
}

export function actionLabel(action: SuggestionAction): string {
  if (action.kind === "memory") return "Save memory";
  if (action.kind === "skill") return "Draft skill";
  return "Add to AGENTS.md";
}

export function actionSheet(
  action: SuggestionAction,
  context: ReflectionContext,
  evidence: readonly Evidence[],
): ActionSheet {
  switch (action.kind) {
    case "memory":
      return {
        title: "Save memory",
        lede: "A note Mash keeps for your agents. Your agent shows it with its sources and saves it only when you confirm.",
        text: action.statement,
        prompt: memoryHandoff(action.statement, cited(context, evidence)),
      };
    case "skill":
      return {
        title: "Draft skill",
        lede: "A skill your agent can follow. Edit it, then add it to your agent's skills.",
        text: action.body,
        prompt: `Add this skill as ${action.name}/SKILL.md in my agent skills folder. Show me where it will go and wait for my confirmation before writing it.\n\n${action.body}`,
        download: "SKILL.md",
      };
    case "agents_md":
      return {
        title: "Add to AGENTS.md",
        lede: `A suggested change to ${action.path}. Your agent applies it; you review the diff first.`,
        text: action.diff,
        prompt: `Apply this change to ${action.path}. Show me the result as a diff and wait for my approval before writing.\n\n\`\`\`diff\n${action.diff}\n\`\`\``,
      };
  }
}
