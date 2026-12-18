import { Buffer } from "node:buffer";
import { createHash } from "node:crypto";
import type { Plugin } from "vite";

// MCP Apps hosts fetch one HTML resource and sandbox it. Bundle the same chart
// used by the dashboard without requiring an asset server in the iframe.
export function mcpAppBuild(): Plugin {
  return {
    name: "mash-mcp-app-html",
    generateBundle: {
      order: "post",
      handler(_options, bundle) {
        const script = bundle["activity.js"];
        const style = bundle["activity.css"];
        if (script?.type !== "chunk" || style?.type !== "asset" || Object.keys(bundle).length !== 2)
          this.error("Expected one MCP App script and its stylesheet.");
        const code = script.code.replace(/<\/script/gi, "<\\/script");
        const css =
          typeof style.source === "string" ? style.source : Buffer.from(style.source).toString();
        if (/<\/style/i.test(css))
          this.error("An MCP App stylesheet contains a closing style tag.");
        const digest = createHash("sha256").update(code).digest("base64");
        // The dashboard chart's shared kit inserts inline styles for palette
        // tokens and geometry. Script execution is limited to this bundle.
        const policy = `default-src 'none'; script-src 'sha256-${digest}'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'`;
        const html =
          `<!doctype html><html lang="en"><head><meta charset="utf-8">` +
          `<meta name="viewport" content="width=device-width, initial-scale=1">` +
          `<meta name="color-scheme" content="dark">` +
          `<meta http-equiv="Content-Security-Policy" content="${policy}">` +
          `<title>Mash Insights activity</title><style>${css}</style></head>` +
          `<body><script>${code}</script></body></html>`;
        delete bundle[script.fileName];
        delete bundle[style.fileName];
        this.emitFile({ type: "asset", fileName: "insights-activity.html", source: html });
      },
    },
  };
}
