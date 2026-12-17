"""Offline checks for bounded Windows upgrade contention, on every platform."""

import importlib.util
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location(
    "windows_smoke", Path(__file__).with_name("windows-smoke.py")
)
assert SPEC is not None and SPEC.loader is not None
SMOKE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SMOKE)


class WindowsPermissionError(PermissionError):
    # Linux's typing stubs omit the Windows-only OSError field.
    winerror: int


def permission(code: int) -> PermissionError:
    error = WindowsPermissionError("synthetic Windows lock")
    error.winerror = code
    return error


class ReplacementTests(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.source = Path(self.directory.name) / "replacement.exe"
        self.target = Path(self.directory.name) / "mash.exe"
        self.source.write_bytes(b"new synthetic executable")
        self.target.write_bytes(b"old synthetic executable")

    def test_replaces_the_installed_file_without_a_wait_when_unlocked(self) -> None:
        with patch.object(SMOKE.time, "sleep") as sleep:
            SMOKE.replace_installed(self.source, self.target)
        self.assertEqual(self.target.read_bytes(), b"new synthetic executable")
        self.assertFalse(self.source.exists())
        sleep.assert_not_called()

    def test_only_known_windows_permission_codes_retry(self) -> None:
        for code in (5, 32, 33):
            with self.subTest(code=code):
                with (
                    patch.object(
                        SMOKE.os, "replace", side_effect=[permission(code), None]
                    ) as replace,
                    patch.object(SMOKE.time, "monotonic", return_value=0),
                    patch.object(SMOKE.time, "sleep") as sleep,
                ):
                    SMOKE.replace_installed(self.source, self.target)
                self.assertEqual(replace.call_count, 2)
                sleep.assert_called_once_with(0.05)

    def test_a_persistent_image_lock_fails_at_the_deadline(self) -> None:
        error = permission(5)
        with (
            patch.object(SMOKE.os, "replace", side_effect=error) as replace,
            patch.object(SMOKE.time, "monotonic", side_effect=[0, 0, 5]),
            patch.object(SMOKE.time, "sleep") as sleep,
        ):
            with self.assertRaises(PermissionError) as raised:
                SMOKE.replace_installed(self.source, self.target)
        self.assertIs(raised.exception, error)
        self.assertEqual(replace.call_count, 2)
        sleep.assert_called_once()
        self.assertEqual(self.target.read_bytes(), b"old synthetic executable")

    def test_unknown_errors_and_an_absent_source_are_not_retried(self) -> None:
        for error in (permission(19), OSError("synthetic disk error")):
            with self.subTest(error=error):
                with (
                    patch.object(SMOKE.os, "replace", side_effect=error) as replace,
                    patch.object(SMOKE.time, "sleep") as sleep,
                ):
                    with self.assertRaises(OSError):
                        SMOKE.replace_installed(self.source, self.target)
                replace.assert_called_once()
                sleep.assert_not_called()
        self.source.unlink()
        with (
            patch.object(SMOKE.os, "replace", side_effect=permission(5)) as replace,
            patch.object(SMOKE.time, "sleep") as sleep,
        ):
            with self.assertRaises(PermissionError):
                SMOKE.replace_installed(self.source, self.target)
        replace.assert_called_once()
        sleep.assert_not_called()


if __name__ == "__main__":
    unittest.main()
