const fs = require("node:fs/promises");
const path = require("node:path");
const vscode = require("vscode");

const MODEL = { id: "mash-writer", vendor: "mashfixture" };
const TOOL = "mash_canary_read";
const delay = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));

exports.activate = async (extension) => {
  const root = process.env.MASH_CANARY_VSCODE_ROOT;
  if (!root) return;
  const sessionId = process.env.MASH_CANARY_VSCODE_SESSION || "";

  extension.subscriptions.push(
    vscode.lm.registerLanguageModelChatProvider(MODEL.vendor, {
      provideLanguageModelChatInformation() {
        return [{
          id: MODEL.id,
          name: "Mash Fixture",
          family: "fixture",
          version: "1",
          maxInputTokens: 32768,
          maxOutputTokens: 2048,
          capabilities: { toolCalling: true },
        }];
      },
      async provideLanguageModelChatResponse(_model, _messages, _options, progress) {
        progress.report(new vscode.LanguageModelTextPart("Synthetic chat fixture"));
      },
      async provideTokenCount() { return 10; },
    }),
    vscode.lm.registerTool(TOOL, {
      async invoke() {
        const text = await fs.readFile(path.join(root, "project", "canary.txt"), "utf8");
        return new vscode.LanguageModelToolResult([new vscode.LanguageModelTextPart(text.trim())]);
      },
    }),
    vscode.chat.createChatParticipant("mash-test.writer-canary", async (request, context, stream) => {
      if (sessionId && context.history.length !== 2) throw new Error("Chat did not restore its first turn");
      const read = await vscode.lm.invokeTool(TOOL, {
        input: {},
        toolInvocationToken: request.toolInvocationToken,
      });
      const [text] = read.content;
      if (!(text instanceof vscode.LanguageModelTextPart)) throw new Error("File read did not return text");
      stream.markdown(text.value);
      // The editor writes the native transcript when its widget releases the session.
      void saveAndQuit(root, text.value);
    }),
  );

  await delay(2500);
  await vscode.lm.selectChatModels({ vendor: MODEL.vendor });
  if (sessionId) {
    const encoded = Buffer.from(sessionId).toString("base64url");
    const uri = vscode.Uri.parse(`vscode-chat-session://local/${encoded}`);
    await vscode.commands.executeCommand("vscode.open", uri);
    await vscode.commands.executeCommand("workbench.action.chat.openInSidebar");
  }
  const prompt = sessionId
    ? "MASH_CANARY_SECOND. Repeat the contents."
    : "MASH_CANARY_FIRST. Read canary.txt and reply with the contents.";
  await vscode.commands.executeCommand("workbench.action.chat.open", {
    query: `@mash-canary ${prompt}`,
    mode: "ask",
    modelSelector: MODEL,
  });
};

async function saveAndQuit(root, value) {
  await delay(1200);
  await vscode.commands.executeCommand("workbench.action.chat.newChat");
  await delay(2000);
  await fs.writeFile(path.join(root, "vscode-result"), value);
  await vscode.commands.executeCommand("workbench.action.quit");
}
