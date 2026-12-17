"""Real native rollback/promotion acceptance, called only by native-check.

Uses its already-running disposable service and synthetic history. Only the
systemctl calls are stand-ins; Mash, PostgreSQL, Qdrant and HTTP are real.
"""

import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

from .config import Config
from .operations import Failure, Operations
from .rollout import Gate, Rollout


def pair(binary: Path, target: Path, *, server: bool = True) -> None:
    target.mkdir(mode=0o700)
    for name in ("mash", "mash-server") if server else ("mash",):
        source = binary.with_name(name)
        destination = target / name
        shutil.copy2(source, destination)
        # Debug symbols can add gigabytes to a cold backup. Strip only these
        # independent fixture copies; never mutate the supplied build artifacts.
        strip = shutil.which("strip")
        if strip:
            subprocess.run([strip, "--strip-debug", str(destination)], check=True)


def server_script(
    real: Path, psql: Path, marker: Path, qdrant_marker: Path, *, verify: bool
) -> str:
    # This synthetic server receives only the fixture's generated credential,
    # through the ordinary native launch environment. It never prints it.
    return f"""#!/usr/bin/env python3
import os, subprocess, sys
from pathlib import Path
from urllib.parse import urlparse, unquote
real = {str(real)!r}
verify = {verify!r}
if not verify and any(flag in sys.argv for flag in ("--preflight-database", "--rehearse-database")):
    os.execv(real, [real, *sys.argv[1:]])
url = urlparse(os.environ["MASH_DATABASE_URL"])
environment = os.environ.copy()
environment.update(PGHOST=url.hostname, PGPORT=str(url.port), PGUSER=unquote(url.username), PGPASSWORD=unquote(url.password), PGDATABASE=url.path.lstrip("/"))
sql = "SELECT to_regclass('public.mash_rollout_probe') IS NULL" if verify else "CREATE TABLE IF NOT EXISTS public.mash_rollout_probe (marker int); INSERT INTO public.mash_rollout_probe VALUES (1)"
result = subprocess.run([{str(psql)!r}, "-X", "-At", "-v", "ON_ERROR_STOP=1", "-c", sql], env=environment, capture_output=True, check=True)
if verify:
    assert result.stdout.strip() == b"t", "candidate schema survived rollback"
    os.execv(real, [real, *sys.argv[1:]])
Path({str(marker)!r}).write_text("candidate changed PostgreSQL schema before failing")
Path({str(qdrant_marker)!r}).write_text("candidate-only file in search storage")
raise SystemExit(78)
"""


class ObservedRollout(Rollout):
    def admission(self, action: str) -> Gate:
        if action == "activate":
            refused = self.io.command(
                "ordinary-read-before-admission",
                [str(self.config.launch), "list-chats"],
                15,
                check=False,
            )
            if refused.returncode == 0:
                raise Failure("ordinary HTTP read was admitted before promotion")
            errors = sorted(self.io.job.glob("*-ordinary-read-before-admission.stderr"))
            # The public CLI maps HTTP 503 to this typed busy response rather
            # than preserving the server's deployment-maintenance wording.
            error = (
                json.loads(errors[-1].read_bytes()).get("error", {}) if errors else {}
            )
            if error.get("kind") != "shared-index" or error.get("message") != (
                "Mash service mutation capacity is busy; inspect `mash status` "
                "activity for the active node, phase and progress before retrying"
            ):
                raise Failure(
                    "ordinary read failed for a reason other than the deployment gate"
                )
            if super().admission("inspect").phase != "pending":
                raise Failure("ordinary read was not observed under pending admission")
            (self.io.job / "gate-observed").write_text("ordinary HTTP read was gated")
        return super().admission(action)


def check(binary: Path, work: Path, query: str, expected: str) -> None:
    root = work / "rollout-check"
    root.mkdir(mode=0o700)
    home = work / "home"
    service = home / ".mash/service"
    native = service / "native"
    psqls = list((native / "programs").glob("postgresql-*/bin/psql"))
    if len(psqls) != 1:
        raise Failure("native rollback fixture needs exactly one pinned PostgreSQL")
    fake = root / "bin"
    fake.mkdir()
    systemctl = fake / "systemctl"
    definition = root / "supervisor.service"
    definition.write_text("[Service]\nExecStart=/synthetic/mash\n")
    systemctl.write_text(
        "#!/usr/bin/env python3\nimport json,sys\n"
        f"with open({str(root / 'units.jsonl')!r}, 'a') as log: log.write(json.dumps(sys.argv[1:]) + '\\n')\n"
        f"if '--property=LoadState' in sys.argv: print('LoadState=loaded\\nTransient=no\\nFragmentPath={definition}')\n"
        "elif 'show' in sys.argv: print('KillSignal=2\\nKillMode=mixed\\nTimeoutStopUSec=infinity\\nSendSIGKILL=no')\n"
        "else: print('active')\n"
    )
    systemctl.chmod(0o755)
    environment = {
        "HOME": str(home),
        "PATH": f"{fake}:/usr/bin:/bin:/usr/sbin:/sbin",
        "MASH_SERVICE_SUPERVISOR": "none",
        "PYTHONDONTWRITEBYTECODE": "1",
        "PYTHONPATH": str(Path(__file__).resolve().parents[1]),
    }

    def call(name: str, arguments: list[str], *, expected_code: int = 0) -> bytes:
        with (
            (root / f"{name}.stdout").open("xb") as output,
            (root / f"{name}.stderr").open("xb") as error,
        ):
            result = subprocess.run(
                arguments,
                env=environment,
                stdout=output,
                stderr=error,
                timeout=1800,
                check=False,
            )
        if result.returncode != expected_code:
            raise Failure(f"real native rollout check failed at {name}; inspect {root}")
        return (root / f"{name}.stdout").read_bytes()

    revision = json.loads(call("identity", [str(binary), "--version-info"]))["build"]
    original = root / "original"
    pair(binary, original)
    launch = root / "mash"
    launch.symlink_to(original / "mash")
    before = json.loads(call("before", [str(launch), "list-chats"]))
    count = len(before["chats"])
    broken = root / "broken"
    pair(binary, broken, server=False)
    marker = root / "candidate-mutated-database"
    qdrant_marker = native / "data/qdrant/rollout-candidate-only"
    script = server_script(
        binary.with_name("mash-server"), psqls[0], marker, qdrant_marker, verify=False
    )
    (broken / "mash-server").write_text(script)
    (broken / "mash-server").chmod(0o755)

    def request(name: str, artifact: Path) -> tuple[Path, Path]:
        config = root / f"{name}.json"
        job = root / f"{name}-job"
        config.write_text(
            json.dumps(
                {
                    "service": str(service),
                    "launch": str(launch),
                    "releases": str(root / f"{name}-releases"),
                    "artifact_mash": str(artifact / "mash"),
                    "artifact_server": str(artifact / "mash-server"),
                    "revision": revision,
                    "watcher": "fixture-watch.service",
                    "dashboards": ["fixture-dash.service"],
                }
            )
        )
        return config, job

    config, job = request("failed", broken)
    began = time.monotonic()
    controller = Path(__file__).resolve().parents[1] / "native_rollout.py"
    call(
        "failed-rollout",
        [sys.executable, str(controller), str(config), str(job)],
        expected_code=1,
    )
    elapsed = time.monotonic() - began
    if (
        not marker.is_file()
        or json.loads((job / "state.json").read_bytes())["state"] != "rolled_back"
    ):
        raise Failure("real candidate did not mutate and roll back as intended")
    if qdrant_marker.exists() or launch.resolve() != original / "mash":
        raise Failure(
            "rollback did not restore search storage and the original pointer"
        )
    verify = root / "verify-server"
    verify.write_text(
        server_script(
            binary.with_name("mash-server"),
            psqls[0],
            marker,
            qdrant_marker,
            verify=True,
        )
    )
    verify.chmod(0o755)
    call(
        "verify-schema", [str(binary), "__service-preflight", str(service), str(verify)]
    )
    after = json.loads(call("after-rollback", [str(launch), "list-chats"]))
    if len(after["chats"]) != count or expected.encode() not in call(
        "search-after-rollback", [str(launch), "search", query]
    ):
        raise Failure("rollback changed the fixture history or search")

    config, job = request("promoted", original)
    call(
        "promoted-rollout",
        [sys.executable, "-m", "native.check", "observe", str(config), str(job)],
    )
    if (
        not (job / "gate-observed").is_file()
        or json.loads((job / "state.json").read_bytes())["state"] != "succeeded"
    ):
        raise Failure("real promotion did not enforce admission")
    if expected.encode() not in call(
        "search-after-promotion", [str(launch), "search", query]
    ):
        raise Failure("promoted service did not preserve search")
    print(
        json.dumps(
            {
                "rollback_seconds": round(elapsed, 3),
                "chats_preserved": count,
                "candidate_schema_removed": True,
                "http_admission_verified": True,
            }
        )
    )


def main() -> None:
    os.umask(0o077)
    if len(sys.argv) == 4 and sys.argv[1] == "observe":
        ObservedRollout(
            Config.read(Path(sys.argv[2])), Operations(Path(sys.argv[3]))
        ).run()
    elif len(sys.argv) == 5:
        check(
            Path(sys.argv[1]).resolve(),
            Path(sys.argv[2]).resolve(),
            sys.argv[3],
            sys.argv[4],
        )
    else:
        raise SystemExit("native check requires BINARY WORK QUERY EXPECTED_TITLE")


if __name__ == "__main__":
    main()
