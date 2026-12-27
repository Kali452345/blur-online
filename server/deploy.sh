#!/usr/bin/env bash
# Idempotent deploy/upgrade for the Blur Online EasyTier relay.
# Run as root on the relay host:  sudo ./deploy.sh [version] [sha256]
set -euo pipefail

VERSION="${1:-2.6.4}"
# The pinned hash depends on the CPU. An explicit second argument must be the
# hash of the zip for this server's CPU.
case "$(uname -m)" in
  x86_64)  ARCH=x86_64;  PINNED=61b659eaedba658fa66fe47d17e1426cdd77e5d02fa15fed447bb4357c09dfd6 ;;
  aarch64) ARCH=aarch64; PINNED=f533ec25a7ea714e09f645615012200278058525795cc3bb690ff011aec1a70f ;;
  *) echo "ERROR: unsupported CPU: $(uname -m)" >&2; exit 1 ;;
esac
SHA256_ZIP="${2:-$PINNED}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CONFIG_DIR="$SCRIPT_DIR/config"
UNIT_DIR="$SCRIPT_DIR/systemd"

BASE=/opt/easytier
ETC=/etc/easytier
STATE=/var/lib/easytier
LOG=/var/log/easytier
RELEASE_DIR="$BASE/releases/$VERSION"
URL="https://github.com/EasyTier/EasyTier/releases/download/v${VERSION}/easytier-linux-${ARCH}-v${VERSION}.zip"

log() { printf '==> %s\n' "$*"; }
die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }

[[ ${EUID} -eq 0 ]] || die "run as root"
command -v systemctl >/dev/null || die "systemd is required"
[[ -e /dev/net/tun ]] || die "/dev/net/tun is missing; enable TUN on this host"
command -v openssl >/dev/null || die "openssl is required to generate the network secret"
command -v curl >/dev/null || die "curl is required to download EasyTier"
command -v unzip >/dev/null || command -v python3 >/dev/null || die "unzip or python3 is required to unpack EasyTier"
command -v iptables >/dev/null || die "iptables is required for the TUN input guard"

# Refuse to stomp on an unrelated listener on 11010.
if ss -lntu 2>/dev/null | awk 'NR>1 {print $5}' | grep -qE '(^|:|\])11010$'; then
  if ! systemctl is-active --quiet easytier-blur.service 2>/dev/null; then
    ss -lntup 2>/dev/null | grep -E ':11010\b' >&2 || true
    die "port 11010 is already in use by another service; choose an alternative port in server/config/easytier.env and update the client config accordingly"
  fi
fi

log "Installing EasyTier v${VERSION}"
mkdir -p "$BASE/releases" "$ETC/backups" "$STATE" "$LOG"

STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
BACKUP="$ETC/backups/$STAMP"
if [[ -f "$ETC/easytier.env" || -f "$ETC/secret.env" || -f /etc/systemd/system/easytier-blur.service ]]; then
  mkdir -p "$BACKUP"
  cp -a "$ETC/easytier.env" "$ETC/secret.env" "$BACKUP"/ 2>/dev/null || true
  cp -a /etc/systemd/system/easytier-blur.service /etc/systemd/system/blur-online-firewall.service "$BACKUP"/ 2>/dev/null || true
  log "Backed up existing configuration to $BACKUP"
fi

if ! id easytier >/dev/null 2>&1; then
  useradd --system --user-group --home-dir "$STATE" --create-home \
    --shell /usr/sbin/nologin easytier
fi
chown -R easytier:easytier "$STATE" "$LOG"
chmod 750 "$STATE" "$LOG"

TMP_ZIP="$(mktemp /tmp/easytier-${VERSION}.XXXXXX.zip)"
STAGE=""
trap 'rm -rf "$TMP_ZIP" ${STAGE:+"$STAGE"}' EXIT
log "Downloading $URL"
curl -fsSL --retry 3 --connect-timeout 20 -o "$TMP_ZIP" "$URL"
echo "${SHA256_ZIP}  ${TMP_ZIP}" | sha256sum -c - >/dev/null || die "SHA256 mismatch for EasyTier v${VERSION}"
log "SHA256 verified"

# Prepare the release in full before touching the live one. A failure up to the
# swap leaves the running relay as it was.
STAGE="$(mktemp -d "$BASE/.stage.XXXXXX")"
if command -v unzip >/dev/null; then
  unzip -q "$TMP_ZIP" -d "$STAGE/zip"
else
  python3 -m zipfile -e "$TMP_ZIP" "$STAGE/zip"
fi
install -d -m 0755 "$STAGE/release"
install -m 0755 "$STAGE/zip/easytier-linux-${ARCH}/easytier-core" "$STAGE/release/easytier-core"
install -m 0755 "$STAGE/zip/easytier-linux-${ARCH}/easytier-cli" "$STAGE/release/easytier-cli"
"$STAGE/release/easytier-core" --version >/dev/null || die "the downloaded EasyTier does not run on this host"

if cmp -s "$STAGE/release/easytier-core" "$RELEASE_DIR/easytier-core" \
  && cmp -s "$STAGE/release/easytier-cli" "$RELEASE_DIR/easytier-cli"; then
  log "Release $VERSION is already installed"
else
  if [[ -e "$RELEASE_DIR" ]]; then
    mv -T "$RELEASE_DIR" "$STAGE/old"
  fi
  mv -T "$STAGE/release" "$RELEASE_DIR"
fi

# Redeploying the active version must not make rollback point at itself.
if [[ -L "$BASE/current" ]]; then
  ACTIVE="$(readlink -f "$BASE/current")"
  if [[ "$ACTIVE" != "$(readlink -f "$RELEASE_DIR")" ]]; then
    printf '%s\n' "$ACTIVE" > "$BASE/previous-release"
  elif [[ "$(cat "$BASE/previous-release" 2>/dev/null)" == "$ACTIVE" ]]; then
    # Left behind by an older version of this script.
    rm -f "$BASE/previous-release"
  fi
fi
ln -sfn "$RELEASE_DIR" "$BASE/current.new"
mv -Tf "$BASE/current.new" "$BASE/current"

install -m 0750 "$CONFIG_DIR/blur-online-firewall.sh" /usr/local/sbin/blur-online-firewall.sh
install -m 0640 -g easytier "$CONFIG_DIR/easytier.env" "$ETC/easytier.env"

if [[ ! -s "$ETC/secret.env" ]]; then
  umask 077
  printf 'ET_NETWORK_SECRET=%s\n' "$(openssl rand -base64 32)" > "$ETC/secret.env"
  log "Generated new 256-bit network secret at $ETC/secret.env"
else
  log "Keeping existing network secret"
fi
chown root:root "$ETC/secret.env"
chmod 0600 "$ETC/secret.env"

install -m 0644 "$UNIT_DIR/easytier-blur.service" /etc/systemd/system/easytier-blur.service
install -m 0644 "$UNIT_DIR/blur-online-firewall.service" /etc/systemd/system/blur-online-firewall.service
systemctl daemon-reload
systemctl enable blur-online-firewall.service easytier-blur.service >/dev/null
systemctl restart blur-online-firewall.service
systemctl restart easytier-blur.service

sleep 3
systemctl is-active --quiet blur-online-firewall.service || die "firewall unit failed"
systemctl is-active --quiet easytier-blur.service || { journalctl -u easytier-blur.service -n 40 --no-pager >&2; die "easytier service failed"; }

log "EasyTier $(/opt/easytier/current/easytier-core --version) is running"
log "RPC (local only): 127.0.0.1:15888"
log "Network secret is in $ETC/secret.env (never commit or paste it)"
log "Next: open UDP 11010 and TCP 11010 inbound in your cloud firewall, then run health-check.sh"
