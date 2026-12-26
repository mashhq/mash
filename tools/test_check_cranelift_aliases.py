import unittest

from check_cranelift_aliases import alias_packages, check, workspace_packages

ROOT_MANIFEST = {
    "package": {"name": "mash"},
    "workspace": {"members": ["app", "crates/mash-query"]},
}
MEMBERS = {
    "app": {"package": {"name": "mash-app"}},
    "crates/mash-query": {"package": {"name": "mash-query"}},
}
WORKSPACE = {"mash", "mash-app", "mash-query"}


def config(*names: str, aliases=("build-clif", "run-clif", "test-clif")) -> dict:
    return {
        "alias": {
            alias: ["build", "-Zcodegen-backend"]
            + [
                f'profile.dev.package.{name}.codegen-backend="cranelift"'
                for name in names
            ]
            for alias in aliases
        }
    }


class CraneliftAliasTests(unittest.TestCase):
    def test_workspace_packages_cover_the_root_and_every_member(self):
        self.assertEqual(workspace_packages(ROOT_MANIFEST, MEMBERS), WORKSPACE)

    def test_alias_packages_reads_each_alias(self):
        found = alias_packages(config("mash", "mash-app", "mash-query"))
        self.assertEqual(found, {alias: WORKSPACE for alias in found})

    def test_a_fully_covered_workspace_passes(self):
        aliases = alias_packages(config("mash", "mash-app", "mash-query"))
        self.assertEqual(check(WORKSPACE, aliases), [])

    def test_a_new_crate_missing_from_one_alias_is_named(self):
        aliases = alias_packages(config("mash", "mash-app", "mash-query"))
        aliases["test-clif"] = {"mash", "mash-app"}
        problems = check(WORKSPACE, aliases)
        self.assertEqual(len(problems), 1)
        self.assertIn("test-clif does not name mash-query", problems[0])
        self.assertIn(".cargo/config.toml", problems[0])

    def test_a_missing_alias_and_a_stale_entry_are_named(self):
        aliases = alias_packages(
            config(
                "mash", "mash-app", "mash-query", "mash-gone",
                aliases=("build-clif", "run-clif"),
            )
        )
        problems = check(WORKSPACE, aliases)
        self.assertTrue(any("test-clif does not name mash" in p for p in problems))
        self.assertTrue(any("names mash-gone" in p for p in problems))


if __name__ == "__main__":
    unittest.main()
