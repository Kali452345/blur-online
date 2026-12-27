#!/usr/bin/env bash
# Verify the relay after deploy/reboot/network change.
set -uo pipefail

BASE=/opt/easytier
ETC=/etc/easytier
fail=0
ok() { printf '[ OK ] %s\n' "$*"; }
bad() { printf '[FAIL] %s\n' "$*"; fail=1; }

printf '== service ==\n'
systemctl is-active --quiet easytier-blur.service && ok "easytier-blur.service active" || bad "easytier-blur.service not active"
systemctl is-enabled --quiet easytier-blur.service && ok "enabled at boot" || bad "not enabled at boot"
systemctl is-active --quiet blur-online-firewall.service && ok "TUN input guard active" || bad "TUN input guard inactive"

printf '== version ==\n'
V="$("$BASE/current/easytier-core" --version 2>/dev/null || true)"
[[ "$V" == *" 2.6.4"* ]] && ok "$V" || bad "unexpected version: ${V:-missing}"

printf '== listeners ==\n'
ss -lntu | grep -qE ':11010\b' && ok "port 11010 is listening" || bad "port 11010 is not listening"
ss -lntu | grep -qE '127\.0\.0\.1(%lo)?:15888\b' && ok "RPC bound to loopback only" || bad "RPC not bound to loopback"
if ss -lntu | grep -E ':15888\b' | grep -qvE '127\.0\.0\.1(%lo)?:15888'; then
  bad "RPC portal is exposed beyond loopback"
fi

printf '== virtual interface ==\n'
ip -br addr show easytier0 2>/dev/null | grep -q '10\.77\.50\.1/24' && ok "easytier0 has 10.77.50.1/24" || bad "easytier0 / 10.77.50.1 missing"

printf '== TUN input guard ==\n'
iptables -w -C INPUT -i easytier0 -j BLURONLINE_TUN 2>/dev/null && ok "INPUT jump present" || bad "INPUT jump missing"
iptables -w -S BLURONLINE_TUN 2>/dev/null | grep -q -- '-j DROP' && ok "non-ICMP host input dropped" || bad "guard chain missing DROP"
iptables -w -t raw -C PREROUTING -i easytier0 ! -p icmp -j DROP 2>/dev/null && ok "overlay cannot reach Docker ports" || bad "overlay can reach Docker ports"

printf '== node status ==\n'
if command -v jq >/dev/null; then
  NODE="$("$BASE/current/easytier-cli" -p 127.0.0.1:15888 -o json node 2>/dev/null)"
  echo "$NODE" | jq -c '{ipv4:.ipv4_addr,hostname:.hostname,version:.version}' 2>/dev/null || bad "easytier-cli node failed"
  PEERS="$("$BASE/current/easytier-cli" -p 127.0.0.1:15888 -o json peer 2>/dev/null | jq '[.[] | select(.cost != "Local")] | length' 2>/dev/null || echo 0)"
  echo "connected peers: ${PEERS:-0}"
else
  "$BASE/current/easytier-cli" -p 127.0.0.1:15888 node 2>/dev/null || bad "easytier-cli node failed"
fi

printf '== resources ==\n'
ps -o pid,rss,%cpu,etime,cmd -C easytier-core 2>/dev/null || true
free -m | sed -n '1,2p'

printf '== recent errors ==\n'
ERRS="$(journalctl -u easytier-blur.service --since '-15 min' -p warning --no-pager 2>/dev/null | tail -10)"
[[ -z "$ERRS" ]] && ok "no warnings/errors in the last 15 minutes" || printf '%s\n' "$ERRS"

printf '== external reachability ==\n'
echo "This host cannot test its own cloud firewall. From a client run:"
echo "  nc -vzu <this server's public address> 11010"

exit "$fail"
