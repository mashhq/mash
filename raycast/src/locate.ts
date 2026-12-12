/**
 * Finding Mash: where the `mash` program and the desktop app are installed,
 * and the environment every `mash` the extension runs gets.
 */
import { join } from "node:path";

/**
 * Where the Mash desktop app can be installed: the Applications folder for
 * everyone, or the one in the reader's home folder. The app is what opens
 * mash:// links.
 */
export function appLocations(home: string): string[] {
  return ["/Applications/Mash.app", join(home, "Applications/Mash.app")];
}

/** Whether the Mash desktop app is installed. */
export function hasDesktopApp(home: string, exists: (path: string) => boolean): boolean {
  return appLocations(home).some(exists);
}

/**
 * Where Mash's install methods put `mash`, in the order to try. Raycast starts
 * commands with a short PATH, so the usual places are named outright.
 */
export function installLocations(home: string): string[] {
  return [
    join(home, ".local/bin/mash"), // the install script
    "/opt/homebrew/bin/mash", // Homebrew on Apple silicon
    "/usr/local/bin/mash", // Homebrew on Intel, and manual installs
    join(home, ".cargo/bin/mash"), // cargo-binstall
    join(home, ".local/share/mise/shims/mash"), // mise
    // the engine inside the desktop app
    ...appLocations(home).map((app) => join(app, "Contents/MacOS/mash")),
  ];
}

/**
 * The `mash` to run: the file the reader chose, else the first installed.
 * Raycast's file picker gives a full path, or nothing when no file is chosen;
 * a path kept from when the preference was typed may still start with `~`.
 */
export function findMash(
  configured: string | undefined,
  home: string,
  exists: (path: string) => boolean,
): string | undefined {
  const chosen = configured?.trim();
  if (!chosen) return installLocations(home).find(exists);
  const path = chosen === "~" || chosen.startsWith("~/") ? join(home, chosen.slice(1)) : chosen;
  return exists(path) ? path : undefined;
}

/**
 * The environment every `mash` the extension runs gets: Mash names the caller
 * of each command in its usage log from `MASH_CLIENT`, so Raycast's searches
 * and reads are told apart from ones typed in a terminal.
 */
export function mashEnvironment(base: NodeJS.ProcessEnv = process.env): NodeJS.ProcessEnv {
  return { ...base, MASH_CLIENT: "raycast" };
}
