"""Tests for the seams.yaml coverage lint (tools/check_seams.py)."""

import unittest

from check_seams import check_lanes, just_recipes, load_manifest, matches, validate

FILES = [
    "crates/mash-ingest/src/cursor.rs",
    "crates/mash-ingest/src/cursor/store.rs",
    "crates/mash-ingest/src/lib.rs",
    "crates/mash-ingest/src/connector.rs",
    "connector-sdk/src/mash/connector/connector.py",
    "fixtures/cursor-agent-native-v1.json",
    "fixtures/search-relevance.toml",
    "tools/store_ops.py",
    "tools/other.py",
    "justfile",
]

MANIFEST = """
version: 1
collision_points:
  - id: ingest-shared-core
    seam: ingest-shared-core
  - id: shared-fixtures
    scope: ["fixtures/**"]
seams:
  - id: connector-cursor-grok
    family: S1a
    grade: leaky
    lanes: assigned-only
    scope: ["crates/mash-ingest/src/cursor.rs", "crates/mash-ingest/src/cursor/**"]
    fixtures: ["fixtures/cursor-*"]
    verify: ["just test mash-ingest"]
    collisions: [ingest-shared-core, shared-fixtures]
  - id: ingest-shared-core
    family: S1c
    grade: single-owner
    lanes: none
    scope: ["crates/mash-ingest/src/lib.rs", "crates/mash-ingest/src/connector.rs"]
  - id: connector-sdk
    family: S11
    grade: lane-safe
    lanes: open
    scope: ["connector-sdk/**"]
    verify: ["just connector-sdk-check"]
  - id: store-data-ops
    family: S12
    grade: lane-safe
    lanes: open
    lock: per-store-host
    scope: ["ops://stores/*", "tools/store_ops.py"]
    verify: ["probe:known-content"]
  - id: shared-build
    family: S14
    grade: single-owner
    lanes: none
    scope: ["justfile", "fixtures/**", "tools/**"]
    exclude: ["tools/store_ops.py"]
"""

RECIPES = {"test", "connector-sdk-check", "tools-tests"}


def manifest():
    return load_manifest(MANIFEST)


class PatternTests(unittest.TestCase):
    def test_directory_glob(self):
        self.assertTrue(matches("a/b/**", "a/b/c/d.rs"))
        self.assertTrue(matches("a/b/**", "a/b"))
        self.assertFalse(matches("a/b/**", "a/bc/d.rs"))

    def test_star_glob(self):
        self.assertTrue(matches("fixtures/cursor-*", "fixtures/cursor-agent-native-v1.json"))
        self.assertFalse(matches("fixtures/cursor-*", "fixtures/search-relevance.toml"))

    def test_exact(self):
        self.assertTrue(matches("justfile", "justfile"))
        self.assertFalse(matches("justfile", "justfile2"))


class ValidateTests(unittest.TestCase):
    def test_clean_manifest_passes(self):
        errors, _warnings = validate(manifest(), FILES, RECIPES)
        self.assertEqual(errors, [])

    def test_uncovered_path_fails(self):
        errors, _ = validate(manifest(), FILES + ["docs/new.md"], RECIPES)
        self.assertTrue(any("uncovered path" in e and "docs/new.md" in e for e in errors))

    def test_double_owned_path_fails(self):
        broken = load_manifest(MANIFEST.replace('exclude: ["tools/store_ops.py"]', ""))
        errors, _ = validate(broken, FILES, RECIPES)
        self.assertTrue(any("double-owned path" in e and "tools/store_ops.py" in e for e in errors))

    def test_unknown_collision_fails(self):
        broken = load_manifest(MANIFEST.replace("shared-fixtures]", "shared-fixtures, nope]"))
        errors, _ = validate(broken, FILES, RECIPES)
        self.assertTrue(any("unknown collision point 'nope'" in e for e in errors))

    def test_unknown_verify_recipe_fails(self):
        broken = load_manifest(MANIFEST.replace("just test mash-ingest", "just test-nope"))
        errors, _ = validate(broken, FILES, RECIPES)
        self.assertTrue(any("verify entry" in e for e in errors))

    def test_collision_scope_must_match(self):
        broken = load_manifest(MANIFEST.replace('"fixtures/**"]', '"fixtures/none-**"]'))
        errors, _ = validate(broken, FILES, RECIPES)
        self.assertTrue(any("shared-fixtures" in e and "matches no tracked path" in e for e in errors))


class RecipeParsingTests(unittest.TestCase):
    def test_dependency_style_recipes_are_recognised(self):
        recipes = just_recipes(
            "plain:\n"
            "with-params crate='x':\n"
            "delegating: (_helper \"test(claude)\")\n"
            "ASSIGNMENT := value\n"
        )
        self.assertEqual(recipes, {"plain", "with-params", "delegating"})


class LaneTests(unittest.TestCase):
    def test_disjoint_lanes_pass(self):
        lanes = load_manifest(
            """
            serial_collisions: [ingest-shared-core]
            lanes:
              - id: cursor-fix
                seams: [connector-cursor-grok]
                collisions: [shared-fixtures]
              - id: sdk-work
                seams: [connector-sdk]
            """
        )
        self.assertEqual(check_lanes(manifest(), FILES, lanes), [])

    def test_leaky_lane_without_collision_assignment_fails(self):
        lanes = load_manifest(
            """
            lanes:
              - id: cursor-fix
                seams: [connector-cursor-grok]
                collisions: [shared-fixtures]
            """
        )
        errors = check_lanes(manifest(), FILES, lanes)
        self.assertTrue(any("ingest-shared-core" in e for e in errors))

    def test_overlapping_write_sets_fail(self):
        lanes = load_manifest(
            """
            serial_collisions: [ingest-shared-core]
            lanes:
              - id: one
                seams: [connector-cursor-grok]
                collisions: [shared-fixtures]
              - id: two
                seams: [connector-cursor-grok]
                collisions: [shared-fixtures]
            """
        )
        errors = check_lanes(manifest(), FILES, lanes)
        self.assertTrue(any("overlapping write sets" in e or "two lanes" in e for e in errors))

    def test_single_owner_seam_cannot_lane(self):
        lanes = load_manifest("lanes:\n  - id: core\n    seams: [ingest-shared-core]\n")
        errors = check_lanes(manifest(), FILES, lanes)
        self.assertTrue(any("single-owner" in e for e in errors))

    def test_store_lanes_split_by_scope(self):
        lanes = load_manifest(
            """
            lanes:
              - id: store-a
                seams: [store-data-ops]
                scope: ["ops://stores/a"]
              - id: store-b
                seams: [store-data-ops]
                scope: ["ops://stores/b"]
            """
        )
        self.assertEqual(check_lanes(manifest(), FILES, lanes), [])
        same = load_manifest(
            """
            lanes:
              - id: store-a
                seams: [store-data-ops]
                scope: ["ops://stores/a"]
              - id: store-a-again
                seams: [store-data-ops]
                scope: ["ops://stores/a"]
            """
        )
        errors = check_lanes(manifest(), FILES, same)
        self.assertTrue(any("overlapping write sets" in e for e in errors))


if __name__ == "__main__":
    unittest.main()
