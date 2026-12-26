import starlight from "@astrojs/starlight";
import { defineConfig } from "astro/config";
import { agentationReview } from "./src/agentation.ts";

export default defineConfig({
  site: "https://ragabond.ai",
  // GitHub Pages serves files only, so a retired page stays as a small HTML
  // page that sends the reader on: "Why Ragabond" (/compare/) is now the landing
  // page, and the translated guides are paused until the docs settle
  // (docs/internal/documentation-site.md), so each language's home leads to
  // the English one.
  redirects: {
    "/compare": "/",
    "/mashy": "/bondito",
    ...Object.fromEntries(["es", "fr", "zh-cn", "ja"].map((language) => [`/${language}`, "/"])),
  },
  integrations: [
    // Adds the review toolbar in `astro dev` only (`just site-review`).
    agentationReview(),
    starlight({
      title: "Ragabond",
      favicon: "/favicon.svg",
      // Safari, iOS home screens and older browsers ignore SVG icons, so the
      // same logo also ships as PNG and ICO (rendered from favicon.svg).
      head: [
        {
          tag: "link",
          attrs: { rel: "icon", type: "image/png", sizes: "32x32", href: "/favicon-32.png" },
        },
        { tag: "link", attrs: { rel: "apple-touch-icon", href: "/apple-touch-icon.png" } },
      ],
      // The tagline, for pages that give no description of their own.
      description: "Supercharged context for your agents.",
      // src/pages/404.astro draws the missing-page screen without the hero.
      disable404Route: true,
      routeMiddleware: "./src/routeData.ts",
      // The header draws the logo itself (components/Header.astro): the blue
      // tile, then the lowercase name whose full stop is a pat of butter.
      logo: { src: "./public/mash-mark.svg" },
      social: [{ icon: "github", label: "GitHub", href: "https://github.com/ragabondhq/ragabond" }],
      // The fonts are bundled with the site, as they are with the dashboard.
      customCss: [
        "@fontsource/geist/latin-400.css",
        "@fontsource/geist/latin-500.css",
        "@fontsource/geist/latin-600.css",
        "@fontsource/geist-mono/latin-400.css",
        "@fontsource/geist-mono/latin-500.css",
        "./src/styles/theme.css",
        "./src/styles/custom.css",
        "./src/styles/docs.css",
      ],
      // Code blocks are styled in ec.config.mjs, which the guides and the
      // landing page's <Code> blocks both read.
      components: {
        Footer: "./src/components/Footer.astro",
        Head: "./src/components/Head.astro",
        Header: "./src/components/Header.astro",
        Hero: "./src/components/Hero.astro",
        PageTitle: "./src/components/PageTitle.astro",
        Search: "./src/components/Search.astro",
        Sidebar: "./src/components/Sidebar.astro",
        SocialIcons: "./src/components/SocialIcons.astro",
        ThemeProvider: "./src/components/ThemeProvider.astro",
        ThemeSelect: "./src/components/ThemeSelect.astro",
      },
      sidebar: [
        {
          label: "Start here",
          items: [
            {
              // The directory of every guide, named as its page is. The English
              // index is the landing page, which leaves the docs, so the
              // sidebar points here instead.
              label: "Ragabond documentation",
              slug: "guides",
            },
            {
              label: "Quick start",
              slug: "quick-start",
            },
            {
              label: "Installation",
              collapsed: true,
              items: [
                {
                  label: "Install Ragabond",
                  slug: "installation",
                },
                {
                  label: "Download and verify",
                  slug: "downloads",
                },
                {
                  label: "Other install methods",
                  slug: "install-methods",
                },
                {
                  label: "Ragabond service",
                  slug: "local-search",
                },
              ],
            },
            {
              label: "Use the dashboard",
              slug: "dashboard",
            },
            {
              label: "Search from the terminal",
              slug: "search",
            },
            {
              label: "Use Ragabond with your agent",
              slug: "agents",
            },
            {
              label: "Pick up past work",
              slug: "pick-up-work",
            },
            {
              label: "Privacy",
              slug: "privacy",
            },
          ],
        },
        {
          label: "Dashboard",
          items: [
            "dashboard-settings",
            "bondito",
            { label: "Insights", items: ["insights", "themes"] },
            "dashboard-access",
            "services",
          ],
        },
        {
          label: "Search",
          items: [
            "find-missing-chat",
            {
              label: "Search in other languages",
              slug: "search-languages",
            },
            {
              label: "Keep history up to date",
              slug: "synchronization",
            },
            {
              label: "Older history and search models",
              slug: "indexing",
            },
            {
              label: "Search across your machines",
              slug: "search-across-machines",
            },
            {
              label: "Set up a shared index",
              slug: "shared-index",
            },
          ],
        },
        {
          label: "Agents and memory",
          items: [
            {
              label: "Supported agents",
              slug: "supported-agents",
            },
            {
              label: "Custom agents",
              slug: "custom-agents",
            },
            {
              label: "Ragabond plugin",
              slug: "plugin",
            },
            {
              label: "Use Ragabond memory",
              slug: "records",
            },
          ],
        },
        {
          label: "Maintenance",
          items: [
            {
              label: "Back up and restore history",
              slug: "backup",
            },
            {
              label: "Upgrade Ragabond",
              slug: "upgrades",
            },
            {
              label: "Uninstall Ragabond",
              slug: "uninstall",
            },
          ],
        },
        "troubleshooting",
        {
          label: "Reference",
          items: ["architecture", "cli", "configuration", "mcp", "tools", "record-tools"],
        },
      ],
    }),
  ],
});
