#!/usr/bin/env bash
# Builds the Linux archive and the Windows installer, then publishes them as a GitHub release.
#
#   bash build_release.sh            Publish the version in Cargo.toml
#   bash build_release.sh --draft    Same, as a draft to check on GitHub first
#
# Any other option goes to `gh release create` too, such as --prerelease.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

fail() {
    echo "error: $*" >&2
    exit 1
}

for tool in git gh cargo objdump strip tar xz; do
    command -v "$tool" >/dev/null || fail "$tool is missing"
done
gh auth status >/dev/null 2>&1 || fail "gh isn't signed in. Run: gh auth login"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
[[ -n "$version" ]] || fail "can't find the version in Cargo.toml"
tag="v$version"
commit=$(git rev-parse HEAD)

# Everything that can stop the release is checked before the builds, which are long.
[[ -z "$(git status --porcelain)" ]] || fail "there are uncommitted changes"
cargo metadata --locked --format-version 1 >/dev/null || fail "Cargo.lock doesn't match Cargo.toml. Update it and commit it"
git fetch --quiet --tags origin
[[ -n "$(git branch --remotes --contains "$commit")" ]] || fail "this commit isn't on GitHub yet. Push it first"
if tagged=$(git rev-parse --quiet --verify "refs/tags/$tag^{commit}"); then
    [[ "$tagged" == "$commit" ]] || fail "$tag is already another commit. Change the version in Cargo.toml"
fi
# By listing them, so that a network error isn't taken for a missing release. Drafts are listed too.
releases=$(gh release list --limit 1000 --json tagName --jq '.[].tagName')
if grep --quiet --line-regexp --fixed-strings "$tag" <<<"$releases"; then
    fail "the release $tag already exists"
fi

echo "Building Arcus $version from $(git branch --show-current) ($(git rev-parse --short HEAD))"
cargo xtask linux archive
cargo xtask windows installer

archive="target/arcus-linux-$(uname -m).tar.xz"
setup="target/Arcus-Setup.exe"
[[ "$(git rev-parse HEAD)" == "$commit" && -z "$(git status --porcelain)" ]] || fail "the code changed during the build. Start again"

# The program needs a C library at least as recent as what it was built with.
glibc=$(objdump -T target/release/arcus | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -n 1)
notes="**Windows** (10 or 11, 64-bit): download \`Arcus-Setup.exe\` and open it. It isn't signed, so Windows shows a warning: choose \"More info\", then \"Run anyway\". Chromium's sandbox is off on Windows for now, so only open sites you trust.

**Linux** ($(uname -m), glibc ${glibc#GLIBC_} or later): download \`$(basename "$archive")\`, unpack it and run \`arcus/arcus\`. The README explains how to add it to your applications menu. If your system is older, build Arcus from source."

echo
ls -lh "$archive" "$setup"
echo
read -r -p "Publish $tag on GitHub with these files? [y/N] ${*:+(options: $*) }" answer
[[ "$answer" == [yY] ]] || fail "nothing was published. The files are in target"

[[ -n "$tagged" ]] || git tag --annotate "$tag" --message "Arcus $tag" "$commit"
git push origin "refs/tags/$tag"
gh release create "$tag" "$archive" "$setup" --verify-tag --title "Arcus $version" --notes "$notes" --generate-notes "$@"
