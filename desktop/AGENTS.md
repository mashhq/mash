# Mash Desktop

Read the root guide first and keep dashboard behavior in the [dashboard frontend](../dashboard/AGENTS.md) and [dashboard server](../crates/mash-dash/AGENTS.md).

The desktop app (`desktop/`, Tauri 3 with CEF) is a window onto `mash dash`: it bundles
the `mash` binary, runs the dashboard on loopback and loads it like a browser
would. Keep it that thin. Never give it pages, API routes or behaviour of its
own; change the dashboard instead. It adds only engine start and stop,
`mash://` links (the dashboard's route behind the scheme), one window, a menu
bar icon and shortcut that show the dashboard's `#/quick` search panel,
sending other addresses to the browser, and updating itself: a stable and a
main channel, verified against a key built into the app, with the `mash`
command, the services and the agents' connections kept on the app's own
`mash` where the app can be found again (macOS). What else is installed is
judged by `mash doctor`, never by the app. See `docs/internal/desktop-app.md`.
