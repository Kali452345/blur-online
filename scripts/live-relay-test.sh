#!/usr/bin/env bash
# Join the live relay as a short-lived no-TUN client and save its status JSON.
set -euo pipefail
cd "$(dirname "$0")/.."

# Private and unpredictable: other users must not read or pre-create it.
umask 077
out="$(mktemp -d "${TMPDIR:-/tmp}/blur-relay-test.XXXXXX")"
pid=""
cleanup() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
}
trap cleanup EXIT

command -v jq >/dev/null || { echo "jq is required" >&2; exit 1; }
set -a
source .secrets/network.env
set +a
relay="${BLURONLINE_SERVER_HOST:?BLURONLINE_SERVER_HOST missing from .secrets/network.env}"
ET="${ET_DIR:-third-party/dist/linux/easytier-linux-x86_64}"
# No listener: port 11010 may belong to the installed blur-online service.
"$ET/easytier-core" \
  --network-name blur-online --no-tun true -i 10.77.50.9 \
  --peers "udp://$relay:11010" "tcp://$relay:11010" \
  --no-listener \
  --rpc-portal 127.0.0.1:15999 --rpc-portal-whitelist 127.0.0.0/8,::1/128 \
  --private-mode true --relay-network-whitelist blur-online \
  --latency-first true --hostname blur-client-test \
  --console-log-level warn \
  > "$out/console.log" 2>&1 &
pid=$!
sleep "${ET_WAIT:-12}"

cli() { "$ET/easytier-cli" -p 127.0.0.1:15999 -o json "$1" 2>>"$out/cli.err"; }
# `node` embeds the network secret in its config dump. Keep known fields only,
# and never let the full JSON reach the disk.
cli node | jq '{ipv4_addr, hostname, version}' > "$out/node.json" || true
cli peer > "$out/peer.json" || true
cli stats > "$out/stats.json" || true
echo "Results: $out"
jq -e 'any(.[]; .hostname == "blur-relay")' "$out/peer.json" >/dev/null 2>&1 \
  || { echo "The relay is not in the peer list" >&2; exit 1; }
echo "Relay connected"
