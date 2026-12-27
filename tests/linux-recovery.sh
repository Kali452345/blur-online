#!/usr/bin/env bash
# No privileges, service changes or live EasyTier instance required.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export PATH="$tmp:$PATH" BLUR_ONLINE_NET_STATE="$tmp/state" BLUR_ONLINE_NET_PENDING="$tmp/pending"
export BLUR_ONLINE_BROADCAST="$tmp/unused" BLUR_ONLINE_ROUTE_GET="cat $tmp/route"
export BLUR_ONLINE_RUNTIME_DIR="$tmp" XDG_STATE_HOME="$tmp"
cat > "$tmp/systemctl" <<'MOCK'
#!/bin/sh
if [ "$1" = try-restart ]; then
    echo restart >> "$XDG_STATE_HOME/events"
    test ! -e "$XDG_STATE_HOME/fail"
fi
MOCK
for utility in logger notify-send; do
    ln -s /bin/true "$tmp/$utility"
done
chmod +x "$tmp/systemctl"
poll() {
    echo "default dev ${2:-wlan0} src $1" > "$tmp/route"
    linux/blur-online-netwatch
}
poll 192.168.1.2
poll 192.168.1.2
for bad in '169.254.1.1' '' '10.0.0.2 tun0'; do
    poll 192.168.2.3
    poll $bad '' 2>/dev/null || exit 1
    [[ ! -e "$tmp/pending" && ! -e "$tmp/events" ]]
done
touch "$tmp/fail"
poll 192.168.2.3
if poll 192.168.2.3; then exit 1; fi
[[ $(cat "$tmp/state") == 192.168.1.2 ]]
rm "$tmp/fail"
poll 192.168.2.3
poll 192.168.2.3
poll 192.168.2.3
[[ $(cat "$tmp/state") == 192.168.2.3 && $(wc -l < "$tmp/events") == 2 ]]
echo "Wi-Fi recovery passed"
