# Handoff

For the next person (or future you) picking this up.

## TL;DR

* Relay: live on `ssh relay` (`<relay-address>:11010`, UDP+TCP), health check clean.
* Client: `dist/BlurOnline.exe`, built and statically verified, **never run on
  Windows**. First task: run the checklist in [testing.md](testing.md).
* Linux: `linux/install.sh` installs a native EasyTier service plus a one-button
  desktop toggle. Windows hosts; Linux joins. The service routes Blur's
  discovery broadcast into the tunnel (lab-verified with two EasyTier nodes). **Not yet tested with real Blur.** See [linux.md](linux.md).
* [Voice chat](voice.md) runs in the Windows launcher and the Linux desktop
  app. The shared room exchanged synthetic audio over two isolated EasyTier
  nodes. Real headsets, the Windows firewall rule and the speaker panel
  during gameplay still need testing.
* Check that a Windows lobby appears in Blur's LAN list and that a player
  can join through EasyTier's WinDivert broadcast relay.

## Read in this order

1. [testing.md](testing.md) — what is proven vs assumed.
2. [architecture.md](architecture.md) — components and data flow.
3. [linux.md](linux.md) — Lutris/Wine, on/off button, discovery route.
4. [deployment.md](deployment.md) — relay operations and secret rotation.
5. [security.md](security.md) — threat model and known limitations.
6. [troubleshooting.md](troubleshooting.md) — symptom → fix.

## Facts that are easy to get wrong

* `easytier-cli -o json node` **contains the network secret** in its `config`
  field. Never log or paste it. The client parses only safe fields and the
  server health check prints a filtered subset.
* The relay's journal contains the secret because EasyTier dumps its config at
  info level. The Windows client scrubs it; the server does not. Treat journal
  access as secret access.
* Peer JSON uses `ipv4`, node JSON uses `ipv4_addr`. Peer `cost` is `Local`,
  `p2p`, `relay(N)`; `tunnel_proto` is `-` for self, `udp`/`tcp`/`tcp,udp` for
  direct, empty for relayed.
* Windows clients must use `--dhcp true`; the Linux PC is pinned to `10.77.50.254` (last in EasyTier's allocation order) to avoid the `.2` collision described in `docs/networking.md`.
* The relay listens on **both** TCP and UDP 11010; listeners in
  `/etc/easytier/easytier.env` must stay comma-separated.
* `Packet.dll` in the bundle is **our MIT shim**, not Npcap. Npcap may not be
  redistributed. The shim exists only because upstream `easytier-core.exe` has
  a static import from it (pnet), and Windows refuses to load the exe without
  the DLL. See `packaging/shims/packet/README.md`.
* The client must be elevated (TUN + WinDivert), and it launches Blur
  de-elevated via Explorer.
* Never run BlurLink and the built-in broadcast relay together.
* Linux EasyTier cannot use `--enable-udp-broadcast-relay` (Windows-only). The
  service routes `255.255.255.255` into `easytier0` instead, so Blur's own
  query enters the tunnel. Never synthesise a query: Blur matches the answer
  to its own 8-byte request ID.
* A Windows-hosted lobby can be hidden by a Windows Firewall Block rule for
  Blur.exe (the tunnel is a Public network). The launcher detects it; see
  Diagnostics → **Allow Blur**.
* Any change to the embedded endpoint/secret requires
  `./scripts/build-client.sh`, which reads `.secrets/network.env`.

## Rebuild from scratch

```sh
./scripts/fetch-third-party.sh          # verifies pinned zips
./packaging/build-runtime.sh            # runtime.zip + manifest
./scripts/build-client.sh               # Windows launcher
./scripts/build-linux-voice.sh          # Linux desktop voice client
(cd client/core && cargo test)          # 41 tests
cp client/target/x86_64-pc-windows-gnu/release/BlurOnline.exe dist/
cd dist && sha256sum BlurOnline.exe > SHA256SUMS
```

Cross-build environment used here: Rust stable + `x86_64-pc-windows-gnu`
target, mingw at `~/.local/xwin/x86_64-w64-mingw32-cross`, eframe 0.31.1 with
the `glow` backend.

## Where things live on the relay

```
/opt/easytier/current                     → releases/2.6.4
/opt/easytier/health-check.sh
/etc/easytier/easytier.env                non-secret config
/etc/easytier/secret.env                  0600 root, ET_NETWORK_SECRET
/etc/systemd/system/easytier-blur.service
/etc/systemd/system/blur-online-firewall.service
/usr/local/sbin/blur-online-firewall.sh
```

Linux client:

```
/opt/blur-online/runtime/2.6.4/        EasyTier 2.6.4
/etc/blur-online/secret.env            0600 root
/etc/systemd/system/blur-online.service
/usr/local/bin/blur-online             on/off/status/lobby
/usr/local/lib/blur-online/blur-online-broadcast
/usr/local/lib/blur-online/blur-online-netwatch
/usr/local/lib/blur-online/blur-online-voice
/etc/systemd/system/blur-online-netwatch.{service,timer}
```

Server repo scripts: `server/deploy.sh`, `update.sh`, `rollback.sh`,
`health-check.sh`.

## If the Windows test fails

Work through these in order, and record findings in `progress.md`:

1. **App launches, connects, players appear** but no lobby → the discovery
   relay is the suspect. Check `Discovery bridge` state and the WinDivert
   driver (`sc query WinDivert`). Try BlurLink join mode as a fallback and
   compare.
2. **App does not launch** → UAC/manifest, SmartScreen, OpenGL. Try
   `--selftest` from a console to isolate GUI problems.
3. **TUN/wintun fails** → another VPN holds the adapter name `EasyTier`; change
   `--dev-name`, or close the other client.
4. **Firewall rules missing** → `netsh advfirewall firewall show rule
   name=BlurOnline-EasyTier-UDP-In`; check the launcher log for the netsh error.

If Blur's discovery turns out to need payload rewriting (the open question in
BlurLink's research), the fallback is BlurLink 0.3.0 in join mode, which
requires .NET 10 and must not run simultaneously. Do not bundle it without
testing both paths.

## Known rough edges (acceptable, documented)

* Unsigned exe → SmartScreen warning.
* Secret embedded → revocation by rotate+rebuild.
* Server journal holds the secret.
* EasyTier relays all UDP broadcasts (not only 50001).
* GUI is intentionally simple; no tray icon, no auto-update.
* `--selftest` writes `%LOCALAPPDATA%\BlurOnline\selftest.txt` and exits.

## Rollback

Server: `server/rollback.sh` (restores the previous release symlink and
restarts). Client: keep the previous `BlurOnline.exe` and its SHA256; it embeds
its own runtime, so downgrading is just running the old file.
