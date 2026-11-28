#!/usr/bin/env bash
# Generate the Swift and Kotlin bindings of crates/mobile-core (UniFFI, library mode).
#
#   scripts/mobile-bindings.sh          regenerate into crates/mobile-core/bindings/{swift,kotlin}
#   scripts/mobile-bindings.sh --check  regenerate into a temp dir and fail if the committed copy differs
#   scripts/mobile-bindings.sh --swift-smoke
#                                       compile the committed Swift bindings with swiftc (Command Line
#                                       Tools are enough) against the host dylib and run
#                                       crates/mobile-core/tests/swift/main.swift (a Swift LocalModel)
#
# Builds the host cdylib (no `onnx` feature, the phone configuration; the FFI surface
# is the same either way) and runs the crate's own `uniffi-bindgen` binary, so the
# generator version always matches the `uniffi` dependency. Needs only cargo: no
# Xcode or Android SDK. The generated sources are committed; the native libraries
# are not (see docs/mobile-core.md for the per-platform build).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
CRATE=crates/mobile-core
OUT="$CRATE/bindings"
MODE="${1:-}"
CHECK=0
if [ "$MODE" = "--check" ]; then CHECK=1; fi

cargo build -q -p clearspeak-mobile-core --no-default-features --lib
TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
case "$(uname -s)" in
  Darwin) LIB="$TARGET_DIR/debug/libclearspeak_mobile_core.dylib" ;;
  *) LIB="$TARGET_DIR/debug/libclearspeak_mobile_core.so" ;;
esac
[ -f "$LIB" ] || { echo "missing $LIB" >&2; exit 1; }

if [ "$MODE" = "--swift-smoke" ]; then
  command -v swiftc >/dev/null || { echo "swiftc not found (install the Xcode Command Line Tools)" >&2; exit 1; }
  TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
  cargo run -q -p clearspeak-mobile-core --no-default-features --example fake_vocab > "$TMP/labels.txt"
  B="$OUT/swift"
  swiftc -O -module-name SmokeTest -I "$B" -Xcc -fmodule-map-file="$B/ClearspeakCoreFFI.modulemap" \
    "$B/ClearspeakCore.swift" "$CRATE/tests/swift/main.swift" \
    -L "$(dirname "$LIB")" -lclearspeak_mobile_core -o "$TMP/smoke"
  DYLD_LIBRARY_PATH="$(dirname "$LIB")" LD_LIBRARY_PATH="$(dirname "$LIB")" \
    "$TMP/smoke" "$ROOT/content" "$TMP/labels.txt"
  exit 0
fi

DEST="$OUT"
if [ "$CHECK" = 1 ]; then DEST="$(mktemp -d)"; trap 'rm -rf "$DEST"' EXIT; fi
rm -rf "$DEST/swift" "$DEST/kotlin"
mkdir -p "$DEST/swift" "$DEST/kotlin"

bindgen() {
  cargo run -q -p clearspeak-mobile-core --features bindgen-cli --bin uniffi-bindgen -- \
    generate --library "$LIB" --crate clearspeak_mobile_core --no-format "$@"
}
bindgen --language swift --out-dir "$DEST/swift"
bindgen --language kotlin --out-dir "$DEST/kotlin"

if [ "$CHECK" = 1 ]; then
  if ! diff -ru "$OUT/swift" "$DEST/swift" || ! diff -ru "$OUT/kotlin" "$DEST/kotlin"; then
    echo "bindings are stale: run scripts/mobile-bindings.sh" >&2
    exit 1
  fi
  echo "bindings up to date"
else
  echo "wrote:"; (cd "$OUT" && find swift kotlin -type f | sort)
fi
