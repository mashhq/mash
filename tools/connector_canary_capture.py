"""Generate two turns in a disposable profile with an exact upstream CLI build."""

from __future__ import annotations

import hashlib
import json  # Third-party agent configuration is JSON. Keep this probe dependency-free.
import os
import re
import shutil
import subprocess
import tarfile
from collections.abc import Callable
from contextlib import nullcontext
from pathlib import Path
from urllib.request import Request, urlopen

from connector_canary_catalog import ANTIGRAVITY_CLI_FEED, Channel
from connector_canary_model import FIXTURE_CHANNELS, configure, fixture_model
from connector_canary_read import FIRST, SECOND, VALUE


class CaptureUnavailable(Exception):
    """The upstream binary did not produce the expected native test session."""


def uses_fixture_model(name: str, channel: Channel) -> bool:
    return name in FIXTURE_CHANNELS and not os.environ.get(channel.credential or "")


def isolated_environment(home: Path) -> dict[str, str]:
    # Do not inherit auth, model config, git identities, or user agent hooks.
    env = {
        name: os.environ[name]
        for name in ("PATH", "LANG", "SSL_CERT_FILE")
        if name in os.environ
    }
    for name in ("home", "config", "cache", "data", "state"):
        (home / name).mkdir()
    env.update(
        HOME=str(home / "home"),
        XDG_CONFIG_HOME=str(home / "config"),
        XDG_CACHE_HOME=str(home / "cache"),
        XDG_DATA_HOME=str(home / "data"),
        XDG_STATE_HOME=str(home / "state"),
        CODEX_HOME=str(home / "home" / ".codex"),
        CLAUDE_CONFIG_DIR=str(home / "home" / ".claude"),
        COPILOT_HOME=str(home / "home" / ".copilot"),
        CURSOR_CONFIG_DIR=str(home / "config" / "cursor"),
        CI="1",
        DISABLE_AUTOUPDATER="1",
        OPENCODE_DISABLE_AUTOUPDATE="true",
        OPENCODE_DISABLE_SHARE="true",
    )
    return env


def run(
    argv: list[str],
    work: Path,
    env: dict[str, str],
    label: str,
    *,
    timeout: int = 150,
) -> str:
    try:
        result = subprocess.run(
            argv,
            cwd=work,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            errors="replace",
            timeout=timeout,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise CaptureUnavailable(
            f"{label} could not complete within its runtime budget"
        ) from error
    if result.returncode:
        raise CaptureUnavailable(f"{label} exited with status {result.returncode}")
    return result.stdout


def install(
    name: str, channel: Channel, version: str, base: Path, env: dict[str, str]
) -> Path:
    if channel.package:
        if shutil.which("npm") is None:
            raise CaptureUnavailable(
                "npm is required to install the pinned agent publication"
            )
        # A package install or postinstall has no provider credential.
        run(
            [
                "npm",
                "install",
                "--no-audit",
                "--no-fund",
                "--prefix",
                str(base),
                f"{channel.package}@{version}",
            ],
            base,
            env,
            "Pinned npm install",
            timeout=180,
        )
        command = "opencode" if name.startswith("opencode") else name
        if name == "claude-code":
            command = "claude"
        return base / "node_modules" / ".bin" / command
    if name == "antigravity-cli":
        return install_antigravity(version, base)
    if name == "copilot-vscode":
        return install_vscode(version, base)
    if name != "cursor-agent":
        raise CaptureUnavailable(
            "This desktop writer needs a capture from an authenticated disposable profile"
        )
    # Cursor publishes immutable CLI archives at this versioned path. Keep
    # extraction inside a scratch directory with no provider credentials.
    url = (
        f"https://downloads.cursor.com/lab/{version}/linux/x64/agent-cli-package.tar.gz"
    )
    archive = base / "cursor-agent.tar.gz"
    try:
        download_archive(url, archive)
        with tarfile.open(archive, "r:gz") as source:
            source.extractall(base, filter="data")
    except (OSError, tarfile.TarError) as error:
        raise CaptureUnavailable(
            "Pinned Cursor CLI archive could not be installed"
        ) from error
    candidates = [path for path in base.rglob("cursor-agent") if path.is_file()]
    if len(candidates) != 1:
        raise CaptureUnavailable(
            "Pinned Cursor archive does not contain a unique cursor-agent"
        )
    return candidates[0]


def download_archive(
    url: str, archive: Path, *, max_bytes: int = 256 * 1024**2
) -> None:
    request = Request(url, headers={"User-Agent": "mash-connector-canary"})
    with urlopen(request, timeout=30) as response, archive.open("wb") as file:
        remaining = max_bytes
        while chunk := response.read(64 * 1024):
            remaining -= len(chunk)
            if remaining < 0:
                raise CaptureUnavailable("Pinned CLI archive exceeds its size bound")
            file.write(chunk)


def install_antigravity(version: str, base: Path) -> Path:
    archive = base / "antigravity-cli.tar.gz"
    try:
        with urlopen(ANTIGRAVITY_CLI_FEED, timeout=15) as response:
            manifest = json.loads(response.read(16 * 1024))
        if manifest["version"] != version:
            raise CaptureUnavailable(
                "Antigravity CLI manifest moved to a different release"
            )
        url = manifest["url"]
        prefix = "https://storage.googleapis.com/antigravity-public/antigravity-cli/"
        allowed = (
            rf"{re.escape(prefix + version)}-[0-9]+/linux-x64/cli_linux_x64\.tar\.gz"
        )
        checksum = manifest["sha512"]
        if not re.fullmatch(allowed, url) or not re.fullmatch(
            r"[a-f0-9]{128}", checksum
        ):
            raise CaptureUnavailable(
                "Antigravity CLI manifest contains an invalid archive reference"
            )
        download_archive(url, archive)
        with archive.open("rb") as file:
            if hashlib.file_digest(file, "sha512").hexdigest() != checksum:
                raise CaptureUnavailable(
                    "Antigravity CLI archive checksum did not match"
                )
        with tarfile.open(archive, "r:gz") as source:
            binary = source.getmember("antigravity")
            if not binary.isfile() or not 0 < binary.size <= 512 * 1024 * 1024:
                raise CaptureUnavailable(
                    "Antigravity CLI archive has an invalid binary"
                )
            source.extract(binary, base, filter="data")
    except (OSError, ValueError, TypeError, KeyError, tarfile.TarError) as error:
        raise CaptureUnavailable(
            "Pinned Antigravity CLI archive could not be installed"
        ) from error
    return base / "antigravity"


def install_vscode(version: str, base: Path) -> Path:
    feed = "https://update.code.visualstudio.com/api/update/linux-x64/stable/latest"
    archive = base / "vscode.tar.gz"
    try:
        with urlopen(feed, timeout=15) as response:
            manifest = json.loads(response.read(16 * 1024))
        if manifest["productVersion"] != version:
            raise CaptureUnavailable("VS Code manifest moved to a different release")
        prefix = "https://vscode.download.prss.microsoft.com/dbazure/download/stable/"
        allowed = rf"{re.escape(prefix)}[a-f0-9]{{40}}/code-stable-x64-[0-9]+\.tar\.gz"
        url, checksum = manifest["url"], manifest["sha256hash"]
        if not re.fullmatch(allowed, url) or not re.fullmatch(
            r"[a-f0-9]{64}", checksum
        ):
            raise CaptureUnavailable(
                "VS Code manifest contains an invalid archive reference"
            )
        download_archive(url, archive, max_bytes=512 * 1024**2)
        with archive.open("rb") as file:
            if hashlib.file_digest(file, "sha256").hexdigest() != checksum:
                raise CaptureUnavailable("VS Code archive checksum did not match")
        with tarfile.open(archive, "r:gz") as source:
            members = source.getmembers()
            if sum(member.size for member in members) > 1536 * 1024**2:
                raise CaptureUnavailable(
                    "VS Code archive exceeds its extracted size bound"
                )
            source.extractall(base, members=members, filter="data")
    except (OSError, ValueError, TypeError, KeyError, tarfile.TarError) as error:
        raise CaptureUnavailable(
            "Pinned VS Code archive could not be installed"
        ) from error
    return base / "VSCode-linux-x64" / "bin" / "code"


def capture_vscode(
    binary: Path,
    work: Path,
    env: dict[str, str],
    observe_first: Callable[[list[Path]], None],
) -> list[Path]:
    if shutil.which("dbus-run-session") is None:
        raise CaptureUnavailable("VS Code capture requires dbus-run-session")
    base = work.parent
    profile = base / "vscode"
    extension = Path(__file__).parent / "fixtures" / "vscode-canary"
    user = profile / "User"
    user.mkdir(parents=True)
    (user / "settings.json").write_text(
        json.dumps(
            {
                "chat.agent.enabled": False,
                "extensions.autoUpdate": False,
                "security.workspace.trust.enabled": False,
                "telemetry.telemetryLevel": "off",
                "update.mode": "none",
                "workbench.startupEditor": "none",
            }
        ),
        encoding="utf-8",
    )
    env["MASH_CANARY_VSCODE_ROOT"] = str(base)
    command = [
        "dbus-run-session",
        "--",
        "timeout",
        "--kill-after=5s",
        "55s",
        str(binary.parents[1] / "code"),
        "--ozone-platform=headless",
        "--no-sandbox",
        "--disable-gpu",
        "--user-data-dir",
        str(profile),
        "--extensions-dir",
        str(base / "extensions"),
        "--extensionDevelopmentPath",
        str(extension.resolve()),
        str(work),
    ]
    result = base / "vscode-result"

    def launch(label: str) -> None:
        result.unlink(missing_ok=True)
        run(command, work, env, label, timeout=65)
        if not result.is_file() or result.read_text(encoding="utf-8").strip() != VALUE:
            raise CaptureUnavailable(f"{label} did not finish its synthetic chat turn")

    launch("Initial VS Code launch")
    observe_first([user])
    sessions = [
        file.stem
        for file in user.glob("workspaceStorage/*/chatSessions/*")
        if file.suffix in {".jsonl", ".json"} and file.is_file()
    ]
    if len(set(sessions)) != 1:
        raise CaptureUnavailable(
            "VS Code fixture could not locate its chat for reopening"
        )
    env["MASH_CANARY_VSCODE_SESSION"] = sessions[0]
    launch("Resumed VS Code launch")
    return [user]


def commands(name: str, binary: Path) -> tuple[list[str], list[str]]:
    start = [str(binary)]
    if name == "codex":
        return (
            [
                *start,
                "exec",
                "--sandbox",
                "read-only",
                "--skip-git-repo-check",
                "--json",
            ],
            [*start, "exec", "resume", "--last", "--skip-git-repo-check", "--json"],
        )
    if name == "claude-code":
        start += [
            "--bare",
            "--allowedTools",
            "Read",
            "--tools",
            "Read",
            "--permission-mode",
            "dontAsk",
            "--max-turns",
            "4",
            "--max-budget-usd",
            "0.15",
        ]
        return [*start, "-p"], [*start, "--continue", "-p"]
    if name == "copilot":
        start += [
            "--no-auto-update",
            "--no-custom-instructions",
            "--no-ask-user",
            "--allow-tool=view",
        ]
        return [*start, "-p"], [*start, "--continue", "-p"]
    if name == "cursor-agent":
        # Cursor requires explicit trust for the disposable workspace in print mode.
        start += ["--trust", "--output-format", "text", "--mode", "ask"]
        return [*start, "-p"], [*start, "--continue", "-p"]
    if name == "antigravity-cli":
        start += ["--no-server", "--mode", "plan", "--model", "gemini-3.6-flash-low"]
        return [*start, "-p"], [*start, "--continue", "-p"]
    start += ["run", "--model", "openai/gpt-5.4-mini", "--format", "json"]
    return start, [*start, "--continue"]


def reports_version(output: str, version: str) -> bool:
    # Copilot ends its version line with a sentence-ending period.
    pattern = rf"(?<![\w.+-])v?{re.escape(version)}(?![\w+-]|\.[\w.])"
    return re.search(pattern, output) is not None


def capture(
    name: str,
    channel: Channel,
    version: str,
    base: Path,
    observe_first: Callable[[list[Path]], None],
) -> list[Path]:
    use_fixture = uses_fixture_model(name, channel)
    if not use_fixture and (
        channel.credential is None or not os.environ.get(channel.credential)
    ):
        requirement = channel.credential or "an external synthetic desktop capture"
        raise CaptureUnavailable(f"Capture requires {requirement}")
    work = base / "project"
    profile = base / "profile"
    work.mkdir()
    profile.mkdir()
    env = isolated_environment(profile)
    binary = install(name, channel, version, base, env)
    found = run([str(binary), "--version"], work, env, "Agent version check").strip()
    if not reports_version(found, version):
        raise CaptureUnavailable("Installed agent did not report the requested version")
    (work / "canary.txt").write_text(VALUE + "\n", encoding="utf-8")
    if name == "copilot-vscode":
        return capture_vscode(binary, work, env, observe_first)
    if name.startswith("opencode") and not use_fixture:
        (work / "opencode.json").write_text(
            json.dumps(
                {"permission": {"*": "deny", "read": "allow"}, "share": "disabled"}
            ),
            encoding="utf-8",
        )
    if channel.credential and not use_fixture:
        env[channel.credential] = os.environ[channel.credential]
    roots_by_reader = {
        "codex": Path(env["CODEX_HOME"]) / "sessions",
        "claude-code": Path(env["CLAUDE_CONFIG_DIR"]) / "projects",
        "copilot": Path(env["COPILOT_HOME"]) / "session-state",
        "cursor": Path(env["CURSOR_CONFIG_DIR"]) / "chats",
        "opencode": Path(env["XDG_DATA_HOME"]) / "opencode",
        "antigravity": Path(env["HOME"])
        / ".gemini"
        / "antigravity-cli"
        / "conversations",
    }
    roots = [roots_by_reader[channel.reader]]
    start, resume = commands(name, binary)
    first = (
        f"{FIRST}. Use your read-only tool to read canary.txt in the current directory. "
        "Reply with the exact contents of that file. Do not edit any file or use the network."
    )
    second = f"{SECOND}. Reply again with the exact value you read from canary.txt."
    with fixture_model(work / "canary.txt") if use_fixture else nullcontext() as model:
        if model is not None:
            configure(name, work, env, model.endpoint)
        if VALUE not in run([*start, first], work, env, "Initial prompt"):
            raise CaptureUnavailable(
                "Initial agent reply omitted the synthetic file value"
            )
        if model is not None and not model.read_confirmed:
            raise CaptureUnavailable(
                "The fixture model did not receive the file read result"
            )
        observe_first(roots)
        if VALUE not in run([*resume, second], work, env, "Resume prompt"):
            raise CaptureUnavailable(
                "Resumed agent reply omitted the synthetic file value"
            )
    return roots
