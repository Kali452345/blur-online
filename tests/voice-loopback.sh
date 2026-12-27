#!/usr/bin/env bash
# Exercise the Linux host command without contacting EasyTier or a live room.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
cleanup() {
    if [[ -n "${pid:-}" ]]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" || true
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT
export XDG_STATE_HOME="$tmp" PATH="$tmp:$PATH" BLUR_ONLINE_RUNTIME_DIR="$tmp"
sed 's/10\.77\.50\.254/127.0.0.1/g;s/easytier0/lo/g' linux/blur-online > "$tmp/helper"
cat > "$tmp/systemctl" <<'MOCK'
#!/bin/sh
test ! -e "$XDG_STATE_HOME/tunnel-off"
MOCK
chmod +x "$tmp/systemctl"
ln -s /bin/true "$tmp/notify-send"
cat > "$tmp/easytier-cli" <<'MOCK'
#!/bin/sh
case "$5" in
node) echo '{"ipv4_addr":"127.0.0.1/8"}' ;;
peer) echo '[]' ;;
esac
MOCK
chmod +x "$tmp/easytier-cli"
bash "$tmp/helper" voice host > "$tmp/server.log" 2>&1 &
pid=$!
python3 - "$tmp/blur-online/voice/voice.crt" <<'PY'
import socket
import ssl
import struct
import sys
import time

def send(sock, kind, data):
    sock.sendall(struct.pack("!HI", kind, len(data)) + data)

def read(sock, n):
    data = bytearray()
    while len(data) < n:
        part = sock.recv(n - len(data))
        if not part:
            raise EOFError
        data.extend(part)
    return data

def receive(sock, target):
    while True:
        kind, size = struct.unpack("!HI", read(sock, 6))
        data = read(sock, size)
        if kind == 4:
            raise RuntimeError("Voice server rejected the client")
        if kind == target:
            return data

def join(name):
    ctx = ssl.create_default_context(cafile=sys.argv[1])
    sock = socket.create_connection(("127.0.0.1", 64738), timeout=3)
    client = ctx.wrap_socket(sock, server_hostname="127.0.0.1")
    # Mumble 1.4 Version and Authenticate (username and Opus capability).
    send(client, 0, b"\x08\x80\x88\x04")
    send(client, 2, b"\x0a" + bytes([len(name)]) + name + b"\x28\x01")
    receive(client, 5)  # ServerSync
    return client

for attempt in range(100):
    try:
        alice = join(b"Alice")
        break
    except (FileNotFoundError, ConnectionRefusedError):
        time.sleep(0.1)
else:
    raise RuntimeError("Mumble server did not start")

with alice, join(b"Bob") as bob:
    for src, dst in [(alice, bob), (bob, alice)]:
        # Opus silence sent via Mumble's TCP fallback. The server inserts
        # the speaker's session ID before the sequence number.
        silence = b"\x03\xf8\xff\xfe"
        send(src, 1, b"\x80\x01" + silence)
        if not receive(dst, 1).endswith(silence):
            raise RuntimeError("Unexpected voice payload")
print("Two clients exchanged silent Opus frames over TLS")
PY

# The listener must disappear even if an address survives a service stop.
touch "$tmp/tunnel-off"
for _ in {1..50}; do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    sleep .1
done
if kill -0 "$pid" 2>/dev/null; then
    echo "Room survived tunnel stop" >&2
    exit 1
fi
wait "$pid" || true
pid=""
python3 - <<'PY'
import socket
for kind in (socket.SOCK_DGRAM, socket.SOCK_STREAM):
    with socket.socket(socket.AF_INET,kind) as probe:
        probe.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
        probe.bind(("127.0.0.1",64738))
print("Legacy voice listener closed on tunnel stop")
PY
