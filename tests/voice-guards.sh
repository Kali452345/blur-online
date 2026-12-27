#!/usr/bin/env bash
# Voice must never start on an unknown peer list, even with the correct IP.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export PATH="$tmp:$PATH" XDG_STATE_HOME="$tmp" BLUR_ONLINE_RUNTIME_DIR="$tmp"
ln -s /bin/true "$tmp/systemctl"
ln -s /bin/true "$tmp/notify-send"
cat > "$tmp/ip" <<'MOCK'
#!/bin/sh
echo "1: easytier0 inet 10.77.50.254/24"
MOCK
cat > "$tmp/easytier-cli" <<'MOCK'
#!/bin/sh
case "$5" in
    node) echo '{"ipv4_addr":"10.77.50.254/24"}' ;;
    peer)
        case "$CHECK" in
            unavailable) exit 1 ;;
            malformed) echo 'invalid' ;;
            wrong_shape) echo '{}' ;;
            conflict) echo '[{"ipv4":"10.77.50.254","cost":"p2p","hostname":"remote"}]' ;;
            ok) echo '[{"ipv4":"10.77.50.254","cost":"Local","hostname":"linux"}]' ;;
        esac ;;
esac
MOCK
cat > "$tmp/mumble" <<'MOCK'
#!/bin/sh
touch "$XDG_STATE_HOME/launched"
MOCK
chmod +x "$tmp/ip" "$tmp/easytier-cli" "$tmp/mumble"
for reason in unavailable malformed wrong_shape conflict; do
    if CHECK="$reason" linux/blur-online voice join >/dev/null 2>&1; then
        echo "Voice allowed on $reason peer list" >&2
        exit 1
    fi
    test ! -e "$tmp/launched"
done
CHECK=ok linux/blur-online voice join >/dev/null
test -e "$tmp/launched"
echo "Voice peer validation passed"
