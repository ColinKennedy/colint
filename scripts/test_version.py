"""Test ``version.py`` against small throwaway repositories."""

from __future__ import annotations

import pathlib
import subprocess
import tempfile
import unittest

import version


class _Repository(unittest.TestCase):
    """A repository whose only release is ``v0.1.0``, on its ``master`` branch."""

    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = pathlib.Path(directory.name)

        self._git("init", "--initial-branch=master")
        self._git("config", "user.name", "Test")
        self._git("config", "user.email", "test@example.invalid")
        self._git("config", "core.autocrlf", "false")
        self._commit("0.1.0")
        self._git("tag", "v0.1.0")

    def _git(self, *arguments: str) -> str:
        return subprocess.run(
            ("git", *arguments),
            cwd=self.root,
            capture_output=True,
            encoding="utf-8",
            check=True,
        ).stdout.strip()

    def _write(self, number: str, locked: str = "") -> None:
        (self.root / "Cargo.toml").write_bytes(
            f'[package]\nname = "colint"\nversion = "{number}"\n'.encode()
        )
        (self.root / "Cargo.lock").write_bytes(
            f'[[package]]\nname = "clap"\nversion = "4.5.0"\n\n'
            f'[[package]]\nname = "colint"\nversion = "{locked or number}"\n'.encode()
        )

    def _commit(self, number: str) -> str:
        """Commit a change with this version and return its SHA."""
        self._write(number)
        self._git("add", ".")
        self._git("commit", "--allow-empty", "--message", number)

        return self._git("rev-parse", "HEAD")


class Check(_Repository):
    """``check`` accepts only a newer version."""

    def test_a_raised_version_passes(self) -> None:
        """Accept a version above the base's."""
        self._git("switch", "--create", "feature")
        self._commit("0.2.0")

        self.assertIn("0.2.0 is newer than 0.1.0", version.check(self.root, "master"))

    def test_an_unchanged_version_fails(self) -> None:
        """Reject the version that the base has."""
        self._git("switch", "--create", "feature")

        with self.assertRaisesRegex(version.VersionError, "must be newer than 0.1.0"):
            version.check(self.root, "master")

    def test_a_stacked_branch_must_be_newer_than_the_one_below_it(self) -> None:
        """Compare with the branch below, not only the last release."""
        self._git("switch", "--create", "lower")
        self._commit("0.2.0")
        self._git("switch", "--create", "upper")

        with self.assertRaisesRegex(version.VersionError, "must be newer than 0.2.0"):
            version.check(self.root, "lower")

    def test_versions_compare_as_numbers(self) -> None:
        """Treat 0.10.0 as newer than 0.9.0."""
        self._commit("0.9.0")
        self._git("switch", "--create", "feature")
        self._commit("0.10.0")

        self.assertIn("0.10.0 is newer", version.check(self.root, "master"))

    def test_a_stale_lockfile_fails(self) -> None:
        """Reject a lockfile that kept the old version."""
        self._write("0.2.0", locked="0.1.0")

        with self.assertRaisesRegex(version.VersionError, "Cargo.lock has 0.1.0"):
            version.check(self.root, "master")


class Bump(_Repository):
    """``bump`` raises the version only when it must."""

    def test_an_unchanged_version_gets_the_next_minor(self) -> None:
        """Raise both Cargo files and leave other packages alone."""
        self._git("switch", "--create", "feature")

        version.bump(self.root, "master")

        self.assertIn('"0.2.0"', (self.root / "Cargo.toml").read_text())
        self.assertEqual(
            (self.root / "Cargo.lock").read_bytes(),
            b'[[package]]\nname = "clap"\nversion = "4.5.0"\n\n'
            b'[[package]]\nname = "colint"\nversion = "0.2.0"\n',
        )

    def test_a_chosen_version_is_kept(self) -> None:
        """Keep a version that was raised by hand."""
        self._git("switch", "--create", "feature")
        self._commit("1.0.0")

        version.bump(self.root, "master")

        self.assertIn('"1.0.0"', (self.root / "Cargo.toml").read_text())

    def test_a_branch_behind_a_new_version_must_update_first(self) -> None:
        """Refuse to bump a branch that is missing the base's bump."""
        self._git("switch", "--create", "feature")
        self._git("switch", "master")
        self._commit("0.2.0")
        self._git("switch", "feature")

        with self.assertRaisesRegex(version.VersionError, "Merge or rebase"):
            version.bump(self.root, "master")


class Policy(_Repository):
    """``judge_release`` says whether a breaking change was versioned."""

    def test_a_new_minor_version_is_enough(self) -> None:
        """Accept a raised minor number."""
        last = self._commit("0.2.0")

        self.assertTrue(version.judge_release(self.root, "v0.1.0", last))

    def test_a_patch_version_is_not_enough(self) -> None:
        """Reject a change that raised only the patch number."""
        last = self._commit("0.1.1")

        self.assertFalse(version.judge_release(self.root, "v0.1.0", last))


class Pending(_Repository):
    """``find_pending_releases`` lists each missing release."""

    def test_a_released_head_has_nothing_pending(self) -> None:
        """Find nothing when ``HEAD`` is tagged."""
        self.assertEqual(version.find_pending_releases(self.root), ())

    def test_a_merged_stack_releases_each_version(self) -> None:
        """Release every version that one push brings."""
        first = self._commit("0.2.0")
        second = self._commit("0.3.0")

        self.assertEqual(
            version.find_pending_releases(self.root),
            (
                version.Release(version.Version(0, 2, 0), first),
                version.Release(version.Version(0, 3, 0), second),
            ),
        )

    def test_a_version_is_built_from_its_last_commit(self) -> None:
        """Build a version from the newest commit that has it."""
        self._commit("0.2.0")
        last = self._commit("0.2.0")

        self.assertEqual(
            version.find_pending_releases(self.root),
            (version.Release(version.Version(0, 2, 0), last),),
        )

    def test_a_merge_without_a_new_version_fails(self) -> None:
        """Reject commits that no release would include."""
        self._commit("0.1.0")

        with self.assertRaisesRegex(version.VersionError, "in no release"):
            version.find_pending_releases(self.root)


if __name__ == "__main__":
    unittest.main()
