# Linux (Lutris / Wine)

Blur on Linux runs through Lutris/Wine, but the Windows `BlurOnline.exe` cannot
join the tunnel inside Wine: EasyTier's Windows build creates a TUN adapter and
loads the WinDivert kernel driver. Wine does not implement those drivers.

The Linux side therefore uses **native EasyTier 2.6.4** plus a small helper.
The Windows PC remains the host; Linux joins.

## Voice

For [voice chat](voice.md), include `dist/blur-online-voice` when installing.
Run `blur-online voice` with the tunnel on as your desktop user. It starts
muted and uses the default audio devices. It can also be started from
the desktop shortcut's **Join voice chat** action.

With the 2.6.4 tunnel already installed, `./linux/update-client.sh` refreshes
your desktop shortcut, helper and voice app without restarting EasyTier.
For the system-wide helper and Wi-Fi watcher run `sudo ./linux/update-client.sh`.
See [Linux setup](voice.md#linux-setup) for the installation paths.

## Why a virtual IP alone does not show the lobby

Both machines do get real addresses on the overlay (`10.77.50.2`,
`10.77.50.3`, …), and normal IP traffic between them works. The virtual IP is
not translated or NATed. The Linux side is pinned to `10.77.50.254`; Windows
players keep using DHCP. Re-run `sudo ./linux/install.sh` after upgrading: it
restarts the unit so the pinned address takes effect.

Blur's lobby browser does not use a server list. It sends a 24-byte UDP query
from port 50001 to `255.255.255.255:50001`; a host answers unicast from 50001
with a 160-byte reply that embeds its game endpoints. On a physical LAN the
broadcast reaches every PC. An EasyTier tunnel is a routed `/24`, so broadcasts
are not flooded automatically.

* Windows EasyTier has a built-in WinDivert broadcast relay
  (`--enable-udp-broadcast-relay true`) that captures those broadcasts and
  sends them into the tunnel.
* Linux EasyTier 2.6.4 has no capture; the flag is Windows-only. Linux sends
  Blur's broadcast out of Wi-Fi/Ethernet, so it never reached the tunnel.

That is why a Linux-hosted lobby showed up on Windows (the Windows joiner's
query is relayed to Linux, and Linux Blur answers it) while a Windows-hosted
lobby stayed invisible on Linux (Linux Blur's query never left the PC).

The fix is a route, not a packet generator. While the tunnel runs, the service
adds `255.255.255.255/32 dev easytier0`. The kernel then sends Blur's broadcast
into the tunnel with source `10.77.50.254:50001`, and EasyTier forwards any
packet for `255.255.255.255` to every peer. The Windows host answers unicast.

The answer has to be to Blur's *own* query. Bytes `0x0C`–`0x13` of the query
are a request ID that the host echoes, and Blur matches answers against it.
The previous helper (`blur-online-nudge.py`) replayed a query with a random ID,
so the host's answer, if any, did not match anything Blur had asked. It has
been removed.

No game file or payload is modified.

The reply embeds both the host's physical address and its overlay address
(`10.77.50.x:3074`); the overlay entry is reachable, which is why no address
rewriting should be needed.

## Install

From the repository on the Linux PC:

```sh
sudo ./linux/install.sh
```

It installs:

| Path | Purpose |
| --- | --- |
| `/opt/blur-online/runtime/2.6.4/` | pinned `easytier-core`, `easytier-cli` |
| `/etc/blur-online/secret.env` | network secret, `0600 root:root` |
| `/etc/systemd/system/blur-online.service` | hardened tunnel service |
| `/usr/local/bin/blur-online` | on/off/status/lobby helper |
| `/usr/local/lib/blur-online/blur-online-broadcast` | routes Blur's discovery broadcast into the tunnel |
| `/usr/local/lib/blur-online/blur-online-netwatch` | restarts the tunnel after a network change |
| `/etc/systemd/system/blur-online-netwatch.{service,timer}` | runs the watcher every 10 s |
| `/etc/polkit-1/rules.d/50-blur-online.rules` | allows wheel/sudo to toggle this unit |
| `/usr/share/applications/blur-online.desktop` | one-button desktop entry |

The service runs as the unprivileged `blurtunnel` user with only
`CAP_NET_ADMIN` and `CAP_NET_BIND_SERVICE`, a strict filesystem, a private
`/tmp`, and `/dev/net/tun` as its only device. It listens on UDP/TCP 11010,
uses the fixed overlay address `10.77.50.254`, keeps RPC on `127.0.0.1:15889`, disables UPnP, and logs at `warn`
(so the secret-bearing config dump is never written).

The secret is read from `.secrets/network.env` during install, or prompted for.
It is never printed.

## Use

1. On the **Windows PC**: run `BlurOnline.exe`, approve UAC, click **Host
   Game**, and go to **Multiplayer → LAN** in Blur. Leave it on the lobby.
2. On **Linux**: click **Blur Online Tunnel** in the application menu. The
   first click turns the tunnel on. Or run:
   ```sh
   blur-online on
   blur-online status
   ```
3. Launch Blur through Lutris, open **Multiplayer → LAN**, and refresh.
4. If the Windows lobby does not appear, run:
   ```sh
   blur-online lobby
   ```
   It checks that the discovery route is in place (re-adding it through a
   polkit prompt if needed) and lists the connected players. Then stay on
   Blur's LAN screen for a few seconds; Blur searches in bursts.
5. Still nothing? Watch the tunnel while Blur's LAN screen is open:
   ```sh
   sudo tcpdump -ni easytier0 udp port 50001
   ```
   * No `10.77.50.254.50001 > 255.255.255.255.50001` lines: Blur's socket is
     bound to the LAN adapter under Wine, and the kernel ignores the route for
     it. Record that in `docs/progress.md`; it needs a different fix.
   * Queries but no answer from the host: check the Windows host's firewall
     (Diagnostics → **Windows Firewall blocks Blur**).
   * Answers but no lobby: check the Linux firewall (below).
6. **Turn off** with the same desktop icon, or:
   ```sh
   blur-online off
   ```
   This stops the tunnel and leaves Blur and Lutris running.

Other commands:

```sh
blur-online toggle   # one-button on/off
blur-online logs     # recent tunnel log lines
blur-online status   # address, peers, endpoint
```

## Linux hosting

A Windows joiner's EasyTier relay forwards its query into the tunnel; Linux
EasyTier receives the broadcast on its TUN and Blur under Wine may answer it.
That direction is plausible but **not verified**. Windows hosting is the tested,
recommended arrangement; if you need Linux hosting, test it with a real Windows
player and record what happens.

## Security notes

* The secret is stored root-only on Linux and is not embedded in the helper.
* `blur-online status` prints only the overlay address and peer summary. Raw
  `easytier-cli node` JSON contains the secret and is never displayed.
* While the tunnel runs, every program's limited broadcasts
  (`255.255.255.255`) go to the tunnel peers instead of the home LAN. Subnet
  broadcasts such as `192.168.1.255` and DHCP are unaffected. The route goes
  away with the tunnel.
* Turning the tunnel off does not touch Blur, Lutris, Wine, or the game files.

## Changing Wi-Fi or Ethernet

EasyTier 2.6.4 remembers the physical address it used when it connected and
keeps binding its outgoing sockets to it. Change networks and that address is
gone, so every retry fails with `bind addr fail ... AddrNotAvailable` once a
second. The tunnel still reports its old overlay lease, which means the app can
say **Online** while nothing is actually connected. This happened on
2026-12-17 and is why the tunnel looked unstable after a Wi-Fi switch.

`blur-online-netwatch` polls the default-route source address every 10 seconds
and restarts the service once when the LAN address changes. It ignores virtual
default routes (`tailscale0`, `tun*`, `wg*`, …), so a VPN taking over does not
churn the tunnel, and it waits for the new address to appear twice so a DHCP
transition does not count. To disable it completely:

```sh
sudo systemctl disable --now blur-online-netwatch.timer
```

Manual recovery is always the same:

```sh
sudo systemctl restart blur-online
blur-online status
```

On Windows a confirmed LAN address change triggers a restart. Relay bind
failures alone cannot trigger a restart while a direct player path or the
relay is available.

## Firewall on the Linux PC

Most desktop Linux installs have no active inbound firewall. If you use
`ufw`, allow Blur's discovery and gameplay ports only on the overlay interface:

```sh
sudo ufw allow in on easytier0 to any port 50001 proto udp
sudo ufw allow in on easytier0 to any port 3074 proto udp
```

For `firewalld`, put `easytier0` in the trusted zone:

```sh
sudo firewall-cmd --zone=trusted --add-interface=easytier0 --permanent
sudo firewall-cmd --reload
```

Do not open these ports on the physical interface; EasyTier traffic is already
inside the encrypted tunnel.

## Limitations

* The Linux helper is new and has not been tested with a real Linux Blur
  installation or a second player. The packet builder is covered by a self-test
  The discovery route was verified with two real EasyTier 2.6.4 nodes in
  network namespaces (a Blur-shaped query crossed the tunnel and the answer
  came back with a matching request ID), not against Blur or Wine.
* Blur's discovery is intermittent (bursts, then long gaps). Refresh the LAN
  screen open for a few seconds; a single search can land in a quiet period.
* The systemd service is enabled at boot. `blur-online off` stops it until the
  next boot; use `sudo systemctl disable blur-online` to keep it off
  permanently.
* Uninstall with `sudo ./linux/uninstall.sh`; this removes the tunnel, service,
  credentials and desktop entry, and leaves Blur/Lutris untouched.
