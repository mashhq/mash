"""Validate the Compose boundary without starting containers or reading real secrets."""

import json
import os
import stat
import subprocess
import tarfile
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent
TEST_ENV = {
    "MASH_SERVER_IMAGE": "registry.example/mash-server:1.2.3",
    "MASH_INSIGHTS_IMAGE": "registry.example/mash-insights:1.2.3",
    "MASH_POSTGRES_IMAGE": "registry.example/mash-postgres:1.2.3",
    "MASH_POSTGRES_PASSWORD": "1" * 64,
    "MASH_ANALYTICS_POSTGRES_PASSWORD": "4" * 64,
    "MASH_QDRANT_KEY": "2" * 64,
    "MASH_NODE_TOKEN": "3" * 64,
    "MASH_BIND_ADDRESS": "127.0.0.1",
    "MASH_PORT": "8787",
}


# What `mash insights install` (or MASH_INSIGHTS=on for install.sh) adds to .env.
INSIGHTS_ON = {
    "MASH_INSIGHTS": "on",
    "COMPOSE_PROFILES": "insights",
    "MASH_INSIGHTS_URL": "http://insights:8790",
}


def compose_config(
    missing: str | None = None, *, build: bool = False, insights: bool = True
) -> subprocess.CompletedProcess[str]:
    environment = {
        key: value for key, value in os.environ.items() if key not in INSIGHTS_ON
    } | TEST_ENV
    if insights:
        environment |= INSIGHTS_ON
    if missing:
        environment.pop(missing)
    files = ["compose.yaml", "compose.build.yaml"] if build else ["compose.yaml"]
    with tempfile.NamedTemporaryFile() as env_file:
        return subprocess.run(
            [
                "docker",
                "compose",
                "--env-file",
                env_file.name,
                *(part for name in files for part in ("--file", str(ROOT / name))),
                "config",
                "--format",
                "json",
            ],
            env=environment,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )


class ComposeContract(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        result = compose_config()
        if result.returncode:
            raise RuntimeError(f"Compose configuration failed: {result.stderr}")
        cls.model = json.loads(result.stdout)
        cls.config = tomllib.loads((ROOT / "server.toml").read_text())

    def test_only_authenticated_mash_http_is_published(self) -> None:
        services = self.model["services"]
        self.assertEqual(set(services), {"postgres", "qdrant", "insights", "mash"})
        for name in ("postgres", "qdrant", "insights"):
            self.assertFalse(services[name].get("ports"))
            self.assertEqual(set(services[name]["networks"]), {"storage"})
        self.assertTrue(self.model["networks"]["storage"]["internal"])
        port = services["mash"]["ports"][0]
        self.assertEqual((port["host_ip"], port["target"]), ("127.0.0.1", 8787))
        health = " ".join(services["mash"]["healthcheck"]["test"])
        node = self.config["nodes"][0]
        self.assertIn(f"x-mash-group: {node['group_id']}", health)
        self.assertIn(f"x-mash-node: {node['node_id']}", health)
        self.assertIn("Authorization: Bearer", health)
        self.assertIn(node["token_env"], health)
        self.assertIn("/v1/freshness", health)

    def test_storage_and_resource_limits_cover_every_service(self) -> None:
        for service in self.model["services"].values():
            self.assertGreater(int(service["mem_limit"]), 0)
            self.assertLessEqual(int(service["mem_limit"]), 2 * 1024**3)
            self.assertEqual(float(service["cpus"]), 2)
            self.assertTrue(service["healthcheck"]["test"])
            self.assertTrue(any(v["type"] == "volume" for v in service["volumes"]))
            self.assertFalse(service.get("tmpfs"))
        # PostgreSQL's parallel queries need more shared memory than a
        # container's 64 MB default; see compose.yaml.
        self.assertEqual(
            int(self.model["services"]["postgres"]["shm_size"]), 512 * 1024**2
        )
        self.assertEqual(
            set(self.model["volumes"]), {"history", "search", "mash", "insights"}
        )

    def test_server_reads_the_models_directory_read_only(self) -> None:
        mash = self.model["services"]["mash"]
        self.assertEqual(mash["command"], ["--models-dir", "/models"])
        models = next(
            volume for volume in mash["volumes"] if volume["target"] == "/models"
        )
        self.assertTrue(models["read_only"])
        self.assertEqual(models["type"], "bind")

    def test_server_uses_configured_dependencies_and_explicit_tls_mode(self) -> None:
        services = self.model["services"]
        environment = services["mash"]["environment"]
        for field in (
            "database_url_env",
            "analytics_database_url_env",
            "qdrant_url_env",
            "qdrant_grpc_url_env",
            "qdrant_api_key_env",
        ):
            self.assertIn(self.config[field], environment)
        self.assertTrue(
            environment[self.config["database_url_env"]].endswith("?sslmode=disable")
        )
        reader_url = environment[self.config["analytics_database_url_env"]]
        self.assertEqual(
            reader_url,
            "postgresql://mash_analytics_reader:"
            + TEST_ENV["MASH_ANALYTICS_POSTGRES_PASSWORD"]
            + "@postgres:5432/mash?sslmode=disable",
        )
        self.assertEqual(
            services["postgres"]["environment"]["MASH_ANALYTICS_POSTGRES_PASSWORD"],
            TEST_ENV["MASH_ANALYTICS_POSTGRES_PASSWORD"],
        )
        bootstrap = next(
            volume
            for volume in services["postgres"]["volumes"]
            if volume["target"] == "/docker-entrypoint-initdb.d/mash-analytics.sh"
        )
        self.assertEqual(Path(bootstrap["source"]), ROOT / "postgres-init.sh")
        self.assertTrue(bootstrap["read_only"])
        # PostgreSQL is the stock image, pinned by digest, preloading only
        # two of its contrib modules: statement statistics and autoprewarm.
        pinned = (
            "postgres:19.0-alpine@sha256:"
            "5486f5ec5895b1865a92723024e364ed90d09f3def5380251a0523df50608baa"
        )
        text = (ROOT / "compose.yaml").read_text()
        self.assertIn(f"${{MASH_POSTGRES_IMAGE:-{pinned}}}", text)
        self.assertNotIn("timescaledb:", text)
        command = services["postgres"]["command"]
        preloads = [
            part for part in command if part.startswith("shared_preload_libraries=")
        ]
        self.assertEqual(
            preloads, ["shared_preload_libraries=pg_stat_statements,pg_prewarm"]
        )
        self.assertIn("pg_stat_statements.track=top", command)
        self.assertIn("pg_stat_statements.track_utility=off", command)
        self.assertFalse((ROOT / "postgres.Dockerfile").exists())
        self.assertEqual(services["qdrant"]["image"], "qdrant/qdrant:v1.20.0")
        self.assertEqual(
            self.config["views"]["build"]["representations"], "lexical-only"
        )
        # The server reaches its own Insights runtime by name, inside the
        # internal network, and starts without it.
        self.assertEqual(
            environment[self.config["insights_url_env"]], "http://insights:8790"
        )
        self.assertNotIn("insights", services["mash"]["depends_on"])
        self.assertEqual(services["mash"]["stop_signal"], "SIGINT")
        # The server starts with its dependencies and waits for them itself;
        # `up --wait` still returns only once every service is healthy.
        for dependency in services["mash"]["depends_on"].values():
            self.assertEqual(dependency["condition"], "service_started")
        # No check starts an interpreter: that cost most of the idle CPU.
        for service in services.values():
            self.assertNotIn("python", " ".join(service["healthcheck"]["test"]))

    def test_the_insights_runtime_runs_only_when_turned_on(self) -> None:
        self.assertEqual(self.model["services"]["insights"]["profiles"], ["insights"])
        result = compose_config(insights=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        model = json.loads(result.stdout)
        services = model["services"]
        self.assertEqual(set(services), {"postgres", "qdrant", "mash"})
        # An empty address: the server's entry point then configures none.
        self.assertEqual(
            services["mash"]["environment"][self.config["insights_url_env"]], ""
        )
        # Its saved reports keep their volume while it is off: nothing that
        # turns it off removes volumes.
        self.assertIn("  insights: {}", (ROOT / "compose.yaml").read_text())
        entrypoint = (ROOT / "entrypoint.sh").read_text()
        self.assertIn('if [ -n "${MASH_INSIGHTS_URL:-}" ]', entrypoint)
        self.assertIn("grep -v '^insights_url_env", entrypoint)

    def test_the_entry_point_configures_no_runtime_without_an_address(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "etc").mkdir()
            (root / "data").mkdir()
            (root / "bin").mkdir()
            (root / "etc/server.toml").write_text((ROOT / "server.toml").read_text())
            (root / "bin/mash-server").write_text("#!/bin/sh\nexit 0\n")
            (root / "bin/mash-server").chmod(0o755)
            script = (
                (ROOT / "entrypoint.sh")
                .read_text()
                .replace("/etc/mash", str(root / "etc"))
                .replace("/var/lib/mash", str(root / "data"))
            )
            for address, configured in (("", False), ("http://insights:8790", True)):
                subprocess.run(
                    ["sh", "-c", script],
                    env={
                        "PATH": f"{root / 'bin'}:/usr/bin:/bin",
                        "MASH_INSIGHTS_URL": address,
                    },
                    check=True,
                )
                written = tomllib.loads((root / "data/server.toml").read_text())
                self.assertEqual("insights_url_env" in written, configured)
                self.assertEqual(written["nodes"], self.config["nodes"])

    def test_release_images_are_named_and_nothing_is_built(self) -> None:
        services = self.model["services"]
        self.assertEqual(services["mash"]["image"], TEST_ENV["MASH_SERVER_IMAGE"])
        self.assertEqual(services["insights"]["image"], TEST_ENV["MASH_INSIGHTS_IMAGE"])
        self.assertEqual(services["postgres"]["image"], TEST_ENV["MASH_POSTGRES_IMAGE"])
        for service in services.values():
            self.assertNotIn("build", service)

    def test_a_source_checkout_builds_the_mash_images(self) -> None:
        result = compose_config(build=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        services = json.loads(result.stdout)["services"]
        self.assertEqual(
            {name for name, service in services.items() if "build" in service},
            {"mash", "insights"},
        )
        build = services["insights"]["build"]
        self.assertEqual(Path(build["dockerfile"]).name, "insights.Dockerfile")
        self.assertEqual(
            Path(build["additional_contexts"]["insights"]).resolve(),
            (ROOT / "../../insights").resolve(),
        )
        self.assertEqual(
            Path(
                services["mash"]["build"]["additional_contexts"]["mash-notices"]
            ).resolve(),
            (ROOT / "../../crates/mash-server/src/insights/analysis").resolve(),
        )

    def test_credentials_are_required(self) -> None:
        for name in (
            "MASH_SERVER_IMAGE",
            "MASH_INSIGHTS_IMAGE",
            "MASH_POSTGRES_PASSWORD",
            "MASH_ANALYTICS_POSTGRES_PASSWORD",
            "MASH_QDRANT_KEY",
            "MASH_NODE_TOKEN",
        ):
            result = compose_config(missing=name)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(name, result.stderr)


# A stand-in for Docker that answers what install.sh asks and records the rest.
FAKE_DOCKER = """#!/bin/sh
echo "$*" >> "$FAKE_DOCKER_LOG"
case "$*" in
    "compose version") echo "Docker Compose version v2.40.0" ;;
    "info --format {{.Architecture}}") echo x86_64 ;;
    "info --format {{.MemTotal}}") echo 17179869184 ;;
    info) ;;
    "compose up --detach --wait --wait-timeout 900 --remove-orphans") ;;
    "compose --profile insights rm --stop --force insights") ;;
    *) echo "unexpected docker $*" >&2; exit 64 ;;
esac
"""
SECRETS = (
    "MASH_POSTGRES_PASSWORD",
    "MASH_ANALYTICS_POSTGRES_PASSWORD",
    "MASH_QDRANT_KEY",
    "MASH_NODE_TOKEN",
)


class ServiceBundle(unittest.TestCase):
    """The bundle a release publishes installs and upgrades without this repository."""

    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.log = self.root / "docker.log"
        tools = self.root / "tools"
        tools.mkdir()
        (tools / "docker").write_text(FAKE_DOCKER)
        (tools / "docker").chmod(0o755)
        self.environment = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith("MASH_")
        } | {
            "PATH": f"{tools}:{os.environ['PATH']}",
            "FAKE_DOCKER_LOG": str(self.log),
        }

    def unpack(self, version: str) -> Path:
        subprocess.run(
            [
                "bash",
                str(ROOT / "../../tools/service-bundle.sh"),
                version,
                str(self.root),
            ],
            check=True,
            capture_output=True,
        )
        with tarfile.open(self.root / "mash-service.tar.gz") as archive:
            archive.extractall(self.root, filter="data")
        return self.root / "mash-service"

    def install(self, bundle: Path, *arguments: str) -> subprocess.CompletedProcess:
        return subprocess.run(
            ["bash", str(bundle / "install.sh"), *arguments],
            env=self.environment,
            capture_output=True,
            text=True,
            check=False,
        )

    def settings(self, bundle: Path) -> dict[str, str]:
        lines = (bundle / ".env").read_text().splitlines()
        return dict(
            line.split("=", 1) for line in lines if line and not line.startswith("#")
        )

    def test_bundle_holds_what_runs_the_service_and_nothing_to_build(self) -> None:
        bundle = self.unpack("1.2.3")
        self.assertEqual(
            {path.name for path in bundle.iterdir()},
            {
                "compose.yaml",
                "server.toml",
                "postgres-init.sh",
                "install.sh",
                "README.md",
                "VERSION",
                "THIRD_PARTY_NOTICES.txt",
            },
        )
        self.assertEqual((bundle / "VERSION").read_text(), "1.2.3\n")
        self.assertEqual(
            (bundle / "THIRD_PARTY_NOTICES.txt").read_bytes(),
            (
                ROOT
                / "../../crates/mash-server/src/insights/analysis"
                / "THIRD_PARTY_NOTICES.txt"
            ).read_bytes(),
        )
        self.assertNotIn("build:", (bundle / "compose.yaml").read_text())

    def test_first_install_writes_private_credentials_and_starts(self) -> None:
        bundle = self.unpack("1.2.3")
        result = self.install(bundle)
        self.assertEqual(result.returncode, 0, result.stderr)
        settings = self.settings(bundle)
        self.assertEqual(
            settings["MASH_SERVER_IMAGE"], "ghcr.io/mashhq/mash-server:1.2.3"
        )
        self.assertEqual(
            settings["MASH_INSIGHTS_IMAGE"], "ghcr.io/mashhq/mash-insights:1.2.3"
        )
        self.assertNotIn("MASH_POSTGRES_IMAGE", settings)
        self.assertNotIn("new PostgreSQL database", result.stdout)
        # A new service runs without the Insights runtime until turned on.
        self.assertEqual(settings["MASH_INSIGHTS"], "off")
        self.assertNotIn("COMPOSE_PROFILES", settings)
        self.assertNotIn("MASH_INSIGHTS_URL", settings)
        self.assertIn("MASH_INSIGHTS=on", result.stdout)
        secrets = [settings[name] for name in SECRETS]
        self.assertEqual(len(set(secrets)), 4)
        for secret in secrets:
            self.assertRegex(secret, r"^[0-9a-f]{64}$")
            self.assertNotIn(secret, result.stdout + result.stderr)
        self.assertEqual(stat.S_IMODE((bundle / ".env").stat().st_mode), 0o600)
        # The models directory the server mounts exists, empty.
        self.assertTrue((bundle / "models").is_dir())
        self.assertIn("http://127.0.0.1:8787", result.stdout)
        self.assertIn("mash init", result.stdout)
        calls = self.log.read_text().splitlines()
        self.assertEqual(
            calls[-1],
            "compose up --detach --wait --wait-timeout 900 --remove-orphans",
        )
        # The file install.sh wrote is all the Compose file needs.
        checked = subprocess.run(
            ["docker", "compose", "--project-directory", str(bundle), "config", "-q"],
            env={k: v for k, v in os.environ.items() if not k.startswith("MASH_")},
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(checked.returncode, 0, checked.stderr)

    def test_upgrade_moves_the_images_and_keeps_credentials_and_address(self) -> None:
        bundle = self.unpack("1.2.3")
        self.assertEqual(self.install(bundle).returncode, 0)
        before = self.settings(bundle)
        with (bundle / ".env").open("a") as env:
            env.write("MASH_BIND_ADDRESS=100.64.0.7\nMASH_PORT=9000\n")
        self.unpack("1.3.0")
        result = self.install(bundle)
        self.assertEqual(result.returncode, 0, result.stderr)
        after = self.settings(bundle)
        self.assertEqual(after["MASH_SERVER_IMAGE"], "ghcr.io/mashhq/mash-server:1.3.0")
        self.assertNotIn("MASH_POSTGRES_IMAGE", after)
        self.assertNotIn("new PostgreSQL database", result.stdout)
        for name in SECRETS:
            self.assertEqual(after[name], before[name])
        self.assertEqual(
            (after["MASH_BIND_ADDRESS"], after["MASH_PORT"]), ("100.64.0.7", "9000")
        )
        self.assertIn("now running 1.3.0 at http://100.64.0.7:9000", result.stdout)

    def test_the_annotation_key_is_kept_and_a_changed_server_toml_restarts_the_server(
        self,
    ) -> None:
        bundle = self.unpack("1.2.3")
        self.assertEqual(self.install(bundle).returncode, 0)
        first = self.settings(bundle)
        self.assertNotIn("MASH_ANNOTATION_KEY", first)
        self.assertRegex(first["MASH_SERVER_REVISION"], r"^[0-9a-f]{16}$")
        # The operator names the service and keeps its key in .env.
        with (bundle / "server.toml").open("a") as server:
            server.write(
                "\n[annotation]\nbase_url = 'https://models.example.com/v1'\n"
                "token_env = 'MASH_ANNOTATION_KEY'\nmodel = 'example/model'\n"
                "[annotation.groups.personal]\n"
            )
        with (bundle / ".env").open("a") as env:
            env.write("MASH_ANNOTATION_KEY=fixture-annotation-key\n")
        result = self.install(bundle)
        self.assertEqual(result.returncode, 0, result.stderr)
        after = self.settings(bundle)
        self.assertEqual(after["MASH_ANNOTATION_KEY"], "fixture-annotation-key")
        self.assertNotEqual(
            after["MASH_SERVER_REVISION"], first["MASH_SERVER_REVISION"]
        )
        self.assertNotIn("fixture-annotation-key", result.stdout + result.stderr)
        # The server's container is given both, from .env alone.
        checked = subprocess.run(
            [
                "docker",
                "compose",
                "--project-directory",
                str(bundle),
                "config",
                "--format",
                "json",
            ],
            env={k: v for k, v in os.environ.items() if not k.startswith("MASH_")},
            capture_output=True,
            text=True,
            check=True,
        )
        environment = json.loads(checked.stdout)["services"]["mash"]["environment"]
        self.assertEqual(environment["MASH_ANNOTATION_KEY"], "fixture-annotation-key")
        self.assertEqual(
            environment["MASH_SERVER_REVISION"], after["MASH_SERVER_REVISION"]
        )

    def test_the_insights_runtime_is_turned_on_and_off_and_kept_on_upgrade(
        self,
    ) -> None:
        bundle = self.unpack("1.2.3")
        self.assertEqual(self.install(bundle).returncode, 0)
        # Turned on from .env, and kept by the next run.
        with (bundle / ".env").open("a") as env:
            env.write("MASH_INSIGHTS=on\n")
        for _ in range(2):
            result = self.install(bundle)
            self.assertEqual(result.returncode, 0, result.stderr)
            settings = self.settings(bundle)
            self.assertEqual(
                {name: settings.get(name) for name in INSIGHTS_ON}, INSIGHTS_ON
            )
        calls = self.log.read_text().splitlines()
        self.assertEqual(
            calls[-1], "compose up --detach --wait --wait-timeout 900 --remove-orphans"
        )
        self.assertNotIn("rm --stop", calls[-2])
        # Turned off from the environment: its container goes first.
        self.environment["MASH_INSIGHTS"] = "off"
        result = self.install(bundle)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.settings(bundle)["MASH_INSIGHTS"], "off")
        self.assertNotIn("COMPOSE_PROFILES", self.settings(bundle))
        calls = self.log.read_text().splitlines()
        self.assertEqual(
            calls[-2:],
            [
                "compose --profile insights rm --stop --force insights",
                "compose up --detach --wait --wait-timeout 900 --remove-orphans",
            ],
        )
        self.environment["MASH_INSIGHTS"] = "maybe"
        self.assertNotEqual(self.install(bundle).returncode, 0)
        # Settings from a release that always ran it, and made no choice.
        del self.environment["MASH_INSIGHTS"]
        lines = (bundle / ".env").read_text().splitlines()
        (bundle / ".env").write_text(
            "".join(
                f"{line}\n" for line in lines if not line.startswith("MASH_INSIGHTS")
            )
        )
        self.unpack("1.3.0")
        result = self.install(bundle)
        self.assertEqual(result.returncode, 0, result.stderr)
        settings = self.settings(bundle)
        self.assertEqual(
            {name: settings.get(name) for name in INSIGHTS_ON}, INSIGHTS_ON
        )

    def test_upgrade_from_a_timescaledb_release_starts_a_new_database_and_says_so(
        self,
    ) -> None:
        bundle = self.unpack("1.2.3")
        self.assertEqual(self.install(bundle).returncode, 0)
        with (bundle / ".env").open("a") as env:
            env.write("MASH_POSTGRES_IMAGE=ghcr.io/mashhq/mash-postgres:0.4.2\n")
        (bundle / "timescaledb-init.sql").write_text("-- old\n")
        before = self.settings(bundle)
        result = self.install(bundle)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("new PostgreSQL database, which starts empty", result.stdout)
        self.assertIn("upgrades/#upgrade-from-mash-04", result.stdout)
        after = self.settings(bundle)
        self.assertNotIn("MASH_POSTGRES_IMAGE", after)
        for name in SECRETS:
            self.assertEqual(after[name], before[name])
        self.assertFalse((bundle / "timescaledb-init.sql").exists())
        # Said once: the settings no longer name the earlier database.
        self.assertNotIn("new PostgreSQL database", self.install(bundle).stdout)
        # The earlier release's volumes are not this release's.
        text = (bundle / "compose.yaml").read_text()
        self.assertNotIn("- postgres:/var/lib/postgresql/data", text)
        self.assertNotIn("- qdrant:/qdrant/storage", text)

    def test_check_changes_nothing_and_a_missing_docker_says_what_to_install(
        self,
    ) -> None:
        bundle = self.unpack("1.2.3")
        result = self.install(bundle, "--check")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((bundle / ".env").exists())
        self.assertNotIn("compose up", self.log.read_text())
        self.environment["PATH"] = "/usr/bin:/bin"
        without = subprocess.run(
            ["/bin/bash", str(bundle / "install.sh")],
            env=self.environment | {"PATH": str(self.root / "empty")},
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertNotEqual(without.returncode, 0)
        self.assertFalse((bundle / ".env").exists())


if __name__ == "__main__":
    unittest.main()
