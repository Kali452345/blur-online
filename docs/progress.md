# Progress log

Chronological record. Times are UTC-ish, 2026-12-16.

## Discovery

* Inspected the relay host. Its other services must stay untouched.
* UDP/TCP 11010 opened in the cloud firewall and confirmed from outside.
* Pin: EasyTier **v2.6.4** (2026-05-12), Linux SHA256
  `61b659…dfd6`, Windows SHA256 `27af91…5f84`.
* Researched BlurLink 0.3.0: .NET 10/Avalonia, GUI-only, own WinDivert helper.
  Decision: use EasyTier's native Windows UDP broadcast relay; keep BlurLink
  only as a documented, mutually exclusive fallback. Blur discovery port is
  fixed at UDP 50001 (24-byte query, 160-byte reply), gameplay UDP 3074.

## Relay

* Native systemd deployment in `/opt/easytier/releases/2.6.4`, symlink
  `/opt/easytier/current`.
* Virtual network `blur-online`, subnet `10.77.50.0/24`, relay `10.77.50.1`,
  DHCP allocator for clients.
* Hardened unit: unprivileged user, `NoNewPrivileges`, strict filesystem,
  private tmp, only `CAP_NET_ADMIN`/`CAP_NET_BIND_SERVICE`, `DevicePolicy=closed`
  with `/dev/net/tun`.
* `blur-online-firewall.service` installs `BLURONLINE_TUN` (allow ICMP, drop
  rest), required by the relay unit.
* Secret generated server-side, `0600 root:root`; copied to
  `.secrets/network.env` for builds only.
* Deployed twice; fixed two bugs found during deploy (comma-separated
  listener format, missing `RuntimeDirectory`).
* Functional tests: UDP-only client (`p2p`, `tunnel_proto=udp`, ~231 ms),
  TCP client, DHCP lease `10.77.50.2/24`, wrong-secret isolation, crash
  restart (PID changed, service active), health check all `[ OK ]`.

## Client

* `client/core`: EasyTier JSON parsing, settings, firewall argv, runtime
  extraction/verification, credential redaction — 13 unit tests.
* `client/launcher`: egui/eframe GUI (Play/Players/Diagnostics/Settings),
  engine supervisor with backoff and RPC polling, log capture with redaction,
  single-instance mutex, UAC manifest, firewall apply/remove, game detection,
  de-elevated launch, cleanup/uninstall, icon/version resources.
* Runtime bundle: `packaging/build-runtime.sh` → `runtime.zip` (13,696,580
  bytes, 10 manifest-verified payload files) + manifest. Bundles `easytier-core.exe`, `easytier-cli.exe`,
  `wintun.dll`, `WinDivert64.sys`, licences, and a **Packet.dll shim** built
  from source instead of redistributing Npcap.
* Cross-build `x86_64-pc-windows-gnu` → `BlurOnline.exe` (~17 MB).

### Bugs found and fixed during review

* mpsc channels were wired as command/snapshot in the wrong order;
* `easytier-cli` JSON was read only after process exit, which can deadlock on
  Windows' small pipe buffers (`stats` JSON is ~7 KB) — now drained on a thread;
* EasyTier logs its full config (including `network_secret`) at info level —
  captured output is now redacted, upstream file logging set to `warn`, and the
  UI log tail is scrubbed;
* the discovery-bridge state relied on a log line that could scroll out of the
  tail window — now scans new log bytes since each child start;
* runtime test used a shared temp dir, causing parallel-test races;
* broadcast state showed "starting" forever if the metric never appeared;
  failure/start markers are now read from the full child log.

### Not possible here

* No Windows host: `BlurOnline.exe` has never executed. Wine 11.23 hangs during
  prefix init in this container, so even `--selftest` could not run.
* No Blur installation, therefore no lobby/gameplay test. See
  [testing.md](testing.md) for the exact verification gap and first-run
  checklist.

## Linux helper (2026-12-17)

* Added `linux/` for the Lutris/Wine player: install/uninstall, hardened native
  EasyTier service, `blur-online on/off/toggle/status/lobby`, desktop entry.
* Discovery: Linux EasyTier has no WinDivert broadcast relay, so
  `blur-online lobby` replays Blur's captured 24-byte query from source port
  50001 to each Windows peer's overlay address. The Windows host answers
  unicast; Blur on Linux receives the reply.
* Verified in the lab: nudge self-test; raw packet delivered in a user network
  namespace; peer/local JSON filters against two live EasyTier clients; shell
  syntax; secret written `0600` without printing.
* Not verified: real Linux Blur/Lutris install, Windows-host lobby appearing,
  joining or gameplay. Windows hosting remains the recommended direction.
* Windows launcher: Play tab now has one large **Turn off tunnel** button that
  stops EasyTier and leaves Blur running.

## Field fixes (2026-12-17, evening)

* Read the real Windows and Linux logs after a Wi-Fi change. Both EasyTier
  2.6.4 processes were stuck rebinding to a vanished local address
  (`AddrNotAvailable` once a second) while still reporting the old overlay
  lease. That is the instability: the tunnel looked Online but carried nothing.
* Linux: added `blur-online-netwatch` + systemd timer. It restarts the tunnel
  within 10 s when the default-route source address changes. Simulated in the
  lab; needs a real Wi-Fi switch.
* Windows: the supervisor now detects the stale-bind log lines and restarts
  EasyTier by itself. Predicate unit-tested; supervisor compiled, not run.
* Blur launch flash: replaced `explorer.exe Blur.exe` with a temporary
  shortcut that sets the working directory to the Blur folder (Blur 2010 needs
  it) and still runs de-elevated. Needs a real Windows run.
* Rebuilt `dist/BlurOnline.exe` (17,127,936 bytes,
  `a8367e61…8cbe`), 17 core tests pass.

## Windows-hosted lobby invisible (2026-12-17)

The user reported that hosting on Linux worked but a Windows-hosted lobby could
not be seen from Linux. The new logs showed why:

* The Windows client leased `10.77.50.2` at 11:39:31 while the Linux client
  already held `10.77.50.2`.
* EasyTier's allocator gives a fresh client the first free address it knows,
  which is `.2` when only the relay's route has arrived. The two clients were
  restarted within seconds of each other and both took it.
* A duplicate overlay address breaks unicast: the relay cannot tell the two
  peers apart, and `blur-online lobby` sent its query to an address that Linux
  owned itself. The Windows host never saw the query.
* Linux hosting still worked because the Windows WinDivert broadcast relay
  sends broadcasts over the established peer connections, not to a unicast
  address.

Fixes:

* Linux is pinned to `10.77.50.254`, which EasyTier never allocates.
* The Linux helper warns and refuses to nudge itself on a collision.
* The Windows launcher now detects a peer with its own address and restarts
  with a fixed free address in `.32-.239` instead of re-leasing `.2`.
* `blur-online-netwatch` no longer restarts the tunnel when Tailscale takes the
  default route (it did at 11:34:54 and 11:45:53) and now needs two matching
  polls before acting.
* The Windows stale-bind watchdog now requires a relay-endpoint failure, so
  harmless link-local adapter failures no longer restart the tunnel.
* `install.sh` now restarts an already running `blur-online.service`, so an
  upgrade actually applies the new `--ipv4 10.77.50.254/24` flags.

Static check: EasyTier 2.6.4, run in a user+net namespace, accepted
`--dhcp false --ipv4 10.77.50.254/24` and configured `et254` with that address.

## Windows host still invisible (2026-12-18)

A Linux-hosted lobby appeared on Windows; a Windows-hosted lobby still did not
appear on Linux. Cause, from the code and BlurLink's captures:

* Linux Blur's own broadcast left on Wi-Fi/Ethernet and never entered the
  tunnel; only `blur-online lobby`'s replayed query reached the host.
* The replayed query carried a random 8-byte request ID. The host echoes the
  ID (BlurLink `docs/packet-research.md`, offset `0x0C`) and the searcher
  matches on it, so Linux Blur had no query to match the answer to.
* A Windows host can drop the query: the EasyTier adapter is a Public
  network, and a Blur.exe Block rule from the first-run prompt beats our
  allow rule. Joining is unaffected (Windows admits replies to its own
  broadcasts), which fits the field report.

Changes:

* Linux: `blur-online-broadcast` routes `255.255.255.255/32` to `easytier0`
  (service `ExecStartPost`, repaired by the netwatch timer). EasyTier 2.6.4
  forwards TUN packets for `255.255.255.255` to every peer. `lobby` now checks
  and repairs the route; `status` shows it. The replay nudge was removed.
* Windows: background check for enabled inbound Block rules on Blur.exe
  (PowerShell, `-EncodedCommand`, locale-independent); a toast and a
  Diagnostics card with an opt-in **Allow Blur** that disables (not deletes)
  them.
* Windows: netsh arguments are passed verbatim (`raw_arg`), so
  `program="C:\Program Files (x86)\…"` reaches netsh in its documented form.
* Windows: the Blur allow rule is re-applied when the game path is picked or
  detected while the tunnel is on.
* Windows: EasyTier restarts when the LAN address used to reach the relay
  changes (two polls, 5 s apart). 2.6.4 builds the broadcast relay's capture
  filter from the physical addresses only once.
* Docs: corrected the allocator description (deterministic first free
  address, `.254` allocatable, no `dhcp.rs` in 2.6.4).

Verified here: 21 core tests; Linux helper in a namespace; two real EasyTier
2.6.4 nodes in namespaces (no answer without the route, matching answer with
it); release cross-build `dist/BlurOnline.exe` 17,143,808 bytes,
`f3a8fb3f…cf5c`, secret embedded (byte check). Not verified: anything on
Windows, Wine's socket binding, a real Blur lobby.

## Review fixes, 2026-12-25

* Status polling: one `easytier-cli peer` call every 3 s instead of three
  calls; `node`/`stats` every 30 s, or about every 5 s while Diagnostics is in
  view. Two missed polls keep the tunnel state and voice; twelve in a row
  (about 40 s) restart EasyTier.
* EasyTier runs in a kill-on-close job object.
* Runtime moved to `C:\Program Files\Blur Online\runtime`; every file is
  re-hashed at each start. The old `%LOCALAPPDATA%` copy is removed.
* `server/deploy.sh` stages a release before swapping it in, skips the swap
  when it is already installed, and keeps the rollback target on a redeploy.
* `scripts/live-relay-test.sh` uses a private folder, never saves the raw
  `node` JSON and no longer needs port 11010.

Checked: 39 core tests; Windows cross-build without credentials; supervisor
simulation with a fake EasyTier (slow and hung CLI); job object under Wine;
deploy, rollback and live-test scripts with stubs. Not checked: Windows, the
real relay. On 2026-12-27 the relay moved to
an ARM64 server with a new key. `deploy.sh` now picks the release for the CPU,
works without `unzip`, opens 11010 in the host firewall and keeps the overlay
away from Docker's published ports. Its health check is clean.

`dist/` was rebuilt on 2026-12-26. Under Wine the launcher's `--selftest`
passes except game detection (no Blur there). The Linux voice app now needs
glibc 2.39 instead of 2.43. The previous files are in `dist/previous-20261224`.

## Voice rooms, 2026-12-27

* Voice rooms need a code (protocol BVO3). Before this, voice stopped for
  everyone above 16 players, and two players sharing an address did the same.
* Players outside the room are greeted every five seconds instead of twice a
  second.
* The new relay was tested from outside over UDP and TCP.

## Open items

1. Run the Windows first-run checklist (app launch, TUN, firewall, selftest).
2. Test Blur LAN discovery with the built-in relay on two PCs; if it fails,
   test BlurLink (join mode) as a fallback, never both at once.
3. Test the Linux side with real Blur: re-run `sudo ./linux/install.sh`,
   `blur-online status` shows `LAN discovery: through the tunnel`, lobby
   appearance, join and gameplay; if no lobby, the `tcpdump` check in
   `docs/linux.md`. Record in `docs/progress.md`.
   Also switch Wi-Fi with the tunnel on and confirm the watcher restarts it.
4. Decide whether to code-sign future builds.
5. Optionally add a GitHub-release-style updater; not needed for a fixed group.
