# Blur Online

An open, low-latency LAN for **Blur (2010)**, built on [EasyTier](https://github.com/EasyTier/EasyTier) 2.6.4 and delivered as
a single Windows launcher: `BlurOnline.exe`.

No accounts, no Radmin, no Hamachi, no public game servers. Each PC joins an
encrypted EasyTier network, gets an address from the `10.77.50.0/24`
subnet, and Blur's own LAN browser does the rest.

```
 Windows PC ─┐
 Windows PC ─┼─ encrypted EasyTier (UDP 11010, TCP fallback) ─► relay ─────┐
 Windows PC ─┘        direct P2P when NAT allows, relay otherwise          │
          10.77.50.1 (relay), .2+ (Windows), .254 (Linux)  ◄───────────┘
```

## Status

| Part | State |
| --- | --- |
| Relay | Native EasyTier service on an ARM64 or x86-64 Linux server, with a clean health check. Leases, wrong-key isolation and crash recovery were tested on an x86-64 server. |
| `BlurOnline.exe` | **Built and statically verified** (cross-compiled, embedded runtime hashes, unit tests). It has **not been run on a real Windows PC yet**: no Windows machine was available while building it. |
| Linux (Lutris) helper | **Built and statically tested**: native EasyTier service, one-button on/off desktop entry, LAN discovery route. **Not yet tested with a real Linux Blur install.** Windows hosts; see [docs/linux.md](docs/linux.md). |
| [Voice chat](docs/voice.md) | Two isolated Linux EasyTier nodes exchanged synthetic audio. The virtual X11 desktop test covered speaker indicators, mute and F8. Windows, physical headsets and in-game use still need testing. |
| Blur lobby discovery | Windows uses EasyTier's built-in WinDivert UDP broadcast relay. Linux routes Blur's own broadcast into the tunnel (lab-verified with two EasyTier nodes, not with Blur). Windows hosts must not have a Windows Firewall Block rule for Blur.exe; the launcher detects one. **Not yet confirmed in-game.** See [docs/testing.md](docs/testing.md). |

Read [docs/testing.md](docs/testing.md) before promising anyone that a lobby
will appear. That file separates "tested" from "expected" honestly.

## Download

Get `BlurOnline.exe` from the [releases page](https://github.com/Kali452345/blur-online/releases)
and compare `certutil -hashfile BlurOnline.exe SHA256` with the published
`SHA256SUMS`. The build is unsigned.

## For players

1. You need **Blur (2010) installed** — the launcher never bundles, downloads or
   modifies the game.
2. Run `BlurOnline.exe`. Windows shows a UAC prompt (the virtual adapter,
   WinDivert driver and firewall rules need administrator rights). On first run
   SmartScreen may say "Windows protected your PC": choose **More info → Run
   anyway**. The build is unsigned.
3. The launcher finds `Blur.exe` automatically (Steam, registry, common
   install paths) and connects. If detection fails, point it at `Blur.exe`.
4. Click **Host Game** or **Join Game**. Blur opens on its main menu:
   **Multiplayer → LAN**. The host creates a lobby there; everyone else
   refreshes the LAN list.
5. Keep the launcher open while playing. It restarts the tunnel automatically
   if it drops. The Play tab has one **Turn off tunnel** button; it stops the
   network and leaves Blur running.

Everything else (network key, relay address, firewall rules) is preconfigured.

**This is an open network.** Everyone who downloads the release joins the same
LAN. Other players can see your PC name and join your lobby. Voice chat is
separate: only people with your room code can hear you.
For a private group, [run your own relay](docs/deployment.md) and build the
launcher with your own key. See [docs/security.md](docs/security.md).

### Limits of the shared network

* About 250 players can be online at once (one `/24` subnet).
* A voice room holds up to 16 people. There can be many rooms.
* Players who cannot connect directly share the relay's 5 MB/s (5,000 kB/s in
  total, not per player). A race is estimated at under 125 kB/s per player.
* There are no accounts, so nobody can be banned individually.

## Voice chat

With the tunnel on, choose **Play → Join voice** in Windows or run
`blur-online voice` on Linux. Select **New room**
and send the code to your friends, or enter theirs. Everyone starts muted. Unmute to use voice
activation, or enable hold-to-talk with F8 on Windows and X11. The movable
always-on-top panel shows active speakers, voice ping, jitter and probe loss. Only people with the
same room code hear each other. See [voice setup, controls and privacy](docs/voice.md).

## Linux (Lutris / Wine)

The Windows executable cannot work inside Lutris/Wine: it needs the Windows TUN
adapter and WinDivert kernel driver. On Linux, use the native helper instead.
The Windows PC hosts; Linux joins.

The helper is for networks you run yourself: it needs the network key and
relay address, and it always uses `10.77.50.254`, so only one Linux PC fits on
a network.

```sh
sudo ./linux/install.sh        # include dist/blur-online-voice for voice chat
blur-online on                 # or click "Blur Online Tunnel"
blur-online status
blur-online lobby              # check that LAN discovery goes through the tunnel
blur-online off                # stop the tunnel, leave Blur open
```

The installer adds a **Blur Online Tunnel** desktop entry that toggles the
tunnel with one click, plus a 10-second network watcher that restarts the
tunnel when you switch Wi-Fi. The hard part is not the virtual IP — `10.77.50.x` is
reachable normally — it is Blur's UDP broadcast discovery. Linux would send that
broadcast out of Wi-Fi/Ethernet, so the service routes `255.255.255.255` into
the tunnel while it runs, and EasyTier forwards it to the Windows host. Details,
caveats and uninstall:
[docs/linux.md](docs/linux.md).

### If no lobby appears

Check, in this order:

1. Both PCs show **Online** and a virtual IP in the launcher.
2. Both PCs show **Players: 1** (or more) on the Play tab.
3. The joiner's **Discovery bridge** says `on` or `waiting` — if it says
   `failed`, run the launcher as administrator again.
4. Try the other direction: the player who hosted last time joins this time.
5. See [docs/troubleshooting.md](docs/troubleshooting.md).

## Server operations

The relay runs on a Linux server as a native systemd service
(`easytier-blur.service`), confined by `blur-online-firewall.service`:

* `10.77.50.1/24` on `easytier0`, DHCP allocator for Windows players
* the Linux client is fixed at `10.77.50.254` to avoid the `.2` lease race
* UDP + TCP `11010`
* management RPC on `127.0.0.1:15888` only
* private mode, relay whitelist restricted to `blur-online`, no exit node,
  no proxied networks, no UPnP, encryption on
* TUN input is dropped except ICMP, so the overlay cannot reach
  anything else on the host

Deploy, update, roll back and health-check scripts live in
[`server/`](server/) and are documented in [docs/deployment.md](docs/deployment.md).

```sh
ssh relay 'sudo /opt/easytier/health-check.sh'   # all checks should read [ OK ]
```

## Repository layout

```
client/core/          testable logic: parsing, settings, firewall rules, runtime
                      extraction/verification, credential redaction
client/voice/         shared voice transport, audio devices, speaker panel and Linux app
client/launcher/      egui/eframe GUI and EasyTier process supervisor
packaging/            runtime.zip builder, Packet.dll shim, embedded manifest
linux/                native Linux service, on/off helper, discovery route, installer
scripts/              cross-build, third-party fetch, live relay tests
server/               idempotent deploy/update/rollback + systemd units + firewall
docs/                 architecture, deployment, networking, security, testing,
                      troubleshooting, progress, handoff
dist/                 Windows launcher, Linux voice app, notices and checksums
third-party/          pinned upstream sources/binaries (gitignored)
.secrets/             relay credentials (gitignored, never commit)
```

## Rebuilding

Prerequisites: Rust with the `x86_64-pc-windows-gnu` target, a mingw-w64
toolchain, CMake, a native C compiler, `zip`, `python3`, and `.secrets/network.env`
with your relay:

```sh
ET_NETWORK_SECRET=<key from /etc/easytier/secret.env>
BLURONLINE_SERVER_HOST=<relay address>
```

```sh
./scripts/fetch-third-party.sh                 # verify EasyTier and miniaudio
./packaging/build-runtime.sh                   # runtime.zip + manifest
./scripts/build-linux-voice.sh                 # dist/blur-online-voice
./scripts/build-client.sh                      # client/target/.../BlurOnline.exe
```

Ship `dist/VOICE-LICENSES.txt` with the builds. The audio licences are also listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

`scripts/build-client.sh` injects `ET_NETWORK_SECRET` at compile time. The
secret is never written to the repository or to logs (the launcher scrubs
EasyTier's config dump). To revoke someone's access: rotate the server secret,
rebuild, redistribute. See [docs/security.md](docs/security.md).

## Licensing

Blur Online's own code is MIT. The bundled runtime keeps upstream licences:
EasyTier (LGPL-3.0), Wintun (GPL-2.0) and WinDivert (LGPL-3.0/GPL-2.0).
`Packet.dll` is **not** Npcap but a small compatibility shim. See
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) and
`packaging/shims/packet/README.md`.
