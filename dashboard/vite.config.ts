import process from "node:process";
import { fileURLToPath } from "node:url";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";
import { mcpAppBuild } from "./mcpAppBuild.js";

// A Phosphor icon carries the path data of all six weights. The dashboard
// draws four (see IconWeight in src/lib/icon.svelte.ts), so the other two are
// cut from each icon before it is compiled. A glyph whose source no longer has
// the expected shape stops the build rather than shipping untrimmed.
const unusedWeights = ["duotone", "thin"];
function phosphorWeights(): Plugin {
  return {
    name: "mash-phosphor-weights",
    enforce: "pre",
    transform(code, id) {
      if (!/phosphor-svelte\/lib\/\w+Icon\.svelte$/.test(id)) return null;
      let trimmed = code;
      for (const weight of unusedWeights) {
        const branch = new RegExp(`\\{:else if weight === "${weight}"\\}[\\s\\S]*?(?=\\{:else)`);
        if (!branch.test(trimmed)) this.error(`no ${weight} weight to trim in ${id}`);
        trimmed = trimmed.replace(branch, "");
      }
      return { code: trimmed, map: null };
    },
  };
}

// A preview on the tailnet that shows real history (`tools/worktree.sh preview
// NAME --real`) sets MASH_PREVIEW_READ_ONLY: the dev server then answers
// anything but a read itself, before the proxy, because the proxy signs every
// forwarded request in with the dashboard's token and nobody who opens the
// preview has signed in.
function readOnlyApi(): Plugin {
  return {
    name: "mash-preview-read-only",
    configureServer(server) {
      server.middlewares.use((request, response, next) => {
        const read = request.method === "GET" || request.method === "HEAD";
        if (read || !request.url?.startsWith("/api/")) return next();
        response.statusCode = 405;
        response.setHeader("content-type", "application/json");
        response.end(JSON.stringify({ message: "This preview is read-only" }));
      });
    },
  };
}

// `mash dash` serves the built files; during development the dev server
// forwards API calls to a running `mash dash`.
//
// `--mode demo` builds the same dashboard for getmash.io/demo, where it is
// answered from made-up history in the browser (see src/demo).
export default defineConfig(({ mode }) => {
  const demo = mode === "demo";
  const mcpApp = mode === "mcp-app";
  const readOnly = Boolean(process.env.MASH_PREVIEW_READ_ONLY);
  const token = readOnly ? process.env.MASH_DASH_TOKEN : undefined;
  return {
    base: demo ? "/demo/" : "/",
    ...(mcpApp ? { publicDir: false } : {}),
    plugins: [
      tailwindcss(),
      phosphorWeights(),
      svelte(),
      ...(mcpApp ? [mcpAppBuild()] : []),
      ...(readOnly ? [readOnlyApi()] : []),
      ...(demo
        ? [
            {
              name: "mash-demo-entry",
              transformIndexHtml: {
                order: "pre" as const,
                handler: (html: string) => html.replace("/src/main.ts", "/src/demo/main.ts"),
              },
            },
          ]
        : []),
    ],
    // `$lib` is where shadcn-svelte's components and their helpers live.
    resolve: { alias: { $lib: fileURLToPath(new URL("./src/lib", import.meta.url)) } },
    // Found before the first page load, so the dev server does not stop to
    // bundle the kit the first time a page that uses it opens.
    optimizeDeps: { include: ["bits-ui", "clsx", "tailwind-merge"] },
    build: mcpApp
      ? {
          outDir: "dist-mcp-app",
          emptyOutDir: true,
          sourcemap: false,
          lib: {
            entry: "./src/mcpApp/main.ts",
            name: "MashActivity",
            formats: ["iife"],
            fileName: () => "activity.js",
            cssFileName: "activity",
          },
          rolldownOptions: { output: { codeSplitting: false } },
        }
      : { outDir: demo ? "dist-demo" : "dist", emptyOutDir: true, sourcemap: false },
    server: {
      proxy: demo
        ? {}
        : {
            "/api": {
              target: process.env.MASH_DASHBOARD_API_URL || "http://127.0.0.1:8790",
              changeOrigin: true,
              ...(token ? { headers: { authorization: `Bearer ${token}` } } : {}),
            },
          },
    },
    test: { environment: "node", include: ["src/**/*.test.ts"] },
  };
});
