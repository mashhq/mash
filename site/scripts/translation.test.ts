import { describe, expect, it } from "vitest";
import { markdown } from "./markdown.ts";
import {
  prepareTranslation,
  readTranslationSource,
  recordedTranslationRevision,
  translationStatus,
} from "./translation.ts";
import { readLocaleGuides } from "./translation-links.ts";

const source = {
  file: "docs/privacy.md",
  revision: "3".repeat(64),
  body: `# History

Open [the guide](installation.md#uninstall).

## Search

Choose **Skip agent connections** and run \`mash dash\`.

\`\`\`sh
mash search 'migration' --local
\`\`\`
`,
};

describe("documentation translation drafts", () => {
  it("distinguishes missing and untracked translations from changed sources", () => {
    const current = `<!-- mash-docs-source: ${source.revision} -->`;
    expect(translationStatus(source.revision)).toBe("missing");
    expect(translationStatus(source.revision, "# Guide")).toBe("untracked");
    expect(translationStatus(source.revision, current)).toBe("current");
    expect(translationStatus("4".repeat(64), current)).toBe("outdated");
  });

  it("keeps all sections, real UI labels, commands and link destinations", () => {
    const draft = prepareTranslation(source, "docs/fr/privacy.md");
    expect(draft.passages).not.toContain("Skip agent connections");
    const output = draft.render({
      translations: [
        "Historique",
        "Ouvrez ",
        "le guide",
        ".",
        "Rechercher",
        "Choisissez ",
        " et lancez ",
        ".",
      ],
    });
    expect(output).toContain("# Historique");
    expect(output).toContain("## Rechercher");
    expect(output).toContain("Ouvrez [le guide](../installation.md#uninstall).");
    expect(output).toContain("**Skip agent connections** et lancez `mash dash`");
    expect(output).toContain("mash search 'migration' --local");
    expect(recordedTranslationRevision(output)).toBe(source.revision);
  });

  it.each([
    {
      locale: "fr",
      translations: [
        "Installer",
        "Avec ",
        "Node.js",
        " et Rust, lancez\n",
        " avant de continuer. La version s’affiche-t-elle\u202f?",
      ],
      sentence:
        "Avec [Node.js](https://nodejs.org/) et Rust, lancez `mash --version` avant de continuer. La version s’affiche-t-elle\u202f?",
    },
    {
      locale: "zh-cn",
      translations: ["安装", "准备好", "Node.js", "，然后运行 ", "，再继续。"],
      sentence: "准备好[Node.js](https://nodejs.org/)，然后运行 `mash --version`，再继续。",
    },
  ])(
    "preserves $locale spacing around a link and command",
    ({ locale, translations, sentence }) => {
      const draft = prepareTranslation(
        {
          ...source,
          body: "# Install\n\nWith [Node.js](https://nodejs.org/), and Rust, run `mash --version` before continuing.",
        },
        `docs/${locale}/install-methods.md`,
      );
      expect(draft.passages).toEqual([
        "Install",
        "With ",
        "Node.js",
        ", and Rust, run ",
        " before continuing.",
      ]);
      expect(draft.render({ translations })).toContain(sentence);
    },
  );

  it("rejects a missing or empty translation before returning Markdown", () => {
    const draft = prepareTranslation(source, "docs/fr/privacy.md");
    expect(() => draft.render({ translations: draft.passages.slice(1) })).toThrow(
      "Expected exactly",
    );
    expect(() => draft.render({ translations: draft.passages.map(() => " ") })).toThrow(
      "passage 1 is missing or empty",
    );
  });

  it("keeps text returned by the translator from creating Markdown links or HTML", () => {
    const draft = prepareTranslation(
      { ...source, body: "# History\n\nOpen the guide." },
      "docs/fr/privacy.md",
    );
    const output = draft.render({ translations: ["Historique", "[Bad](//example.com) <script>"] });
    const body = markdown.parse(output).children[1];
    expect(body?.type).toBe("paragraph");
    if (body?.type !== "paragraph") throw new Error("Expected a paragraph");
    expect(body.children.map((node) => node.type)).toEqual(["text"]);
    expect(() =>
      draft.render({ translations: ["Historique", "Ouvrez https://example.com"] }),
    ).toThrow("changed a heading, link or code example");
  });

  it("takes both commands and the first search from the real English quick start", async () => {
    const quickStart = await readTranslationSource("quick-start");
    expect(quickStart.body).toMatch(/^# Quick start/);
    expect(quickStart.body).toContain("sh -s -- --dashboard");
    expect(quickStart.body).toContain(" -Dashboard");
    expect(quickStart.body).toContain("## Find your first chat");
    expect(quickStart.body).not.toContain("## Licence");
  });

  it("can draft the installation guide without translating setup choices or shell commands", async () => {
    const installation = await readTranslationSource("installation");
    // A Spanish download guide that has the linked section.
    const guides = new Map([["downloads.md", new Set(["#inspect-the-installer"])]]);
    const draft = prepareTranslation(installation, "docs/es/installation.md", guides);
    expect(draft.passages).not.toContain("Set up and index without connecting agents");
    const output = draft.render({
      translations: draft.passages.map((passage) =>
        passage === "Uninstall" ? "Desinstala Ragabond" : passage,
      ),
    });
    expect(output).toContain("**Set up and index without connecting agents**");
    expect(output).toContain("mash services start");
    expect(output).toContain("(downloads.md#inspect-the-installer)");
    expect(output).toContain('<span id="uninstall"></span>');
    expect(recordedTranslationRevision(output)).toBe(installation.revision);
  });

  it("drafts search service recovery with exact commands and links back to localized setup", async () => {
    const [source, guides] = await Promise.all([
      readTranslationSource("local-search"),
      readLocaleGuides("fr"),
    ]);
    const draft = prepareTranslation(source, "docs/fr/local-search.md", guides);
    const output = draft.render({
      translations: draft.passages.map((passage) =>
        passage === "Connect this computer" ? "Connecter cet ordinateur" : passage,
      ),
    });
    expect(output).toContain('<span id="connect-this-computer"></span>');
    expect(output).toContain("docker compose logs mash");
    expect(output).toContain("[server]");
    expect(output).toContain("../../deployment/compose/README.md");
    expect(recordedTranslationRevision(output)).toBe(source.revision);
  });

  it("drafts troubleshooting with exact diagnosis commands and visible choices", async () => {
    const [source, guides] = await Promise.all([
      readTranslationSource("troubleshooting"),
      readLocaleGuides("fr"),
    ]);
    const draft = prepareTranslation(source, "docs/fr/troubleshooting.md", guides);
    const output = draft.render({
      translations: draft.passages.map((passage) =>
        passage === "Search returns no results" ? "La recherche ne donne aucun résultat" : passage,
      ),
    });
    expect(output).toContain('<span id="search-returns-no-results"></span>');
    expect(output).toContain("mash status --installation --agent claude-code --probe");
    expect(output).toContain("docker compose ps");
    expect(output).toContain(
      "(../find-missing-chat.md#the-chat-is-listed-but-search-finds-nothing)",
    );
    expect(recordedTranslationRevision(output)).toBe(source.revision);
  });

  it("drafts the support guide while keeping the setup wizard label and source revision", async () => {
    const support = await readTranslationSource("supported-agents");
    const draft = prepareTranslation(support, "docs/es/supported-agents.md");
    expect(draft.passages).toContain("Supported agents");
    expect(draft.passages).not.toContain("Customize setup");
    const output = draft.render({ translations: draft.passages });
    expect(output).toContain("**Customize setup**");
    expect(output).toContain("../agents.md#connect-claude-code-codex-or-copilot");
    expect(recordedTranslationRevision(output)).toBe(support.revision);
  });

  it("keeps manual section anchors local and protects the actual connection prompts", async () => {
    const source = await readTranslationSource("agents");
    const draft = prepareTranslation(source, "docs/fr/agents.md");
    const output = draft.render({ translations: draft.passages });

    for (const label of [
      "Connect an agent",
      "go through setup",
      "Use existing settings",
      "Which agents should get access to Ragabond search?",
      "Set up without indexing",
    ]) {
      expect(draft.passages).not.toContain(label);
      expect(output).toContain(`**${label}**`);
    }
    expect(output).toContain('<span id="try-it"></span>');
    expect(output).toContain("[Try a search](#try-it)");
    expect(output).toContain("../configuration.md#connected-agents");
  });

  it("drafts the dashboard guide with literal menu labels and commands", async () => {
    const dashboard = await readTranslationSource("dashboard");
    const draft = prepareTranslation(dashboard, "docs/es/dashboard.md");
    const output = draft.render({ translations: draft.passages });

    for (const label of [
      "Choose agents to connect",
      "Clear filters",
      "connect Ragabond to",
      "search: default",
      "memory from this chat",
      "no agents",
      "overview:",
    ]) {
      expect(draft.passages).not.toContain(label);
      expect(output).toContain(`**${label}**`);
    }
    expect(output).toContain("```sh\nmash dash\n```");
    expect(output).toContain("../bondito.md");
    expect(output).toContain("../dashboard-access.md#set-it-up-by-hand");
    expect(recordedTranslationRevision(output)).toBe(dashboard.revision);
  });

  it("keeps the browser trial's choices recognizable in translated privacy guides", async () => {
    const privacy = await readTranslationSource("privacy");
    const draft = prepareTranslation(privacy, "docs/es/privacy.md");
    const output = draft.render({ translations: draft.passages });
    for (const label of ["another number of days", "no agents"]) {
      expect(draft.passages).not.toContain(label);
      expect(output).toContain(`**${label}**`);
    }
  });

  it("keeps numbered section links local when duplicate English headings are translated", () => {
    const draft = prepareTranslation(
      {
        ...source,
        body: "# Setup\n\n[Read the next section](#start-1).\n\n## Start\n\n## Start",
      },
      "docs/fr/privacy.md",
    );
    const output = draft.render({
      translations: draft.passages.map((passage) => (passage === "Start" ? "Début" : passage)),
    });
    expect(output).toContain("[Read the next section](#start-1)");
    expect(output).toContain('<span id="start"></span>\n\n## Début');
    expect(output).toContain('<span id="start-1"></span>\n\n## Début');
    expect(draft.render({ translations: draft.passages })).not.toContain("<span");
  });

  it("uses translated guides only when the linked section exists", async () => {
    const quickStart = await readTranslationSource("quick-start");
    // French guides that have these sections; nothing else is translated.
    const localeGuides = new Map([
      ["installation.md", new Set(["#what-setup-changes"])],
      ["dashboard.md", new Set(["#set-up-ragabond-from-the-dashboard", "#find-and-read-a-chat"])],
      ["agents.md", new Set(["#connect-claude-code-codex-or-copilot"])],
      ["quick-start.md", new Set(["#quick-start", "#try-it"])],
    ]);
    const draft = prepareTranslation(quickStart, "docs/fr/quick-start.md", localeGuides);
    const output = draft.render({ translations: draft.passages });
    expect(output).toContain("(installation.md#what-setup-changes)");
    expect(output).toContain("(dashboard.md#set-up-ragabond-from-the-dashboard)");
    expect(output).toContain("(dashboard.md#find-and-read-a-chat)");
    expect(output).toContain("(agents.md#connect-claude-code-codex-or-copilot)");
    expect(output).toContain("(installation.md)");

    const partial = prepareTranslation(
      {
        ...source,
        file: "docs/agents.md",
        body: "# History\n\n[Setup](../README.md#quick-start), then [search](../README.md#try-it) or read [another section](dashboard.md#english-only).",
      },
      "docs/fr/agents.md",
      localeGuides,
    );
    expect(partial.render({ translations: partial.passages })).toContain(
      "[Setup](quick-start.md), then [search](quick-start.md#try-it) or read [another section](../dashboard.md#english-only)",
    );
  });

  it("lists distinct English documentation fallbacks after resolving locale links", () => {
    const sourceWithLinks = {
      ...source,
      file: "docs/agents.md",
      body: `# Guide

[Dashboard update behavior](dashboard.md#keep-your-place) and [that same section][again].
[Configuration](configuration.md?from=guide#local-qdrant) and [README highlights](../README.md#highlights).
[Local details](#details), [installation](installation.md#connect-your-histories) and [quick start](../README.md#quick-start).
[External site](https://example.com/README.md), [site path](/privacy/), and [contributing](../CONTRIBUTING.md).
![Dashboard](../assets/dashboard-demo.png)

## Details

[again]: ./dashboard.md#keep-your-place
`,
    };
    const guides = new Map([
      ["installation.md", new Set(["#connect-your-histories"])],
      ["dashboard.md", new Set(["#set-up-ragabond-from-the-dashboard"])],
      ["quick-start.md", new Set(["#quick-start"])],
    ]);
    const draft = prepareTranslation(sourceWithLinks, "docs/ja/agents.md", guides);

    expect(draft.englishFallbacks).toEqual([
      "../../README.md#highlights",
      "../configuration.md?from=guide#local-qdrant",
      "../dashboard.md#keep-your-place",
    ]);
    const output = draft.render({ translations: draft.passages });
    expect(output).toContain("[Dashboard update behavior](../dashboard.md#keep-your-place)");
    expect(output).toContain("[again]: ../dashboard.md#keep-your-place");
    expect(output).toContain("[Local details](#details)");
    expect(output).toContain("[installation](installation.md#connect-your-histories)");
    expect(output).toContain("[quick start](quick-start.md)");
    expect(output).toContain("![Dashboard](../../assets/dashboard-demo.png)");

    guides.delete("quick-start.md");
    const missingQuickStart = prepareTranslation(sourceWithLinks, "docs/ja/agents.md", guides);
    expect(missingQuickStart.englishFallbacks).toContain("../../README.md#quick-start");
    expect(missingQuickStart.render({ translations: missingQuickStart.passages })).toContain(
      "[quick start](../../README.md#quick-start)",
    );
  });

  it("can draft a guide before its locale directory has been created", async () => {
    expect(await readLocaleGuides("unconfigured-test-locale")).toEqual(new Map());
  });

  it("uses the English documentation index as the source for translated directories", async () => {
    const guides = await readTranslationSource("guides");
    expect(guides.file).toBe("docs/README.md");
    expect(guides.body).toContain("## Using Ragabond");
    expect(guides.body).toContain('<span id="find-past-work"></span>\n\n### Dashboard');

    const localeGuides = new Map([["guides.md", new Set(["#find-past-work"])]]);
    const draft = prepareTranslation(
      { ...source, body: "# Guide\n\n[Find past work](README.md#find-past-work)." },
      "docs/fr/privacy.md",
      localeGuides,
    );
    expect(draft.render({ translations: draft.passages })).toContain(
      "[Find past work](guides.md#find-past-work)",
    );
  });

  it("rejects a translation that would make an old section link point to a different heading", () => {
    const draft = prepareTranslation(
      { ...source, body: "# Guide\n\n## Start\n\n## Finish" },
      "docs/fr/privacy.md",
    );
    expect(() => draft.render({ translations: ["Guide", "Début", "Start"] })).toThrow(
      "A translated heading conflicts with section link #start",
    );
  });
});
