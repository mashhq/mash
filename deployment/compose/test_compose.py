"""Validate the Compose boundary without starting containers or reading real secrets."""

import json
import os
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent
TEST_ENV = {
    "MASH_POSTGRES_PASSWORD": "1" * 64,
    "MASH_ANALYTICS_POSTGRES_PASSWORD": "4" * 64,
    "MASH_QDRANT_KEY": "2" * 64,
    "MASH_NODE_TOKEN": "3" * 64,
    "MASH_BIND_ADDRESS": "127.0.0.1",
    "MASH_PORT": "8787",
}


def compose_config(missing: str | None = None) -> subprocess.CompletedProcess[str]:
    environment = os.environ | TEST_ENV
    if missing:
        environment.pop(missing)
    with tempfile.NamedTemporaryFile() as env_file:
        return subprocess.run(
            [
                "docker",
                "compose",
                "--env-file",
                env_file.name,
                "--file",
                str(ROOT / "compose.yaml"),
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
        self.assertEqual(
            set(self.model["volumes"]), {"postgres", "qdrant", "mash", "insights"}
        )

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
        self.assertEqual(
            services["postgres"]["image"],
            "timescale/timescaledb:2.32.2-pg17@sha256:"
            "844aeb5302947ea03687b2d36e385632095b1aaf5c13ecea5380b25856ea33bc",
        )
        self.assertEqual(
            services["postgres"]["environment"]["TIMESCALEDB_TELEMETRY"], "off"
        )
        self.assertEqual(services["postgres"]["environment"]["NO_TS_TUNE"], "true")
        extension = next(
            volume
            for volume in services["postgres"]["volumes"]
            if volume["target"] == "/etc/mash/timescaledb-init.sql"
        )
        self.assertEqual(Path(extension["source"]), ROOT / "timescaledb-init.sql")
        self.assertTrue(extension["read_only"])
        self.assertEqual(services["qdrant"]["image"], "qdrant/qdrant:v1.20.0")
        self.assertEqual(
            self.config["views"]["build"]["representations"], "lexical-only"
        )
        # The server reaches its own Insights runtime by name, inside the
        # internal network, and waits for it like its other dependencies.
        self.assertEqual(
            environment[self.config["insights_url_env"]], "http://insights:8790"
        )
        self.assertIn("insights", services["mash"]["depends_on"])
        build = services["insights"]["build"]
        self.assertEqual(Path(build["dockerfile"]).name, "insights.Dockerfile")
        self.assertEqual(
            Path(build["additional_contexts"]["insights"]).resolve(),
            (ROOT / "../../insights").resolve(),
        )
        self.assertEqual(services["mash"]["stop_signal"], "SIGINT")
        for dependency in services["mash"]["depends_on"].values():
            self.assertEqual(dependency["condition"], "service_healthy")

    def test_credentials_are_required(self) -> None:
        for name in (
            "MASH_POSTGRES_PASSWORD",
            "MASH_ANALYTICS_POSTGRES_PASSWORD",
            "MASH_QDRANT_KEY",
            "MASH_NODE_TOKEN",
        ):
            result = compose_config(missing=name)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(name, result.stderr)


if __name__ == "__main__":
    unittest.main()
