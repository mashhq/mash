export interface InstructionEvidence {
  readonly source_id: string;
  readonly node: string;
  readonly chat_id: string;
  readonly message_id: string;
  readonly quote: string;
}

export function memoryHandoff(
  instruction: string,
  evidence: readonly InstructionEvidence[],
): string {
  return `/mash:save-memory\n\nReview this proposed instruction against its supporting messages. Show me the proposed memory and ask for confirmation before saving it.\n\nProposed instruction\n${instruction}\n\nSupporting evidence (JSON)\n${JSON.stringify(evidence, null, 2)}`;
}

export function skillDraft(
  title: string,
  instruction: string,
  evidence: readonly InstructionEvidence[],
): string {
  const name =
    title
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "")
      .slice(0, 64)
      .replace(/-$/, "") || "reusable-guidance";
  return `---\nname: ${name}\ndescription: ${JSON.stringify(`Use when applying ${title.toLowerCase()}.`)}\n---\n\n# ${title}\n\n## When to use\n\nDescribe the tasks and projects where this guidance applies.\n\n## Instructions\n\n${instruction}\n\n## Supporting evidence\n\nReview the cited conversations to confirm context before extending this guidance.\n\n\`\`\`json\n${JSON.stringify(evidence, null, 2)}\n\`\`\`\n`;
}
