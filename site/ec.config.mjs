// How code blocks are drawn, in the guides and in the landing page's <Code>
// blocks alike. It lives in its own file because the <Code> component can
// only read options that include a plugin from here.
//
// Code blocks are raised windows: a hairline ring and a soft shadow, a bar
// with the systems' marks beside the title (scripts/systems.ts), and a quiet
// copy button. docs.css draws the rest.
import { systemMarks } from "./scripts/systems.ts";

/** @type {import("@astrojs/starlight/expressive-code").StarlightExpressiveCodeOptions} */
export default {
  plugins: [systemMarks()],
  // Long commands wrap inside the window instead of scrolling sideways.
  defaultProps: { wrap: true, preserveIndent: true },
  styleOverrides: {
    borderRadius: "var(--radius-7)",
    borderWidth: "0",
    borderColor: "transparent",
    codeBackground: "var(--surface-code)",
    codeFontFamily: "var(--type-mono)",
    codeFontSize: "0.8125rem",
    codeLineHeight: "1.8",
    codePaddingBlock: "1rem",
    codePaddingInline: "1.125rem",
    uiFontFamily: "var(--type-sans)",
    uiFontWeight: "500",
    uiFontSize: "0.8125rem",
    frames: {
      shadowColor: "transparent",
      frameBoxShadowCssValue: "var(--shadow-float)",
      editorBackground: "var(--surface-code)",
      editorTabBarBackground: "var(--surface-code)",
      editorTabBarBorderColor: "transparent",
      editorTabBarBorderBottomColor: "var(--line-divider)",
      editorActiveTabBackground: "var(--surface-code)",
      editorActiveTabForeground: "var(--text-strong)",
      editorActiveTabBorderColor: "transparent",
      editorActiveTabIndicatorTopColor: "transparent",
      editorActiveTabIndicatorBottomColor: "transparent",
      terminalBackground: "var(--surface-code)",
      terminalTitlebarBackground: "var(--surface-code)",
      terminalTitlebarForeground: "var(--text-strong)",
      terminalTitlebarBorderBottomColor: "var(--line-divider)",
      terminalTitlebarDotsOpacity: "0",
      inlineButtonBackground: "var(--surface-code)",
      inlineButtonBackgroundIdleOpacity: "1",
      inlineButtonBackgroundHoverOrFocusOpacity: "1",
      inlineButtonBorder: "var(--line-outline)",
      inlineButtonBorderOpacity: "1",
      inlineButtonForeground: "var(--text-secondary)",
      tooltipSuccessBackground: "var(--action-bg)",
      tooltipSuccessForeground: "var(--action-text)",
    },
  },
};
