#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PUBLISH_SCRIPT="$ROOT_DIR/scripts/publish-runtime.sh"

usage() {
  cat <<'EOF'
Usage:
  publish-io-runtime.sh --kind <slack|imap|sim> --version <version> [options]

Required:
  --kind <slack|imap|sim>  IO runtime kind
  --version <version>      Runtime version (example: 0.1.0)

Options:
  --runtime <name>         Override runtime key (defaults: io.slack / io.imap / io.sim)
  --binary <path>          Override binary path (defaults: nodes/io/target/release/io-slack|io-imap|io-sim)
  --dist-root <path>       Dist root (default: /var/lib/fluxbee/dist)
  --set-current            Set current version in manifest
  --sudo                   Use sudo for writes
  --skip-build             Skip cargo build
  -h, --help               Show help
EOF
}

KIND=""
VERSION=""
RUNTIME=""
BINARY=""
DIST_ROOT=""
SET_CURRENT=0
USE_SUDO=0
SKIP_BUILD=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --kind)
      KIND="${2:-}"
      shift 2
      ;;
    --version)
      VERSION="${2:-}"
      shift 2
      ;;
    --runtime)
      RUNTIME="${2:-}"
      shift 2
      ;;
    --binary)
      BINARY="${2:-}"
      shift 2
      ;;
    --dist-root)
      DIST_ROOT="${2:-}"
      shift 2
      ;;
    --set-current)
      SET_CURRENT=1
      shift
      ;;
    --sudo)
      USE_SUDO=1
      shift
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: unknown option: $1" >&2
      usage
      exit 1
      ;;
  esac
done

if [[ -z "$KIND" || -z "$VERSION" ]]; then
  echo "Error: --kind and --version are required" >&2
  usage
  exit 1
fi

case "$KIND" in
  slack)
    default_runtime="io.slack"
    default_binary="$ROOT_DIR/nodes/io/target/release/io-slack"
    build_pkg="io-slack"
    ;;
  imap)
    default_runtime="io.imap"
    default_binary="$ROOT_DIR/nodes/io/target/release/io-imap"
    build_pkg="io-imap"
    ;;
  sim)
    default_runtime="io.sim"
    default_binary="$ROOT_DIR/nodes/io/target/release/io-sim"
    build_pkg="io-sim"
    ;;
  *)
    echo "Error: --kind must be one of: slack, imap, sim" >&2
    exit 1
    ;;
esac

if [[ -z "$RUNTIME" ]]; then
  RUNTIME="$default_runtime"
fi
if [[ -z "$BINARY" ]]; then
  BINARY="$default_binary"
fi

if [[ "$SKIP_BUILD" != "1" ]]; then
  if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: cargo not found (use --skip-build if binary already exists)" >&2
    exit 1
  fi
  (cd "$ROOT_DIR" && cargo build --release --manifest-path nodes/io/Cargo.toml -p "$build_pkg")
fi

BINARY_NAME="$(basename "$BINARY")"

case "$KIND" in
  slack)
    DEFAULT_RUST_LOG="info,io_slack=debug,io_common=debug,fluxbee_sdk=info"
    ;;
  imap)
    DEFAULT_RUST_LOG="info,io_imap=debug,io_mail=debug,io_common=debug,fluxbee_sdk=info"
    ;;
  sim)
    DEFAULT_RUST_LOG="info,io_sim=debug,io_common=debug,fluxbee_sdk=info"
    ;;
  *)
    DEFAULT_RUST_LOG="info,fluxbee_sdk=info"
    ;;
esac

# The start script goes to publish-runtime.sh, which installs it before it writes the manifest.
tmp_start="$(mktemp)"
trap 'rm -f "$tmp_start"' EXIT
cat >"$tmp_start" <<EOF
#!/usr/bin/env bash
set -euo pipefail
if [[ -z "\${RUST_LOG:-}" ]]; then
  export RUST_LOG="$DEFAULT_RUST_LOG"
fi
SCRIPT_DIR="\$(cd "\$(dirname "\${BASH_SOURCE[0]}")" && pwd)"
exec "\$SCRIPT_DIR/$BINARY_NAME" "\$@"
EOF

cmd=(bash "$PUBLISH_SCRIPT" --runtime "$RUNTIME" --version "$VERSION" --binary "$BINARY"
  --start-script "$tmp_start")
if [[ -n "$DIST_ROOT" ]]; then
  cmd+=(--dist-root "$DIST_ROOT")
fi
if [[ "$SET_CURRENT" == "1" ]]; then
  cmd+=(--set-current)
fi
if [[ "$USE_SUDO" == "1" ]]; then
  cmd+=(--sudo)
fi

"${cmd[@]}"

echo "Configured IO start.sh default RUST_LOG: $DEFAULT_RUST_LOG"
