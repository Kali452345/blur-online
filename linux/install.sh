#!/usr/bin/env bash
# Install the native Linux side of Blur Online.
#
#   sudo ./linux/install.sh
#
# Installs the pinned EasyTier 2.6.4 binaries, a hardened systemd service, the
# network secret, and a one-button desktop entry. The secret is read from the
# repository's .secrets/network.env (or prompted for) and is never printed.
set -euo pipefail

[[ ${EUID} -eq 0 ]] || { echo "Run as root: sudo $0" >&2; exit 1; }

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$REPO/third-party/dist/linux/easytier-linux-x86_64"
ETC=/etc/blur-online
OPT=/opt/blur-online
RUNTIME="$OPT/runtime/2.6.4"
UNIT=/etc/systemd/system/blur-online.service
POLKIT=/etc/polkit-1/rules.d/50-blur-online.rules
HOSTNAME="blur-linux-$(hostname -s | tr '[:upper:]' '[:lower:]' | tr -cd 'a-z0-9-')"
[[ "$HOSTNAME" != "blur-linux-" ]] || HOSTNAME="blur-linux"

die() { echo "error: $*" >&2; exit 1; }

[[ -x "$SRC/easytier-core" ]] || die "missing $SRC/easytier-core; run scripts/fetch-third-party.sh first"
[[ -x "$SRC/easytier-cli" ]] || die "missing $SRC/easytier-cli"
"$SRC/easytier-core" --version 2>&1 | grep -q '2\.6\.4' || die "unexpected EasyTier version (want 2.6.4)"
command -v systemctl >/dev/null || die "systemd is required"
command -v ip >/dev/null || die "iproute2 (ip) is required"
[[ -e /dev/net/tun ]] || die "/dev/net/tun is missing; enable TUN on this host"

secret=""
if [[ -f "$REPO/.secrets/network.env" ]]; then
    secret="$(sed -n 's/^ET_NETWORK_SECRET=//p' "$REPO/.secrets/network.env" | head -n1 | tr -d '\r')"
    secret="${secret#\"}"; secret="${secret%\"}"
    secret="${secret#\'}"; secret="${secret%\'}"
else
    read -r -s -p "EasyTier network secret: " secret
    echo
fi
[[ -n "$secret" ]] || die "no network secret found (expected $REPO/.secrets/network.env)"

server=""
if [[ -f "$REPO/.secrets/network.env" ]]; then
    server="$(sed -n 's/^BLURONLINE_SERVER_HOST=//p' "$REPO/.secrets/network.env" | head -n1 | tr -d '\r"'"'"' ')"
fi
[[ -n "$server" ]] || read -r -p "Relay address (IP or hostname): " server
[[ "$server" =~ ^[A-Za-z0-9.-]+$ ]] || die "invalid relay address"

install -d -m 0755 "$OPT" "$RUNTIME" "$ETC" /usr/local/lib/blur-online
install -m 0755 "$SRC/easytier-core" "$RUNTIME/easytier-core"
install -m 0755 "$SRC/easytier-cli" "$RUNTIME/easytier-cli"
install -m 0755 "$REPO/linux/blur-online" /usr/local/bin/blur-online
install -m 0755 "$REPO/linux/blur-online-broadcast" /usr/local/lib/blur-online/blur-online-broadcast
if [[ -x "$REPO/dist/blur-online-voice" ]]; then
    install -m 0755 "$REPO/dist/blur-online-voice" /usr/local/lib/blur-online/blur-online-voice
else
    echo "Voice binary missing. Build it as your desktop user with scripts/build-linux-voice.sh."
fi
# Replaced by blur-online-broadcast: its random request ID never matched a
# query Blur had sent, so Blur ignored the answers.
rm -f /usr/local/lib/blur-online/blur-online-nudge.py
install -m 0755 "$REPO/linux/blur-online-netwatch" /usr/local/lib/blur-online/blur-online-netwatch

umask 077
printf 'ET_NETWORK_SECRET=%s\n' "$secret" > "$ETC/secret.env"
chown root:root "$ETC/secret.env"
chmod 0600 "$ETC/secret.env"

if ! id -u blurtunnel >/dev/null 2>&1; then
    useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin blurtunnel
fi

sed "s/@HOSTNAME@/$HOSTNAME/g; s/@SERVER@/$server/g" "$REPO/linux/blur-online.service.in" > "$UNIT"
chmod 0644 "$UNIT"
install -m 0644 "$REPO/linux/blur-online-netwatch.service" /etc/systemd/system/blur-online-netwatch.service
install -m 0644 "$REPO/linux/blur-online-netwatch.timer" /etc/systemd/system/blur-online-netwatch.timer

install -d -m 0755 /etc/polkit-1/rules.d
cat > "$POLKIT" <<'EOF'
// Let desktop administrators start/stop only the Blur Online tunnel without a
// password prompt. Other units still require normal authentication.
polkit.addRule(function(action, subject) {
    if (action.id == "org.freedesktop.systemd1.manage-units" &&
        action.lookup("unit") == "blur-online.service" &&
        (subject.isInGroup("wheel") || subject.isInGroup("sudo"))) {
        return polkit.Result.YES;
    }
});
EOF
chmod 0644 "$POLKIT"

if [[ -f "$REPO/linux/blur-online.png" ]]; then
    install -d -m 0755 /usr/share/icons/hicolor/256x256/apps
    install -m 0644 "$REPO/linux/blur-online.png" /usr/share/icons/hicolor/256x256/apps/blur-online.png
fi
install -m 0644 "$REPO/linux/blur-online.desktop" /usr/share/applications/blur-online.desktop
command -v update-desktop-database >/dev/null && update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -f /usr/share/icons/hicolor >/dev/null 2>&1 || true

systemctl daemon-reload
systemctl enable blur-online.service
# Always restart: `enable --now` leaves an already running unit untouched, so an
# upgrade would keep the old ExecStart (for example DHCP instead of .254).
systemctl restart blur-online.service
systemctl enable --now blur-online-netwatch.timer

echo
echo "Installed. Tunnel service: blur-online.service"
echo "Network watcher: blur-online-netwatch.timer (restarts the tunnel on Wi-Fi changes)"
/usr/local/bin/blur-online status || true
echo
echo "Desktop: 'Blur Online Tunnel' (click to toggle on/off)."
echo "Terminal: blur-online on | off | toggle | status | lobby | voice"
echo "Windows PC should host; Linux joins. If the lobby is missing, run: blur-online lobby"
echo "(lobby checks that Blur's LAN search goes through the tunnel)"
