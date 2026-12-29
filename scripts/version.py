#!/usr/bin/env python3
"""Check, raise, and list colint's version for CI. ``PUBLISHING.md`` has the process.

``Cargo.toml`` holds the version and ``Cargo.lock`` repeats it. Each version is
released once, so everything merged into ``master`` needs a newer one.

    python scripts/version.py check origin/master  # Fail unless it was raised.
    python scripts/version.py bump origin/master   # Raise the minor version if needed.
    python scripts/version.py pending              # List what to release, as JSON.
    python scripts/version.py policy               # Answer tach-signatures' hook.
"""

from __future__ import annotations

import argparse
import collections.abc
import dataclasses
import json
import pathlib
import re
import subprocess
import sys
import tomllib

_PACKAGE_NAME = "colint"
_MANIFEST_NAME = "Cargo.toml"
_LOCKFILE_NAME = "Cargo.lock"
_TAG_PREFIX = "v"
_VERSION_PATTERN = re.compile(r"(\d+)\.(\d+)\.(\d+)")
_MANIFEST_VERSION_PATTERN = re.compile(r'(?m)^(version = )"[^"]*"')
_LOCKFILE_VERSION_PATTERN = re.compile(
    rf'(?m)^(name = "{_PACKAGE_NAME}"\r?\nversion = )"[^"]*"'
)


class VersionError(Exception):
    """The version does not allow a release. The message says what to do."""


@dataclasses.dataclass(frozen=True, order=True)
class Version:
    """A release number, ordered by major, then minor, then patch."""

    major: int
    minor: int
    patch: int

    @classmethod
    def from_text(cls, text: str) -> Version:
        """Read ``"1.2.3"``. Pre-releases and other forms are rejected."""
        match = _VERSION_PATTERN.fullmatch(text)

        if not match:
            raise VersionError(f'"{text}" is not a MAJOR.MINOR.PATCH version.')

        return cls(*map(int, match.groups()))

    def get_next_minor(self) -> Version:
        """Get the version that an ordinary merge releases after this one."""
        return Version(self.major, self.minor + 1, 0)

    def __str__(self) -> str:
        """Write the number as ``"1.2.3"``."""
        return f"{self.major}.{self.minor}.{self.patch}"


@dataclasses.dataclass(frozen=True)
class Release:
    """A version to publish and the commit to build it from."""

    version: Version
    sha: str


def check(root: pathlib.Path, base: str) -> str:
    """Require the checked-out version to be newer than what ``base`` already has.

    Args:
        root: The repository to read.
        base: The branch that the change merges into, such as ``origin/master``.

    Returns:
        A description of the accepted version.

    Raises:
        VersionError: If the version was not raised.
    """
    version = _read_working_version(root)
    floor = _get_floor(root, base)

    if version <= floor:
        raise VersionError(
            f"Version {version} must be newer than {floor}. "
            f"Run: python scripts/version.py bump {base}"
        )

    return f"Version {version} is newer than {floor}."


def bump(root: pathlib.Path, base: str) -> str:
    """Raise the minor version, unless it is already newer than ``base``.

    A version that someone chose by hand, such as a new major one, is kept.

    Args:
        root: The repository to edit. Nothing is committed.
        base: The branch that the change merges into, such as ``origin/master``.

    Returns:
        A description of what changed.

    Raises:
        VersionError: If ``base`` changed its version after this branch left it,
            because a new version here would then conflict with that change.
    """
    version = _read_working_version(root)
    floor = _get_floor(root, base)

    if version > floor:
        return f"Version {version} is already newer than {floor}."

    fork = _run_git(root, "merge-base", base, "HEAD")

    if _read_version_at(root, fork) != _read_version_at(root, base):
        raise VersionError(
            f'"{base}" changed the version after this branch left it. '
            f'Merge or rebase onto "{base}" first.'
        )

    new_version = floor.get_next_minor()
    _write_version(root, new_version)

    return f"Raised the version from {version} to {new_version}."


def find_pending_releases(root: pathlib.Path) -> tuple[Release, ...]:
    """Find every version on ``HEAD`` that is newer than the last release.

    A stack of pull requests arrives as one push of several commits, so one push
    can hold several releases. Each is built from the last commit that has its
    version. A release that failed earlier is found again.

    Args:
        root: The repository to read, with its full history and tags.

    Returns:
        The missing releases, oldest first. Empty if ``HEAD`` is released.

    Raises:
        VersionError: If ``HEAD`` has commits that no version would release.
    """
    latest = _find_latest_release(root)
    commits = _run_git(
        root,
        "rev-list",
        "--first-parent",
        "--reverse",
        f"{_TAG_PREFIX}{latest}..HEAD",
    ).split()

    if not commits:
        return ()

    head = _read_version_at(root, "HEAD")

    if head <= latest:
        raise VersionError(
            f"HEAD has version {head}, but {latest} is already released, so the "
            "newest commits are in no release. Raise the version in a pull request."
        )

    last_commits = {_read_version_at(root, sha): sha for sha in commits}

    return tuple(
        Release(version, sha)
        for version, sha in sorted(last_commits.items())
        if version > latest
    )


def judge_release(root: pathlib.Path, base: str, head: str) -> bool:
    """Check that ``head`` is on a newer release line than ``base``.

    Before 1.0, a breaking change needs a new minor or major version. A patch
    release is not enough.

    Args:
        root: The repository to read.
        base: The commit before the change.
        head: The commit with the change.

    Returns:
        Whether ``head`` raised the major or minor number.
    """
    old = _read_version_at(root, base)
    new = _read_version_at(root, head)

    return (new.major, new.minor) > (old.major, old.minor)


def _answer_release_policy(root: pathlib.Path, request: object) -> str:
    """Reply to a ``tach-signatures --version-hook`` request with its JSON."""
    status = _get_release_status(root, request)
    message = f"{_MANIFEST_NAME} must raise the major or minor version."

    return json.dumps({"status": status, "message": message})


def _get_release_status(root: pathlib.Path, request: object) -> str:
    """Judge the two commits that a ``tach-signatures`` request names."""
    match request:
        case {"base": {"commit": str(base)}, "head": {"commit": str(head)}}:
            raised = judge_release(root, base, head)
        case _:
            raise VersionError("The request needs a base commit and a head commit.")

    return "satisfied" if raised else "insufficient"


def _run_git(root: pathlib.Path, *arguments: str) -> str:
    """Run Git in ``root`` and return its output without the final newline."""
    process = subprocess.run(
        ("git", *arguments),
        cwd=root,
        capture_output=True,
        encoding="utf-8",
        check=False,
    )

    if process.returncode:
        raise VersionError(
            f'"git {" ".join(arguments)}" failed: {process.stderr.strip()}'
        )

    return process.stdout.strip()


def _parse_manifest_version(manifest: str) -> Version:
    """Get the package version from the text of a ``Cargo.toml``."""
    return Version.from_text(tomllib.loads(manifest)["package"]["version"])


def _read_version_at(root: pathlib.Path, reference: str) -> Version:
    """Get the version that was committed at a branch, tag, or SHA."""
    return _parse_manifest_version(
        _run_git(root, "show", f"{reference}:{_MANIFEST_NAME}")
    )


def _read_working_version(root: pathlib.Path) -> Version:
    """Get the checked-out version, and require ``Cargo.lock`` to agree with it."""
    version = _parse_manifest_version(
        (root / _MANIFEST_NAME).read_text(encoding="utf-8")
    )
    lockfile = tomllib.loads((root / _LOCKFILE_NAME).read_text(encoding="utf-8"))
    locked = next(
        package["version"]
        for package in lockfile["package"]
        if package["name"] == _PACKAGE_NAME
    )

    if locked != str(version):
        raise VersionError(
            f"{_MANIFEST_NAME} has version {version} but {_LOCKFILE_NAME} has "
            f"{locked}. Run: cargo update --package {_PACKAGE_NAME}"
        )

    return version


def _write_version(root: pathlib.Path, version: Version) -> None:
    """Put ``version`` in both Cargo files, keeping their line endings."""
    for name, pattern in (
        (_MANIFEST_NAME, _MANIFEST_VERSION_PATTERN),
        (_LOCKFILE_NAME, _LOCKFILE_VERSION_PATTERN),
    ):
        path = root / name
        text, count = pattern.subn(
            rf'\g<1>"{version}"', path.read_bytes().decode("utf-8"), count=1
        )

        if not count:
            raise VersionError(f'"{path}" has no version to replace.')

        path.write_bytes(text.encode("utf-8"))


def _find_latest_release(root: pathlib.Path) -> Version:
    """Get the highest version that has a ``vMAJOR.MINOR.PATCH`` tag."""
    names = (
        tag.removeprefix(_TAG_PREFIX)
        for tag in _run_git(root, "tag", "--list", f"{_TAG_PREFIX}*").split()
    )
    versions = tuple(
        Version.from_text(name) for name in names if _VERSION_PATTERN.fullmatch(name)
    )

    if not versions:
        raise VersionError("There are no release tags. Run: git fetch --tags")

    return max(versions)


def _get_floor(root: pathlib.Path, base: str) -> Version:
    """Get the version that a change onto ``base`` must be newer than."""
    return max(_read_version_at(root, base), _find_latest_release(root))


def _parse_arguments(argv: collections.abc.Sequence[str] | None) -> argparse.Namespace:
    """Read the command line described in this module's docstring."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)

    for name in ("check", "bump"):
        commands.add_parser(name).add_argument("base")

    commands.add_parser("pending")
    commands.add_parser("policy")

    return parser.parse_args(argv)


def _format_releases(releases: tuple[Release, ...]) -> str:
    """Write releases as the one-line JSON list that a workflow matrix reads."""
    return json.dumps(
        [
            {
                "tag": f"{_TAG_PREFIX}{release.version}",
                "sha": release.sha,
            }
            for release in releases
        ]
    )


def main(argv: collections.abc.Sequence[str] | None = None) -> int:
    """Run one command in the repository that holds the current directory."""
    namespace = _parse_arguments(argv)

    try:
        root = pathlib.Path(
            _run_git(pathlib.Path.cwd(), "rev-parse", "--show-toplevel")
        )

        if namespace.command == "pending":
            print(_format_releases(find_pending_releases(root)))
        elif namespace.command == "policy":
            print(_answer_release_policy(root, json.load(sys.stdin)))
        elif namespace.command == "check":
            print(check(root, namespace.base))
        else:
            print(bump(root, namespace.base))
    except VersionError as error:
        print(error, file=sys.stderr)

        return 1

    return 0


if __name__ == "__main__":
    sys.exit(main())
