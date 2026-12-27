#!/usr/bin/env bash
# Isolated two-node EasyTier lab. No relay access or audio hardware.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1:-} != --lab ]]; then
    (cd client && cargo build --release --locked -p blur-voice --example check_pair --example check_recovery --example check_crowd)
    exec unshare --user --map-root-user --net bash tests/voice-native.sh --lab
fi
[[ $(readlink /proc/self/ns/net) != "$(readlink /proc/1/ns/net)" ]] || exit 1
export PATH="$PWD/third-party/dist/linux/easytier-linux-x86_64:$PATH"
probe="$PWD/client/target/release/examples/check_pair"
tmp=$(mktemp -d)
cd "$tmp"
pids=()
finish() {
    for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done
    wait || true
    rmdir "$tmp" 2>/dev/null || true
}
trap finish EXIT
ip link set lo up
for n in 2 3 254; do ip addr add "10.77.50.$n/32" dev lo; done
"$(dirname "$probe")/check_recovery"
for n in 2 3 254; do ip addr del "10.77.50.$n/32" dev lo; done
for n in {2..254}; do ip addr add "10.77.50.$n/32" dev lo; done
"$(dirname "$probe")/check_crowd"
for n in {2..254}; do ip addr del "10.77.50.$n/32" dev lo; done
unshare -n sleep 60 & remote=$!
pids+=("$remote")
peer(){ nsenter -t "$remote" -n "$@"; }
for _ in {1..50}; do
    [[ $(readlink /proc/"$remote"/ns/net) != "$(readlink /proc/self/ns/net)" ]] && break
    sleep .05
done
ip link add veth0 type veth peer name veth1 netns "$remote"
ip addr add 192.0.2.1/24 dev veth0
ip link set veth0 up
peer ip link set lo up
peer ip addr add 192.0.2.2/24 dev veth1
peer ip link set veth1 up
args=(easytier-core --network-name voice-lab --private-mode true --dhcp false --rpc-portal 127.0.0.1:15889 --dev-name easytier0 --disable-upnp true --listeners udp://0.0.0.0:11010)
export ET_NETWORK_SECRET="$(openssl rand -hex 32)"
"${args[@]}" --ipv4 10.77.50.254/24 --hostname voice-linux >/dev/null 2>&1 &
pids+=("$!")
sleep .4
nsenter -t "$remote" -n "${args[@]}" --ipv4 10.77.50.2/24 --hostname friend --peers udp://192.0.2.1:11010 >/dev/null 2>&1 &
pids+=("$!")
unset ET_NETWORK_SECRET
for _ in {1..20}; do
    if peer ping -qc1 -W1 10.77.50.254 >/dev/null 2>&1; then break; fi
    sleep .2
done
peer ping -qc1 -W1 10.77.50.254 >/dev/null
"$probe" 10.77.50.254 stranger & a=$!
pids+=("$a")
peer "$probe" 10.77.50.2 2>/dev/null && { echo "different codes joined" >&2; exit 1; }
wait "$a"
"$probe" 10.77.50.254 & a=$!
pids+=("$a")
peer "$probe" 10.77.50.2
wait "$a"
