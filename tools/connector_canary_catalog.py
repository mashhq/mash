"""Release channels for the first-party writers behind Mash's bundled readers."""

import re
from dataclasses import dataclass
from urllib.parse import quote

VERSION = re.compile(r"[0-9][A-Za-z0-9.,_+-]{0,95}\Z")
ANTIGRAVITY_CLI_FEED = (
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app"
    "/manifests/linux_amd64.json"
)


@dataclass(frozen=True)
class Channel:
    reader: str
    feed: str
    package: str | None = None
    credential: str | None = None
    records_tools: bool = True
    version_list: bool = False


def npm(reader: str, package: str, credential: str | None = None) -> Channel:
    feed = f"https://registry.npmjs.org/{quote(package, safe='@')}/latest"
    return Channel(reader, feed, package, credential)


def cask(reader: str, token: str, *, records_tools: bool = True) -> Channel:
    return Channel(
        reader,
        f"https://formulae.brew.sh/api/cask/{token}.json",
        records_tools=records_tools,
    )


CHANNELS = {
    "codex": npm("codex", "@openai/codex", "OPENAI_API_KEY"),
    "claude-code": npm("claude-code", "@anthropic-ai/claude-code", "ANTHROPIC_API_KEY"),
    "opencode-v1": npm("opencode", "opencode-ai", "OPENAI_API_KEY"),
    "opencode": npm("opencode", "@opencode/cli", "OPENAI_API_KEY"),
    "copilot": npm("copilot", "@github/copilot", "COPILOT_GITHUB_TOKEN"),
    "copilot-vscode": Channel(
        "copilot",
        "https://update.code.visualstudio.com/api/releases/stable",
        version_list=True,
    ),
    "cursor-agent": Channel(
        "cursor",
        "https://formulae.brew.sh/api/cask/cursor-cli.json",
        credential="CURSOR_API_KEY",
    ),
    "cursor-ide": Channel(
        "cursor",
        "https://www.cursor.com/api/download?platform=linux-x64&releaseTrack=stable",
    ),
    "antigravity": cask("antigravity", "antigravity", records_tools=False),
    "antigravity-ide": cask("antigravity", "antigravity-ide", records_tools=False),
    "antigravity-cli": Channel("antigravity", ANTIGRAVITY_CLI_FEED),
    # Grok Build publishes its current version as a bare version document,
    # not a JSON publication; its captures are manual (account sign-in).
    "grok-build": Channel("grok", "https://x.ai/cli/unified/latest"),
}
