# Releasing `colint`

Every merge into `master` publishes a GitHub release and a PyPI release. Nobody
tags or uploads by hand.

## Versions

`Cargo.toml` holds the version. Each pull request needs one that is newer than
the branch it merges into.

- CI raises the minor version by committing to the pull request branch. Run
  `git pull` before your next push.
- GitHub holds the checks for that commit until you select **Approve workflows
  to run** on the pull request. To skip this, add a `VERSION_BUMP_TOKEN` secret:
  a fine-grained token for this repository with **Contents: Read and write**.
- To release a patch or major version, set it yourself. CI keeps any newer
  version.
- The **Version bumped** check fails if the version is not newer.

CI cannot push to forks, and cannot bump a branch that is behind a newer
version. Update the branch first, or bump it yourself:

```shell
git fetch --tags origin
python scripts/version.py bump origin/master
```

In a stack, each branch needs a newer version than the one below it. Bumping
each branch with `bump <branch below>` before pushing saves a rebase per level.

## What happens after a merge

The `publish-pypi.yml` workflow finds every version on `master` that has no tag,
so a merged stack publishes one release per pull request. For each one it builds
wheels and an sdist, creates the tag and GitHub release, and uploads to PyPI.

If a run fails, re-run its failed jobs. You can also start the workflow by hand
to release anything that still has no tag.

Two open pull requests can pick the same version, and the check of the second
one does not run again by itself. The release workflow then fails, and the next
merge releases both changes. Requiring branches to be up to date in the branch
protection of `master` prevents this.

## One-time PyPI setup

The PyPI distribution `colint` is owned by the `ColinKennedy` account and ships
the Rust executable with Maturin's `bin` bindings. Its trusted publisher must
name this repository, the `publish-pypi.yml` workflow and the `pypi`
environment. No PyPI token is stored in GitHub.
