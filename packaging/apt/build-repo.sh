#!/usr/bin/env bash
# Add one release's .deb packages to a signed apt repository and refresh it.
#
#   packaging/apt/build-repo.sh VERSION DIST REPO
#
# DIST holds the release archives (mash-<target>.tar.gz); REPO is the published
# tree (the gh-pages `apt/` directory), kept across releases so older versions
# stay installable. Signs with the default secret key in $GNUPGHOME, or
# $APT_SIGNING_KEY when set. Writes the built .deb files to DIST as well.
#
# The desktop app's packages (mash-desktop_<version>_<arch>.deb, made by
# desktop-deb.sh when the release was built) are added from DIST when the
# release has them. Each depends on mash-cli at exactly its own version, so
# the two are published together or the app's package could not be installed.
set -euo pipefail
# Packages and repository metadata are public, independently of the caller's
# private-file policy. mktemp still creates its scratch directory with 0700.
umask 022

version=${1#v}
# A pre-release sorts before its release in apt only when written with a tilde:
# 0.1.0~alpha comes before 0.1.0, where 0.1.0-alpha would come after it.
version=${version/-/\~}
dist=$(realpath "$2")
repo=$3
mkdir -p "$repo"
repo=$(realpath "$repo")
signing=(--batch --yes)
[[ -n "${APT_SIGNING_KEY:-}" ]] && signing+=(--local-user "$APT_SIGNING_KEY")

# The package is mash-cli: Debian and Ubuntu have an unrelated package named
# mash, which also installs /usr/bin/mash, hence Conflicts. Packages this
# repository published under the old name are withdrawn.
rm -rf -- "$repo/pool/main/m/mash"

scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

for pair in amd64:x86_64-unknown-linux-gnu arm64:aarch64-unknown-linux-gnu; do
  arch=${pair%%:*}
  target=${pair#*:}
  root="$scratch/$arch"
  mkdir -p "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/doc/mash-cli" "$root/usr/lib/mash"
  tar -xzf "$dist/mash-$target.tar.gz" -C "$root/usr/bin" mash mash-server
  chmod 755 "$root/usr/bin/mash" "$root/usr/bin/mash-server"
  tar -xzf "$dist/mash-$target.tar.gz" -C "$root/usr/lib/mash" connectors/agent-readers
  cp "$(dirname "$0")/copyright" "$root/usr/share/doc/mash-cli/copyright"
  tar -xzf "$dist/mash-$target.tar.gz" -C "$root/usr/share/doc/mash-cli" THIRD_PARTY_NOTICES.txt
  chmod 644 "$root/usr/share/doc/mash-cli/copyright" "$root/usr/share/doc/mash-cli/THIRD_PARTY_NOTICES.txt"
  cat > "$root/DEBIAN/control" <<CONTROL
Package: mash-cli
Version: $version
Architecture: $arch
Depends: libc6 (>= 2.34), libgcc-s1, libstdc++6 (>= 11)
Suggests: docker.io | docker-ce | podman, docker-compose-v2 | docker-compose-plugin | docker-compose (>= 2)
Conflicts: mash
Replaces: mash
Maintainer: MashHQ <mash-release@users.noreply.github.com>
Homepage: https://github.com/mashhq/mash
Section: utils
Priority: optional
Description: Search your coding agents' past conversations
 Mash indexes Claude Code, Codex, Copilot, Cursor, OpenCode and Antigravity
 chat histories locally. Search them from the browser dashboard, the
 terminal, or a connected agent.
 Also installs mash-server, the optional service for sharing an index between
 machines. Run "mash init" after installing: it starts the Mash service,
 which runs without Docker or Podman, and sets Mash up.
 Run "mash dash" and open the address it prints to use the dashboard.
CONTROL
  deb="mash-cli_${version}_${arch}.deb"
  dpkg-deb --root-owner-group --build "$root" "$dist/$deb" >/dev/null
  mkdir -p "$repo/pool/main/m/mash-cli"
  cp "$dist/$deb" "$repo/pool/main/m/mash-cli/$deb"
done

desktop=0
for deb in "$dist"/mash-desktop_"${version}"_*.deb; do
  [[ -f $deb ]] || continue
  mkdir -p "$repo/pool/main/m/mash-desktop"
  cp "$deb" "$repo/pool/main/m/mash-desktop/"
  desktop=$((desktop + 1))
done

cd "$repo"
for arch in amd64 arm64; do
  directory="dists/stable/main/binary-$arch"
  mkdir -p "$directory"
  apt-ftparchive --arch "$arch" packages pool > "$directory/Packages"
  gzip -9nkf "$directory/Packages"
done
apt-ftparchive \
  -o APT::FTPArchive::Release::Origin=mash \
  -o APT::FTPArchive::Release::Label=mash \
  -o APT::FTPArchive::Release::Suite=stable \
  -o APT::FTPArchive::Release::Codename=stable \
  -o APT::FTPArchive::Release::Architectures="amd64 arm64" \
  -o APT::FTPArchive::Release::Components=main \
  release dists/stable > "$scratch/Release"
mv "$scratch/Release" dists/stable/Release
gpg "${signing[@]}" --clearsign -o dists/stable/InRelease dists/stable/Release
gpg "${signing[@]}" --detach-sign --armor -o dists/stable/Release.gpg dists/stable/Release
gpg "${signing[@]}" --export ${APT_SIGNING_KEY:+"$APT_SIGNING_KEY"} > mash-archive-keyring.gpg
echo "apt repository updated with mash-cli $version and $desktop mash-desktop packages in $repo"
