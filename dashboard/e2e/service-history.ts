import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";

export const statement = "Browser preference for concise replies";
export const original = "Browser acceptance evidence. I prefer concise replies.";
export const appended = "A new message arrived after the Mash service restarted.";
// A complete 40×24 PNG, decoded by the real attachment thumbnail.
const png =
  "iVBORw0KGgoAAAANSUhEUgAAACgAAAAYCAIAAAAH5iiXAAAAKElEQVR4nGM4UaExIIhh1OJRi0ctHrV41OJRi0ctHrV41OJRi4ePxQAsO0ZM4fO3aAAAAABJRU5ErkJggg==";
const timestamp = new Date().toISOString();

export async function source(root: string, machine: string, extended = false): Promise<void> {
  await mkdir(root, { recursive: true });
  const sessionId = `browser-${machine}`;
  const messages = [
    {
      type: "user",
      sessionId,
      uuid: `${machine}-question`,
      timestamp,
      cwd: "/browser-fixture",
      message: {
        role: "user",
        content:
          machine === "laptop"
            ? [
                { type: "text", text: original },
                { type: "image", source: { type: "base64", media_type: "image/png", data: png } },
                {
                  type: "document",
                  title: "browser-notes.txt",
                  source: {
                    type: "base64",
                    media_type: "text/plain",
                    data: Buffer.from("Browser attachment evidence").toString("base64"),
                  },
                },
              ]
            : "Other machine browser acceptance evidence.",
      },
    },
    {
      type: "assistant",
      sessionId,
      uuid: `${machine}-answer`,
      timestamp,
      parentUuid: `${machine}-question`,
      message: { role: "assistant", content: "Browser acceptance response." },
    },
  ];
  if (extended)
    messages.push({
      type: "assistant",
      sessionId,
      uuid: `${machine}-new`,
      timestamp,
      parentUuid: `${machine}-answer`,
      message: { role: "assistant", content: appended },
    });
  await writeFile(
    join(root, "session.jsonl"),
    `${messages.map((entry) => JSON.stringify(entry)).join("\n")}\n`,
  );
}
