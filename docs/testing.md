# Testing — what is verified, what is not

Blur Online was developed on Linux against the real relay and the real
EasyTier 2.6.4 binaries, but **no Windows PC or Blur installation was available
for end-to-end testing**. This page exists so nobody mistakes build success for
gameplay success.

## Verified

### Relay (real server, real binaries)

| Check | Result |
| --- | --- |
| EasyTier 2.6.4 Linux zip SHA256 | matches the pinned `61b659…dfd6` |
| Deploy script, run twice | idempotent; service active; backups written |
| `easytier-blur.service` | active, enabled at boot |
| Crash recovery | `systemctl kill -s KILL` → new PID (`874783` → `889998`), service active within 8 s |
| Listeners | UDP and TCP `0.0.0.0:11010` |
| RPC | `127.0.0.1:15888` only, whitelist applied |
| TUN | `easytier0` = `10.77.50.1/24` |
| TUN guard | `INPUT -i easytier0 -j BLURONLINE_TUN`, chain ends in DROP |
| Health check | every line `[ OK ]`, `connected peers: 0`, no recent warnings (the deliberate KILL test leaves one expected journal line) |
| TCP 11010 from outside | connect succeeds |
| UDP 11010 from outside | UDP-only client established `p2p` with `tunnel_proto=udp`, RTT ~231 ms |
| DHCP | no-`-i` client received `10.77.50.2/24` |
| Wrong secret (earlier test) | node isolated, no peers |
| Resource use | ~31–33 MB RSS, ~0.2–4 % CPU, on a small server |

### Client core (Linux unit tests)

`cd client/core && cargo test` passed all **38 tests**.

* peer JSON parsing with human units (`1.44 kB`, `0.0%`, `-`), role
  classification (`Local`, server, `p2p`, `relay(N)`), player filtering;
* node JSON parsing ignores the `config` field (the secret dump) — asserted;
* NAT type mapping, size helpers;
* settings round-trip, corrupt settings fallback;
* zip extraction + SHA256 re-verification + cached reuse; hash mismatch
  rejected; path traversal rejected;
* firewall argv shape: 3 deletes + 3 adds plus a separate voice delete/add pair, Blur rule scoped to
  `remoteip=10.77.50.0/24`, no local discovery port opened, cleanup only
  touches `BlurOnline-*`;
* log redaction of the secret and of `network_secret = "…"` lines;
* netsh arguments are safe to pass verbatim (`program="C:\Program Files (x86)\…"`
  stays one argument); PowerShell literal quoting and `-EncodedCommand`
  base64; the Blur block-rule query filters on enum values;
* LAN address watch: a change needs two polls, link-local/missing readings
  are ignored.

### Linux helper (lab checks)

| Check | Result |
| --- | --- |
| Discovery route (`blur-online-broadcast`) | In a user network namespace with a fake Wi-Fi default route: without the route a `255.255.255.255:50001` send leaves on Wi-Fi; with it, a TUN reader on `easytier0` receives `10.77.50.254:50001 -> 255.255.255.255:50001`, 24 bytes intact. `up` is idempotent, `down` removes it, `up` refuses a device without an address. A socket bound to the LAN address still leaves on Wi-Fi (the documented Wine caveat). |
| Discovery through EasyTier | Two real EasyTier 2.6.4 nodes in separate namespaces behind a router (test secret, no relay). Without the route the "joiner" got no answer (reproduces the field bug). With it, the "host" received the query from `10.77.50.254:50001` over the tunnel and the joiner received a 160-byte answer with the matching request ID. |
| Live peer filtering | Two no-TUN EasyTier clients (`10.77.50.2`, `10.77.50.3`) connected to the real relay; the helper's filter returned the other player and excluded the relay and self |
| Installer / shell | `bash -n` clean; EasyTier 2.6.4 version check; secret is written `0600`, never printed |
| Service design | Hardened unit, fixed .254, loopback RPC `15889`, no UPnP, `warn` logs, Windows relay flag omitted |
| Network watcher | `blur-online-netwatch` records the default-route source and fires `systemctl try-restart` only when it changes; simulated with a state file, no restart on the same address |
| Stale-bind predicate | `client/core/src/diagnose.rs`: generic line match plus a relay-endpoint-only match (3 cases) |
| Address helpers | `free_overlay_ip` collision retry covered by unit tests (3 cases) |
| Netwatch logic | Simulated route output: stable address does nothing; a change needs two polls; `tailscale0` is ignored and leaves the state untouched |
| Static overlay address | EasyTier 2.6.4 run inside a user+net namespace accepts `--dhcp false --ipv4 10.77.50.254/24` and brings up `et254` with `10.77.50.254/24` (no Windows peer involved) |

### Client binary (static checks)

| Check | Result |
| --- | --- |
| Cross-build for `x86_64-pc-windows-gnu` | succeeds; `BlurOnline.exe` 17,777,664 bytes, SHA256 `366dede1…e109` (2026-12-26). MinGW emitted a corrupt .drectve warning. Static imports and embedded runtime checked |
| Embedded runtime | `runtime.zip` 13,696,580 bytes, 10 manifest-verified payload files (plus `.filelist`), per-file SHA256 |
| Static imports | only standard Windows DLLs (`KERNEL32`, `USER32`, `GDI32`, `OPENGL32`, `SHELL32`, `ole32`, `ws2_32`, `dwmapi`, …) — no missing third-party DLL |
| Runtime manifest | embedded, `requireAdministrator`, per-monitor DPI, long-path aware |
| Icon / version resource | embedded (1 icon, VERSIONINFO) |
| Secret injection | compile-time env var; presence confirmed by byte search, value never printed |
| EasyTier CLI flags | every flag checked against `easytier-core --help` of the **same 2.6.4 binary** |
| `Packet.dll` shim | built from source, exports all 11 statically imported symbols; **not Npcap** |

### Reliability and latency checks (2026-12-24)

* The Windows supervisor ran on Linux with a mock child and peer table.
  Two relay bind errors left a reported direct connection intact. With no
  working path the same errors triggered a restart, including after six
  unrelated log lines displaced the errors from the visible tail.
* `bash tests/voice-native.sh` now includes a deterministic UDP forwarder.
  With 40 ms each way it measured 80 ms voice RTT, preserved the first
  frame after dropping the unmute announcement, rejected a duplicate delayed
  by 600 ms, expired both ends of a one-way outage and recovered.
* In a separate 500-frame simulation, dropping unmute lost zero frames.
  A 340 ms receiver stall skipped 18 stale frames and settled at 60 ms
  from capture to mix. The prior build had settled at 140 ms. With 20–80 ms
  of simulated one-way delay and 5% loss, 475 of 500 original frames reached
  the mixer. This count excludes concealed or repaired audio.
* Two isolated EasyTier nodes delivered 800 of 800 frames. The median from
  a complete input frame to the remote mix was 50.6 ms, with 95% under 60 ms.
  These timings exclude real devices, internet routing and gameplay.
* The virtual X11 desktop showed the new readings and transmitted 49 frames
  during a one-second F8 hold. The per-user command ran with a simulated
  tunnel and audio devices. Losing replies from the last listener stopped
  transmission within three seconds and the mic stayed muted after recovery.
* A separate 100-ping sample to the running relay over the Linux overlay
  had 148 ms median RTT, 253 ms maximum and zero lost replies. There was
  no second player to measure. This is a snapshot of one route.

### Recovery and voice checks (2026-12-23)

* Core tests cover interrupted address changes, bounded Unicode log tails,
  simultaneous address collisions, packet bounds, voice peer confirmation,
  expiry, route validation, 20 ms pacing after a stall and firewall scope.
  `bash tests/linux-recovery.sh`
  passed with simulated route changes and a failed systemd restart.
* A Linux harness ran the Windows supervisor logic with mock child processes.
  The first failed node poll cleared the address and peers, the fourth
  entered retry, and a discovery toggle during retry preserved reconnection.
* `bash tests/voice-native.sh` used two real EasyTier 2.6.4 nodes in isolated
  Linux network namespaces with no relay connection. The shared UDP room code
  exchanged Opus tones at 440 and 660 Hz. Both endpoints checked decoded
  frequency, speaking state, local silence, and remote mute. The remaining
  endpoint checked departure. This test needs a working Linux TUN device,
  user namespaces, iproute2, ping, OpenSSL and the unpacked EasyTier binaries.
* A Linux X11 virtual desktop test used a simulated EasyTier peer, synthetic
  microphone input and a null playback device. The [floating panel](voice-preview.png)
  showed both speakers. Its mute button stopped outgoing audio. The simulated
  peer received 49 frames for a one-second F8 hold and no sustained audio
  after release. Simulating service shutdown closed UDP 50124. Restoring
  the service did not rejoin the room.
* `bash tests/voice-guards.sh` rejected failed peer queries, malformed data
  and conflicting addresses. `bash tests/voice-loopback.sh` checked legacy
  Mumble 1.4.287 on loopback with two TLS clients, silent Opus frames over
  TCP and listener shutdown after a simulated service stop.
* For field testing, follow [voice.md](voice.md) on two PCs. Test the
  Windows rule and speaker panel, real microphone and headset audio, F8
  while Blur has focus, simultaneous speech, latency and Wi-Fi recovery.
  None of those field checks or gameplay has been verified.

## Not verified

| Area | Why | Risk |
| --- | --- | --- |
| Running `BlurOnline.exe` at all | no Windows host; Wine 11.23 hangs during prefix init in this container | medium — GUI/eframe and Win32 calls are untested |
| TUN adapter creation via wintun | needs Windows | low — upstream path, but not exercised |
| WinDivert driver load and UDP broadcast relay | needs Windows + admin | **highest** — this is the Blur discovery mechanism |
| `netsh advfirewall` rule creation | needs Windows | low — argv shape unit-tested; now passed verbatim, so check the Blur rule's program path once with `netsh advfirewall firewall show rule name=BlurOnline-Blur-UDP-In verbose` |
| Blur auto-detection (registry/Steam) | needs Windows with Blur installed | low — paths are standard |
| De-elevated launch through Explorer | needs Windows | medium — fixed 2026-12-17, see below |
| Blur launched from the app (shortcut + working folder) | needs Windows | medium — compiled only |
| Blur LAN lobby appears / join succeeds / gameplay | needs two Windows PCs with Blur | **unverified** |
| EasyTier's relay with real Blur broadcast patterns | needs Windows | **unverified** |
| Linux helper on a real Linux Blur/Lutris install | needs Linux + Blur | **unverified** |
| Windows-hosted lobby appearing on Linux via the discovery route | needs both PCs + Blur | **unverified** — depends on Wine binding Blur's socket to `0.0.0.0` |
| Windows Firewall block-rule detection and **Allow Blur** | needs Windows with a Blur block rule | **unverified** — compiled only |
| EasyTier ends when the launcher crashes; runtime in Program Files | needs Windows: end `BlurOnline.exe` in Task Manager and check that `easytier-core.exe` is gone | **unverified** on Windows — the job object and the folder lookup were checked under Wine 11.23 |
| Restart after a LAN address change (Windows) | needs Windows + Wi-Fi switch | **unverified** — logic unit-tested, supervisor compiled only |

## Field report: changing Wi-Fi (2026-12-17)

Real logs from the Windows launcher and the Linux service showed the same
failure on both sides after a network switch:

* Windows: `bind addr fail bind_addr=169.254.205.7 ... AddrNotAvailable`,
  then the same for `169.254.85.155`.
* Linux: `can not find interface name by ip local_ip=192.0.2.54` and
  `bind addr fail bind_addr=192.0.2.54:0 ... AddrNotAvailable`, repeating
  once a second while the tunnel still reported its old `10.77.50.x` lease.

EasyTier 2.6.4 binds outgoing sockets to the local address captured at
connect time; when that address disappears it retries forever and never
recovers. Both clients now handle it:

* Linux checks for a stable new physical address on two consecutive
  ten-second polls. This was simulated with a mock route.
* Windows checks the source address twice, five seconds apart. A separate
  recovery path handles repeated relay bind failures when neither a direct
  player nor the relay is available.
* Linux: the netwatch now ignores virtual default routes. Tailscale took the
  default route at 11:34:54 and 11:45:53 and the first version restarted the
  tunnel both times.

The logs also showed `report peers ... Timeout` and `sync_route_info ...
Timeout` between peers on mobile networks with ~240 ms relay latency. Those are
transient. They matter here because route convergence is what makes EasyTier
notice a duplicate address (next section).

## Field report: Windows host invisible (2026-12-17)

Hosting on Linux worked; a lobby hosted on Windows did not appear in Linux
Blur. The logs showed both clients on **10.77.50.2**:

* Linux leased `.2` when it (re)started at 11:38:59.
* Windows leased `.2` at 11:39:31, 32 seconds later.
* EasyTier gives a fresh client the first free address based on the routes it
  currently knows, which is `.2` when only the relay's route has arrived.
  Conflict detection then depends on the peers' route sync, which was timing
  out on the mobile/relay path.

Consequences: the relay could not distinguish the two peers, and
`blur-online lobby` sent its query to an address the Linux PC owned itself, so
the Windows host never received it. Linux hosting still worked because
Windows' WinDivert relay forwards broadcasts over the established peer
connection instead of a unicast address.

Fixes, all static/compile-checked (no real Windows run yet):

* The Linux PC is pinned to `10.77.50.254`, at the end of EasyTier's allocation order.
* The helper refuses to nudge its own address and prints a warning in `status`.
* The Windows launcher moves to a fixed free address in `.32-.239` when a peer
  already owns its lease.
* Netwatch ignores VPN default routes and needs two matching polls.

## Field report: Windows host still invisible (2026-12-18)

With `.254` fixed, a Linux-hosted lobby appeared on Windows but a
Windows-hosted lobby still did not appear on Linux. Review found three gaps:

* Linux Blur's own broadcast never entered the tunnel (it left on
  Wi-Fi/Ethernet), so the Windows host only ever saw the helper's query.
* That query had a random 8-byte request ID. BlurLink's capture shows the
  host echoes the ID and the searcher matches on it, so Linux Blur had no
  reason to accept the answer.
* A Windows host can drop the query outright: the EasyTier adapter is a
  Public network, and a Blur.exe Block rule from the first-run prompt beats
  our allow rule. Joining works regardless, because Windows admits replies to
  its own broadcasts — which matches "Linux host works, Windows host does
  not".

Fixes: the `255.255.255.255` route (lab-verified above), removal of the
replay helper, block-rule detection with an opt-in **Allow Blur**, netsh
arguments passed verbatim, the Blur rule re-applied when the game path
changes, and a Windows restart when the LAN address changes. None of it has
run on Windows or with Blur yet.

## Blur window flash (2026-12-17)

Clicking **Host Game** / **Join Game** started Blur, which flashed and exited;
double-clicking `Blur.exe` in Explorer worked. Older builds passed the game
path to `explorer.exe`, which starts it with Explorer's working directory.
Blur (2010) loads assets relative to its install folder and quits if it is
wrong. The current build writes a temporary `.lnk` with the install folder as
the working directory and opens that, preserving both the folder and the
de-elevation. Static build passes; **needs a real Windows run**.

`--selftest` exists for the first Windows run: it verifies the embedded zip,
extraction, per-file hashes, elevation and game detection without opening the
UI. It could not be executed here.

## Why Wine was not used

`wine 11.23` is installed, but `wineboot` and even `wine cmd /c ver` hang during
prefix initialization in this container (no usable Windows session). The GUI
would additionally need a working OpenGL context. This is an environment
limitation, not evidence that the executable is broken — but it is also not
evidence that it works. Treat the Windows runtime as unproven until the
checklist below is done.

## First Windows test checklist

On one Windows 10/11 x64 PC with Blur installed:

1. `certutil -hashfile BlurOnline.exe SHA256` matches `dist/SHA256SUMS`.
2. Double-click → UAC → approve. SmartScreen may warn (unsigned).
3. App opens, Blur detected, status goes **Online** with a `10.77.50.x` IP.
4. `type %LOCALAPPDATA%\BlurOnline\selftest.txt` (after `--selftest`) shows
   PASS for provisioned, zip hash, runtime extract, integrity, admin, game.
5. Diagnostics shows **RELAY** online, NAT type, and no secret in
   `%LOCALAPPDATA%\BlurOnline\logs\easytier-console.log`
   (use `findstr /i network_secret "%LOCALAPPDATA%\BlurOnline\logs\easytier-console.log" >nul`
   and check for exit code 1 without displaying any matching lines).
6. `netsh advfirewall firewall show rule name=all | findstr BlurOnline` lists
   the four rules when a game path is set, including the voice rule.
7. With a second PC: both show **Players: 1**; Diagnostics shows a direct
   (`p2p`) or relayed path.
8. Open Blur → **Multiplayer → LAN** on both. Discovery bridge should move
   from `waiting` to `on` and the forwarded counter should increase.
9. On the host, Diagnostics must **not** show "Windows Firewall blocks Blur"
   (if it does, click **Allow Blur**). Host creates a lobby; the other PC sees
   and joins it; a race starts.
10. Optional: block UDP 11010 on one side to confirm TCP fallback still plays.

On Linux with Lutris:

11. `sudo ./linux/install.sh`, then `blur-online status` shows an address and
    the Windows peer.
12. With the Windows PC hosting, `blur-online status` shows
    `LAN discovery: through the tunnel`; open Blur's LAN
    list. Record whether the lobby appears and whether joining works.

On both PCs, follow the [voice setup](voice.md).

13. Confirm both players start muted and appear in the voice roster. Test
    speech in each direction, then at the same time. Check local silence,
    per-player volume and the speaker panel over a borderless game window.
14. Check F8 while Blur has focus on Windows or X11. Confirm audio stops
    on release and on mute. Check that a tunnel interruption clears the
    speaker list and never reopens the microphone automatically.

Record results in `docs/progress.md`. Until steps 7–9 pass, describe the
project as "relay verified, client built, gameplay unverified".

## Reproduce the tests

```sh
# relay
ssh relay 'sudo /opt/easytier/health-check.sh'

# core unit tests and isolated Linux checks
(cd client/core && cargo test)
bash tests/linux-recovery.sh
bash tests/voice-guards.sh
bash tests/voice-native.sh

# optional legacy room check, requires the Mumble server
bash tests/voice-loopback.sh

# live relay + DHCP (uses .secrets/network.env, leaves no process behind)
./scripts/live-relay-test.sh      # prints the private results folder
jq -c '.[] | {ipv4,hostname,cost,tunnel_proto,lat_ms}' <results>/peer.json
```

`scripts/live-relay-test.sh` starts a Linux no-TUN EasyTier client, queries
node/peer/stats JSON and stops it. It never prints or saves the secret.
