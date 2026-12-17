"""Exercise renumbering with real Git trees, commits and rebase conflicts."""

from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

HELPER = Path(__file__).with_name("land_migrations.py").resolve()
DIRECTORY = Path("crates/mash-history/migrations")
PINS = Path("crates/mash-history/released-migrations.sha384")


class RenumberTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name) / "example"
        self.root.mkdir()
        self.env = dict(
            os.environ,
            GIT_AUTHOR_NAME="Fixture",
            GIT_AUTHOR_EMAIL="fixture@example.invalid",
            GIT_COMMITTER_NAME="Fixture",
            GIT_COMMITTER_EMAIL="fixture@example.invalid",
            GIT_EDITOR="true",
            GIT_CONFIG_NOSYSTEM="1",
            GIT_CONFIG_GLOBAL=os.devnull,
            MASH_LAND_ARTIFACTS=str(Path(self.temporary.name) / "artifacts"),
        )
        self.git("init", "-q", "-b", "main")
        (self.root / DIRECTORY).mkdir(parents=True)
        self.add_migration("23_base.sql", b"-- released\nSELECT 23;\n")
        self.commit("baseline")
        self.git("checkout", "-qb", "work/example")

    def run_command(
        self, *args: str, check: bool = True
    ) -> subprocess.CompletedProcess[bytes]:
        return subprocess.run(
            args, cwd=self.root, env=self.env, capture_output=True, check=check
        )

    def git(self, *args: str, check: bool = True) -> bytes:
        return self.run_command("git", *args, check=check).stdout

    def helper(
        self, *args: str, check: bool = True
    ) -> subprocess.CompletedProcess[bytes]:
        return self.run_command("python3", "-B", str(HELPER), *args, check=check)

    def commit(self, message: str) -> None:
        self.git("add", ".")
        self.git("commit", "-qm", message)

    def add_migration(self, name: str, sql: bytes = b"SELECT 1;\n") -> None:
        (self.root / DIRECTORY / name).write_bytes(sql)
        with (self.root / PINS).open("ab") as target:
            target.write(f"{hashlib.sha384(sql).hexdigest()}  {name}\n".encode())

    def advance_main(self, name: str = "24_main.sql") -> None:
        self.git("checkout", "-q", "main")
        self.add_migration(name, b"SELECT 'main';\n")
        self.commit("main migration")
        self.git("checkout", "-q", "work/example")

    def rebase(self) -> None:
        result = self.run_command("git", "rebase", "main", check=False)
        while result.returncode:
            conflicts = (
                self.git("diff", "--name-only", "--diff-filter=U").decode().splitlines()
            )
            self.assertEqual(conflicts, [PINS.as_posix()], result.stderr.decode())
            self.helper("resolve")
            result = self.run_command("git", "rebase", "--continue", check=False)
        self.helper("verify", "main")

    def test_multiple_commits_keep_sql_order_messages_and_unrelated_files(self) -> None:
        self.add_migration("24_branch.sql", b"SELECT 'first';\n")
        self.commit("first migration")
        self.add_migration("25_branch.sql", b"SELECT 'second';\n")
        (self.root / "unrelated.txt").write_text("preserved\n")
        self.commit("second migration and feature")
        self.advance_main()
        main_tree = self.git("rev-parse", "main^{tree}")
        self.helper("prepare", "main")
        self.rebase()
        self.assertEqual(self.git("rev-parse", "main^{tree}"), main_tree)
        self.assertEqual(
            (self.root / DIRECTORY / "25_branch.sql").read_bytes(), b"SELECT 'first';\n"
        )
        self.assertEqual(
            (self.root / DIRECTORY / "26_branch.sql").read_bytes(),
            b"SELECT 'second';\n",
        )
        self.assertEqual((self.root / "unrelated.txt").read_text(), "preserved\n")
        self.assertEqual(
            self.git("log", "--format=%s", "main..HEAD").decode().splitlines(),
            ["second migration and feature", "first migration"],
        )
        head = self.git("rev-parse", "HEAD")
        self.helper("prepare", "main")
        self.assertEqual(self.git("rev-parse", "HEAD"), head)

    def test_same_filename_add_add_preserves_both(self) -> None:
        self.add_migration("24_same.sql", b"SELECT 'branch';\n")
        self.commit("branch migration")
        self.advance_main("24_same.sql")
        self.helper("prepare", "main")
        self.rebase()
        self.assertEqual(
            (self.root / DIRECTORY / "24_same.sql").read_bytes(), b"SELECT 'main';\n"
        )
        self.assertEqual(
            (self.root / DIRECTORY / "25_same.sql").read_bytes(), b"SELECT 'branch';\n"
        )

    def test_temporary_index_is_private_outside_checkout_and_cleaned(self) -> None:
        self.env.pop("TMPDIR", None)
        self.add_migration("24_branch.sql")
        self.commit("new migration")
        self.advance_main()
        executable = shutil.which("git")
        assert executable is not None
        tools = Path(self.temporary.name) / "bin"
        tools.mkdir()
        wrapper = tools / "git"
        observed = Path(self.temporary.name) / "observed"
        wrapper.write_text(f"""#!/usr/bin/env python3
import os, pathlib
index = os.environ.get('GIT_INDEX_FILE')
if index:
    path = pathlib.Path(index)
    pathlib.Path({str(observed)!r}).write_text(str(path) + '\\n' + str(path.parent.stat().st_mode & 0o077))
os.execv({executable!r}, [{executable!r}, *__import__('sys').argv[1:]])
""")
        wrapper.chmod(0o700)
        self.env["PATH"] = str(tools) + os.pathsep + os.environ["PATH"]
        self.helper("prepare", "main")
        path, permissions = observed.read_text().splitlines()
        self.assertTrue(
            Path(path).is_relative_to(Path(self.env["MASH_LAND_ARTIFACTS"]))
        )
        self.assertEqual(permissions, "0")
        self.assertFalse(Path(path).parent.exists())

    def test_canonical_land_rebases_and_pushes_renumbered_migration(self) -> None:
        self.add_migration("24_branch.sql", b"SELECT 'branch';\n")
        tools = self.root / "tools"
        tools.mkdir()
        shutil.copyfile(HELPER, tools / HELPER.name)
        shutil.copyfile(HELPER.with_name("worktree.sh"), tools / "worktree.sh")
        (tools / "pre-push.sh").write_text("exit 0\n")
        self.commit("branch migration and landing tool")
        self.advance_main()
        remote = Path(self.temporary.name) / "remote.git"
        self.git("init", "-q", "--bare", str(remote))
        self.git("remote", "add", "origin", str(remote))
        self.git("push", "-q", "origin", "main")
        self.env["MASH_WORKTREES"] = self.temporary.name
        self.run_command(
            "bash", str(tools / "worktree.sh"), "land", "example", "--direct"
        )
        self.assertEqual(
            self.git("rev-parse", "HEAD"), self.git("rev-parse", "origin/main")
        )
        self.assertEqual(
            (self.root / DIRECTORY / "25_branch.sql").read_bytes(),
            b"SELECT 'branch';\n",
        )

    def test_released_comment_edit_refused_even_with_new_pin(self) -> None:
        released = self.root / DIRECTORY / "23_base.sql"
        released.write_bytes(b"-- modified comment\nSELECT 23;\n")
        (self.root / PINS).write_text(
            f"{hashlib.sha384(released.read_bytes()).hexdigest()}  23_base.sql\n"
        )
        self.commit("unsafe released change")
        head = self.git("rev-parse", "HEAD")
        result = self.helper("prepare", "main", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"released migration changed", result.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD"), head)

    def test_tagged_migration_refused(self) -> None:
        self.add_migration("24_branch.sql")
        self.commit("published migration")
        self.git("tag", "v-fixture")
        self.advance_main()
        result = self.helper("prepare", "main", check=False)
        self.assertIn(b"tagged", result.stderr)
        self.assertNotEqual(result.returncode, 0)

    def test_already_landed_identical_migration_is_not_applied_twice(self) -> None:
        self.add_migration("24_same.sql", b"SELECT 'main';\n")
        self.commit("same migration")
        self.advance_main("24_same.sql")
        head = self.git("rev-parse", "HEAD")
        self.helper("prepare", "main")
        self.assertEqual(self.git("rev-parse", "HEAD"), head)
        self.rebase()
        self.assertEqual(len(list((self.root / DIRECTORY).glob("*.sql"))), 2)

    def test_merge_history_refused_before_rewrite(self) -> None:
        self.git("checkout", "-qb", "side")
        (self.root / "side").write_text("side")
        self.commit("side")
        self.git("checkout", "-q", "work/example")
        self.add_migration("24_branch.sql")
        self.commit("migration")
        self.git("merge", "--no-edit", "side")
        self.advance_main()
        head = self.git("rev-parse", "HEAD")
        result = self.helper("prepare", "main", check=False)
        self.assertIn(b"linear", result.stderr)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.git("rev-parse", "HEAD"), head)

    def test_untracked_destination_is_preserved(self) -> None:
        self.add_migration("24_branch.sql")
        self.commit("new migration")
        self.advance_main()
        destination = self.root / DIRECTORY / "25_branch.sql"
        destination.write_text("untracked work")
        head = self.git("rev-parse", "HEAD")
        result = self.helper("prepare", "main", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.git("rev-parse", "HEAD"), head)
        self.assertEqual(destination.read_text(), "untracked work")

    def test_invalid_pin_is_refused_before_rewrite(self) -> None:
        self.add_migration("24_branch.sql")
        self.commit("new migration")
        self.advance_main()
        (self.root / PINS).write_text("not a pin\n")
        self.commit("bad pin")
        self.assertNotEqual(self.helper("prepare", "main", check=False).returncode, 0)

    def test_unrelated_rebase_conflict_remains_for_person(self) -> None:
        (self.root / "feature").write_text("branch")
        self.add_migration("24_branch.sql")
        self.commit("branch feature")
        self.advance_main()
        self.git("checkout", "-q", "main")
        (self.root / "feature").write_text("main")
        self.commit("main feature")
        self.git("checkout", "-q", "work/example")
        self.helper("prepare", "main")
        self.assertNotEqual(
            self.run_command("git", "rebase", "main", check=False).returncode, 0
        )
        self.assertIn(b"feature", self.git("diff", "--name-only", "--diff-filter=U"))


if __name__ == "__main__":
    unittest.main()
