"""Keep the shared agent guide short and its scoped guides discoverable."""

import re
import subprocess
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ROOT_MAX_LINES = 175
GUIDE_LINK = re.compile(r"\]\(([^\s()]+/AGENTS\.md)\)")


def main() -> int:
    root = (ROOT / "AGENTS.md").read_text(encoding="utf-8")
    problems = []
    line_count = len(root.splitlines())
    if line_count > ROOT_MAX_LINES:
        problems.append(f"AGENTS.md has {line_count} lines; keep it at or below {ROOT_MAX_LINES}")

    files = subprocess.check_output(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
        cwd=ROOT,
        text=True,
    )
    scoped = {
        name for name in files.split("\0")
        if name.endswith("/AGENTS.md") and (ROOT / name).is_file()
    }
    links = Counter(GUIDE_LINK.findall(root))
    for guide in sorted(scoped - links.keys()):
        problems.append(f"link {guide} from the root AGENTS.md map")
    for guide, count in sorted(links.items()):
        if guide not in scoped:
            problems.append(f"root AGENTS.md links to missing or untracked guide {guide}")
        elif count != 1:
            problems.append(f"root AGENTS.md must link {guide} once")
    if problems:
        print("\n".join(problems))
        return 1
    print(f"Root AGENTS.md has {line_count} lines and links all {len(scoped)} scoped guides.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
