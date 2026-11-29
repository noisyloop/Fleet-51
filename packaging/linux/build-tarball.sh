#!/usr/bin/env bash
# Packages a Linux fleet51 binary as a .tar.gz with the launcher, icon and installer.
#   packaging/linux/build-tarball.sh <version> <fleet51 binary> <output.tar.gz>
set -euo pipefail
VERSION="$1"; BIN="$(realpath "$2")"; OUT="$(realpath -m "$3")"
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../.." && pwd)"
NAME="fleet51-$VERSION-linux-x86_64"
STAGE="$(mktemp -d)/$NAME"
mkdir -p "$STAGE" "$(dirname "$OUT")"
install -m755 "$BIN" "$STAGE/fleet51"
install -m755 "$HERE/install.sh" "$STAGE/install.sh"
install -m644 "$HERE/fleet51.desktop" "$HERE/fleet51.service" "$ROOT/LICENSE" "$STAGE/"
install -m644 "$ROOT/ui/icon.svg" "$STAGE/fleet51.svg"
tar -C "$(dirname "$STAGE")" -czf "$OUT" "$NAME"
echo "$OUT"
