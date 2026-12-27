#!/usr/bin/env bash
# Build BlurOnline.exe on Linux with the x86_64-pc-windows-gnu target.
#
#   ./scripts/build-client.sh [--debug]
#
# Requirements:
#   * Rust with the x86_64-pc-windows-gnu target
#   * A mingw-w64 cross toolchain (default: ~/.local/xwin/x86_64-w64-mingw32-cross)
#   * packaging/runtime.zip + runtime-manifest.json (packaging/build-runtime.sh)
#   * .secrets/network.env with ET_NETWORK_SECRET=... and
#     BLURONLINE_SERVER_HOST=<relay address>
#
# The network secret is injected at compile time. It never appears in the
# repository and must never be written to logs or documentation.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
toolchain="${MINGW_PREFIX:-$HOME/.local/xwin/x86_64-w64-mingw32-cross}"
target="x86_64-pc-windows-gnu"
profile="release"
cargo_flags=()

if [[ "${1:-}" == "--debug" ]]; then
  profile="debug"
fi

[[ -d "$toolchain/bin" ]] || { echo "mingw toolchain not found: $toolchain" >&2; exit 1; }
[[ -f "$root/packaging/runtime.zip" ]] || { echo "run packaging/build-runtime.sh first" >&2; exit 1; }
[[ -f "$root/.secrets/network.env" ]] || { echo "missing .secrets/network.env" >&2; exit 1; }

# shellcheck disable=SC1091
set -a
source "$root/.secrets/network.env"
set +a

export BLURONLINE_SERVER_HOST="${BLURONLINE_SERVER_HOST:?BLURONLINE_SERVER_HOST missing from .secrets/network.env}"
export BLURONLINE_SERVER_PORT="${BLURONLINE_SERVER_PORT:-11010}"
export BLURONLINE_NETWORK_NAME="${BLURONLINE_NETWORK_NAME:-blur-online}"
export BLURONLINE_NETWORK_SECRET="${ET_NETWORK_SECRET:?ET_NETWORK_SECRET missing from .secrets/network.env}"
export BLURONLINE_RELAY_HOSTNAME="${BLURONLINE_RELAY_HOSTNAME:-blur-relay}"

export PATH="$toolchain/bin:$PATH"
export CC_x86_64_pc_windows_gnu="$toolchain/bin/x86_64-w64-mingw32-gcc"
export CXX_x86_64_pc_windows_gnu="$toolchain/bin/x86_64-w64-mingw32-g++"
export AR_x86_64_pc_windows_gnu="$toolchain/bin/x86_64-w64-mingw32-ar"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$CC_x86_64_pc_windows_gnu"
export WINDRES="$toolchain/bin/x86_64-w64-mingw32-windres"
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,--no-insert-timestamp"

cd "$root/client"
cargo build --profile "$profile" --target "$target" "${cargo_flags[@]}" -p blur-online

out="$root/client/target/$target/$profile/BlurOnline.exe"
[[ -f "$out" ]] || { echo "build finished without producing $out" >&2; exit 1; }
"$root/scripts/voice-notices.sh"
sha256sum "$out"
ls -lh "$out"
