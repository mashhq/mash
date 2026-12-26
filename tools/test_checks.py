import unittest

from checks.manifest import BY_NAME, CHECKS, select
from checks.run import build_invocation


def names(checks) -> list[str]:
    return [check.name for check in checks]


class SelectionTests(unittest.TestCase):
    def test_the_full_set_is_the_manifest_in_order(self):
        self.assertEqual(
            names(CHECKS),
            [
                "architecture",
                "cranelift-aliases",
                "migration-pins",
                "file-lines",
                "css-budget",
                "agent-guides",
                "seams",
            ],
        )

    def test_only_names_select_exactly_those_in_manifest_order(self):
        self.assertEqual(
            names(select([], only=["seams", "architecture"])),
            ["architecture", "seams"],
        )

    def test_a_css_change_selects_the_css_budget_and_seams(self):
        # Seams judges coverage of every tracked path, so any change
        # selects it; nothing else is called for by a stylesheet.
        self.assertEqual(
            names(select(["dashboard/src/app.css"])), ["css-budget", "seams"]
        )

    def test_a_manifest_change_selects_architecture_and_cranelift(self):
        self.assertEqual(
            names(select(["crates/mash-query/Cargo.toml"])),
            ["architecture", "cranelift-aliases", "seams"],
        )

    def test_a_migration_and_a_guide_select_their_checks(self):
        self.assertEqual(
            names(select(["crates/mash-history/migrations/57_x.sql"])),
            ["migration-pins", "seams"],
        )
        self.assertEqual(
            names(select(["crates/mash-mcp/AGENTS.md"])),
            ["agent-guides", "seams"],
        )

    def test_a_rust_file_selects_file_lines_and_an_unrelated_file_only_seams(self):
        self.assertEqual(names(select(["app/core.rs"])), ["file-lines", "seams"])
        self.assertEqual(names(select(["notes.md"])), ["seams"])

    def test_touching_the_entry_point_or_a_script_selects_the_check(self):
        self.assertEqual(names(select(["tools/checks/run.py"])), names(CHECKS))
        # A check script is also a Python file, so file-lines selects too.
        self.assertEqual(
            names(select(["tools/check_css_budget.py"])),
            ["file-lines", "css-budget", "seams"],
        )

    def test_no_files_select_nothing(self):
        self.assertEqual(select([]), [])


class InvocationTests(unittest.TestCase):
    def test_against_is_forwarded_only_to_the_checks_that_take_it(self):
        for name in ("file-lines", "migration-pins"):
            argv = build_invocation(BY_NAME[name], "abc123")
            self.assertEqual(argv[-2:], ["--against", "abc123"])
        argv = build_invocation(BY_NAME["seams"], "abc123")
        self.assertNotIn("--against", argv)

    def test_an_invocation_is_the_check_script_itself(self):
        argv = build_invocation(BY_NAME["architecture"], None)
        self.assertEqual(argv[1:], ["-B", "tools/check_architecture.py"])


if __name__ == "__main__":
    unittest.main()
