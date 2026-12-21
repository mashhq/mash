"""Regression tests for the generated workspace map and review suggestions."""

import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from check_architecture import (
    ACTIVITY,
    APP_QUESTIONS,
    DASH_ASSISTANT,
    INSIGHTS,
    MASHY,
    MCP_ASSISTANT,
    PROTOCOL_CLIENT,
    ROOT,
    ROUTES,
    CargoPackage,
    Crate,
    dependency_errors,
    link_errors,
    render,
    reviews,
    wiring_errors,
    workspace_crates,
)


class ArchitectureTest(unittest.TestCase):
    def test_map_tracks_local_manifest_edges_by_path_excluding_dev_dependencies(
        self,
    ) -> None:
        root = Path.cwd()
        packages: list[CargoPackage] = [
            {
                "id": name,
                "name": name,
                "manifest_path": str(root / name / "Cargo.toml"),
                "description": None,
                "dependencies": [],
            }
            for name in ("adapter", "mash-history", "mash-server")
        ]
        history = str(root / "mash-history")
        packages[0]["dependencies"] = [{"kind": "dev", "path": history}]
        packages[2]["dependencies"] = [
            {"kind": "build", "path": history},
            {"kind": None, "path": history},
            {"kind": None},
        ]
        crates = workspace_crates(
            {
                "packages": packages,
                "workspace_members": ["mash-server", "adapter", "mash-history"],
            },
            root,
        )
        self.assertEqual(crates["adapter"].dependencies, ())
        self.assertEqual(crates["mash-server"].dependencies, ("mash-history",))
        self.assertIn("crate2 --> crate1", render(crates))
        self.assertEqual(dependency_errors(crates), [])
        crates["adapter"] = Crate(Path("adapter"), "Calls history", ("mash-history",))
        self.assertIn("adapter, mash-server", dependency_errors(crates)[0])

    def test_review_suggestions_respect_changed_walkthroughs(self) -> None:
        self.assertEqual(
            reviews({ACTIVITY, MCP_ASSISTANT, MASHY.as_posix()}), [INSIGHTS]
        )
        self.assertEqual(reviews({ROUTES}), [INSIGHTS, MASHY])
        self.assertEqual(reviews({"unrelated.md"}), [])

    def test_wiring_check_rejects_mcp_chart_copy_and_wrong_mashy_endpoint(self) -> None:
        paths = (
            ACTIVITY,
            APP_QUESTIONS,
            DASH_ASSISTANT,
            MCP_ASSISTANT,
            PROTOCOL_CLIENT + "assistant.rs",
            PROTOCOL_CLIENT + "endpoints.rs",
            ROUTES,
        )
        with TemporaryDirectory() as directory:
            root = Path(directory)
            for path in paths:
                target = root / path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes((ROOT / path).read_bytes())
            self.assertEqual(wiring_errors(root), [])
            (root / ACTIVITY).write_text(
                "<script>import LocalChart from './LocalChart.svelte'</script>\n<LocalChart />",
                encoding="utf-8",
            )
            endpoint = root / (PROTOCOL_CLIENT + "endpoints.rs")
            endpoint.write_text(
                endpoint.read_text(encoding="utf-8").replace(
                    '"assistant/ask"', '"assistant/old"'
                ),
                encoding="utf-8",
            )
            self.assertEqual(
                {error.split(":")[0] for error in wiring_errors(root)},
                {ACTIVITY, PROTOCOL_CLIENT + "endpoints.rs"},
            )

    def test_link_check_ignores_external_links_and_reports_missing_source(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            guide = Path("walkthrough.md")
            (root / guide).write_text(
                "[Here](walkthrough.md) [External](https://example.com) [Moved](missing.rs)",
                encoding="utf-8",
            )
            self.assertEqual(
                link_errors(root, guide),
                ["walkthrough.md: missing link target missing.rs"],
            )


if __name__ == "__main__":
    unittest.main()
