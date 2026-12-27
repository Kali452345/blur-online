# Security

This is a shared game network, not a zero-trust platform. The
goal is to keep the relay host and the players' PCs safer than a typical
"just open a port" LAN tunnel, without pretending it is enterprise-grade.

## What is protected

| Item | Protection |
| --- | --- |
| Blur traffic between players | EasyTier encryption (AES-GCM, upstream default) |
| Network membership | 256-bit network secret; wrong-secret nodes are isolated |
| Relay host services | overlay input dropped except ICMP (`BLURONLINE_TUN` chain) |
| Relay management | RPC bound to `127.0.0.1:15888`, whitelist `127.0.0.0/8,::1/128` |
| Relay abuse from leaked key | private mode, relay whitelist `blur-online`, per-instance 5 MB/s cap |
| Windows firewall | program-scoped rules; Blur may only receive UDP from `10.77.50.0/24` |
| Logs | network secret redacted before any line is stored or shown |
| Server credentials | `secret.env` is `0600 root:root`; the service reads it via systemd |
| Cleanup | uninstall removes only Blur Online's rules, runtime, logs and the WinDivert service if we created it |

## What the secret does and does not do

The secret is **embedded in `BlurOnline.exe`** so no one has to type it. That
means:

* anyone who obtains the executable can join the network;
* the secret is recoverable by anyone who inspects the binary;
* the public release is therefore an **open network**: treat everyone on it as
  a stranger. They can see your PC name and overlay address and join your
  lobby. Voice needs your room code; a short or obvious code can be guessed;
* rotating the secret on the server and rebuilding cuts off old copies. For a
  private network, run your own relay, build with its key and do not publish
  that build.

The secret authenticates membership. It does not give access to the relay
host's files, services, SSH, cloud metadata or the internet. Those paths are
blocked by the unit's capabilities and the TUN guard.

## Elevation

`BlurOnline.exe` requests administrator rights through its manifest because
creating a TUN adapter and loading the WinDivert driver require them. It does
**not**:

* disable Windows Defender, the firewall, driver signature enforcement or UAC;
* install services other than WinDivert's own driver (created by the driver
  itself; removed on uninstall if it did not exist before);
* add a scheduled task or startup entry;
* modify Blur or its files.

The executable is unsigned, so SmartScreen shows a warning. Verify the SHA256
published next to the build before running it. In Settings → Cleanup the user
can remove everything the app created.

## Threat model

In scope:

* a stranger finding the relay port and trying to join without the secret;
* a member trying to reach the relay host's services over the overlay;
* accidental exposure of the host's private LAN or cloud metadata;
* credential leakage through logs or screenshots.

Out of scope:

* a member who already has the secret and abuses the LAN (they are a friend
  with admin rights on their own PC);
* a compromised player PC or a malicious game;
* state-level traffic analysis;
* Blur's own peer-to-peer/online infrastructure (the LAN mode does not use it,
  but the game may still contact its own services when launched).

## Server-side hardening in place

* dedicated `easytier` system user, no shell, own `/var/lib/easytier`;
* `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp`,
  `ProtectKernelTunables/Modules/ControlGroups`, `RestrictSUIDSGID`,
  `LockPersonality`;
* only `CAP_NET_ADMIN` and `CAP_NET_BIND_SERVICE`;
* `DevicePolicy=closed` with only `/dev/net/tun`;
* no Docker, no privileged container, no host network changes beyond the unit;
* `iptables` guard installed as its own oneshot service, required by the relay;
* the relay has no exit-node, no proxied subnets, no UPnP.

## Client-side hardening

* runtime extracted to `C:\Program Files\Blur Online\runtime\2.6.4`, which only
  administrators can write, and verified against an embedded SHA256 manifest
  at every start; zip entries are checked for path traversal;
* EasyTier runs in a job object, so Windows ends it if the launcher crashes;
* single-instance mutex prevents two tunnels competing for ports/adapters;
* firewall rules are deleted and re-created, never accumulated;
* easyTier's config dump (which contains the secret) is never written to the
  launcher log; `easytier-cli` JSON is parsed but never logged;
* settings contain paths and preferences only, no credentials;
* "Copy diagnostics" emits endpoint, IPs, NAT type and counters — no secret.

## Linux helper

* The network secret lives in `/etc/blur-online/secret.env` (`0600 root:root`)
  and is read by systemd; it is not embedded in the Linux helper.
* The service runs as `blurtunnel` with only `CAP_NET_ADMIN` and
  `CAP_NET_BIND_SERVICE`, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp`,
  and `/dev/net/tun` as its only device.
* `blur-online status` filters the RPC JSON and prints only address/peer
  summary. The raw `node` JSON (which contains the secret) is never shown.
* While the tunnel runs, `255.255.255.255/32` is routed to `easytier0`, so
  every program's *limited* broadcasts (not subnet broadcasts, not DHCP) go to
  the overlay peers instead of the home LAN. The route is removed with the
  tunnel. `blur-online lobby` re-adds it through `pkexec` if it is missing; it
  sends no packets itself.
* On Windows the launcher may disable (never delete) Windows Firewall Block
  rules for Blur.exe, only after the player clicks **Allow Blur** in
  Diagnostics. They can be re-enabled in Windows Defender Firewall.
* The polkit rule allows only members of `wheel`/`sudo` to start/stop the
  `blur-online.service` unit without a prompt. Other units still prompt.

## Voice chat

Only enable voice in a trusted group. A voice session spans the private
network, including people outside your current game. The separate voice
handshake confirms which peers opted in. It does not authenticate screen
names. There is no additional application-layer audio encryption beyond the
EasyTier tunnel. The voice apps start muted and open microphone capture
after unmuting. The Linux app runs as the desktop user. On Windows the
worker shares the launcher's privileges. The UDP 50124 rule restricts
both endpoints to the overlay and the program to the launcher. See
[voice controls and access](voice.md).

## Known limitations

1. **Unsigned executable.** SmartScreen and some antivirus products will warn.
   Signing needs a code-signing certificate, which this project does not have.
2. **Embedded secret.** Revocation requires a rebuild, not a per-user token.
3. **WinDivert is a kernel driver.** It is widely used by VPNs and packet
   tools, but it is still a driver. It is loaded only while the tunnel runs and
   removed by uninstall if Blur Online installed it.
4. **EasyTier's broadcast relay forwards all UDP broadcasts**, not just Blur's
   port 50001. On a busy LAN this adds some background traffic to the tunnel.
   It does not expose unicast traffic.
5. **Server logs contain the secret.** EasyTier logs its startup config at info
   level. Journal access on the relay equals access to the secret file; do not
   ship the journal off-host. The Windows client scrubs this.
