#!/usr/bin/env bash
# Builds the .deb of fb-ed-mailbox (Ubuntu 24.04, amd64), the service on Fluxbee's mail server
# (docs/ed-system-mailbox-v1.md). It is not part of an installation's package: it has its own name and
# version, and is published in the same apt repo (scripts/apt-repo-publish.sh --deb <file>).
#
#   platform/ed-mailbox/build-deb.sh [VERSION]     (default: the crate's version)
#
# Output: dist/fluxbee-ed-mailbox_<version>_amd64.deb
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HERE="$ROOT_DIR/platform/ed-mailbox"
cd "$ROOT_DIR"
VERSION="${1:-$(awk -F'"' '/^version *=/ {print $2; exit}' "$HERE/Cargo.toml")}"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

cargo build --release --locked -p fb-ed-mailbox
BIN="${CARGO_TARGET_DIR:-$ROOT_DIR/target}/release/fb-ed-mailbox"

install -D -m 0755 "$BIN" "$STAGE/usr/sbin/fb-ed-mailbox"
install -D -m 0644 "$HERE/debian/fb-ed-mailbox.service" "$STAGE/usr/lib/systemd/system/fb-ed-mailbox.service"
install -D -m 0755 "$HERE/debian/postinst" "$STAGE/DEBIAN/postinst"
install -D -m 0755 "$HERE/debian/prerm" "$STAGE/DEBIAN/prerm"
cat > "$STAGE/DEBIAN/control" <<CONTROL
Package: fluxbee-ed-mailbox
Version: $VERSION
Section: mail
Priority: optional
Architecture: amd64
Maintainer: Fluxbee <postmaster@ed.fluxbee.ai>
Depends: libc6 (>= 2.39), dovecot-core, postfix
Description: Fluxbee: the EDs' mailboxes on Fluxbee's mail server
 The service each installation's SY.admin calls to make, delete and list the mailboxes
 of its Digital Executives. It listens on the internal network alone and answers an
 installation only by its key.
CONTROL

mkdir -p "$ROOT_DIR/dist"
OUT="$ROOT_DIR/dist/fluxbee-ed-mailbox_${VERSION}_amd64.deb"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT" >/dev/null
echo "built: $OUT ($(stat -c %s "$OUT") bytes)"
