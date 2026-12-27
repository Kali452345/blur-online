#!/usr/bin/env bash
# Remove the Linux Blur Online tunnel. The Windows launcher and the game are
# untouched. Run as root: sudo ./linux/uninstall.sh
set -euo pipefail

[[ ${EUID} -eq 0 ]] || { echo "Run as root: sudo $0" >&2; exit 1; }

systemctl disable --now blur-online.service >/dev/null 2>&1 || true
systemctl disable --now blur-online-netwatch.timer >/dev/null 2>&1 || true
rm -f /etc/systemd/system/blur-online.service
rm -f /etc/systemd/system/blur-online-netwatch.service
rm -f /etc/systemd/system/blur-online-netwatch.timer
rm -f /run/blur-online-net.state
rm -f /run/blur-online-net.pending
systemctl daemon-reload
systemctl reset-failed blur-online.service >/dev/null 2>&1 || true

rm -f /etc/polkit-1/rules.d/50-blur-online.rules
rm -f /usr/local/bin/blur-online
rm -rf /usr/local/lib/blur-online
rm -rf /opt/blur-online
rm -rf /etc/blur-online
rm -rf /var/log/blur-online
rm -rf /var/lib/blur-online
rm -f /usr/share/applications/blur-online.desktop
rm -f /usr/share/icons/hicolor/256x256/apps/blur-online.png

if id -u blurtunnel >/dev/null 2>&1; then
    userdel blurtunnel >/dev/null 2>&1 || true
fi

command -v update-desktop-database >/dev/null && update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -f /usr/share/icons/hicolor >/dev/null 2>&1 || true

echo "Removed the Linux tunnel, service, credentials and desktop entry."
echo "Blur and Lutris were not modified."
