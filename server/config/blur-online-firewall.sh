#!/usr/bin/env bash
# Narrow INPUT guard for the EasyTier TUN interface.
#
# The relay node has 10.77.50.1/24 on its TUN so clients can use EasyTier's
# built-in DHCP allocator. That address must not expose services that happen to
# listen on 0.0.0.0 (sshd, the user's web apps, ...). Relayed game traffic is
# forwarded in userspace and never traverses this path, so dropping host-bound
# input on the TUN is safe. ICMP stays allowed for diagnostics.
#
# Docker publishes ports by rewriting the destination before INPUT is reached,
# and re-inserts its FORWARD rules whenever it restarts. The raw table comes
# before both, so the same traffic is dropped there too. Some clouds (Oracle) ship a
# final REJECT rule in INPUT; the relay's own port is opened ahead of it.
set -euo pipefail

IFACE="${ET_DEV_NAME:-easytier0}"
CHAIN="BLURONLINE_TUN"
PORT=11010

ensure() { iptables -w -C "$@" 2>/dev/null || iptables -w -I "$@"; }
remove() { iptables -w -D "$@" 2>/dev/null || true; }

up() {
  iptables -w -N "$CHAIN" 2>/dev/null || true
  iptables -w -F "$CHAIN"
  iptables -w -A "$CHAIN" -p icmp -j ACCEPT
  iptables -w -A "$CHAIN" -j DROP
  if ! iptables -w -C INPUT -i "$IFACE" -j "$CHAIN" 2>/dev/null; then
    iptables -w -I INPUT 1 -i "$IFACE" -j "$CHAIN"
  fi
  iptables -w -t raw -C PREROUTING -i "$IFACE" ! -p icmp -j DROP 2>/dev/null \
    || iptables -w -t raw -I PREROUTING -i "$IFACE" ! -p icmp -j DROP
  # Not on the overlay itself, whatever the rule order.
  ensure INPUT ! -i "$IFACE" -p udp --dport "$PORT" -j ACCEPT
  ensure INPUT ! -i "$IFACE" -p tcp --dport "$PORT" -j ACCEPT
}

down() {
  iptables -w -t raw -D PREROUTING -i "$IFACE" ! -p icmp -j DROP 2>/dev/null || true
  remove INPUT ! -i "$IFACE" -p udp --dport "$PORT" -j ACCEPT
  remove INPUT ! -i "$IFACE" -p tcp --dport "$PORT" -j ACCEPT
  iptables -w -D INPUT -i "$IFACE" -j "$CHAIN" 2>/dev/null || true
  iptables -w -F "$CHAIN" 2>/dev/null || true
  iptables -w -X "$CHAIN" 2>/dev/null || true
}

case "${1:-}" in
  up) up ;;
  down) down ;;
  *) echo "usage: $0 up|down" >&2; exit 2 ;;
esac
