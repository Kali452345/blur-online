# Notes for agents working on Blur Online

## Non-negotiables

1. **Never print, log or commit the network secret.** It lives in
   `.secrets/network.env` locally and `/etc/easytier/secret.env` on the relay.
   Commands that read it must not echo it (no `set -x`, no shell tracing, no
   `cat` on the secret). When checking that a build embeds it, compare bytes and
   print only yes/no.
2. **Do not claim gameplay is verified.** No Windows host or Blur install is
   available here. See `docs/testing.md`; keep that page truthful.
3. **Do not modify unrelated relay services.** The host may run
   other services. Only touch `/opt/easytier`, `/etc/easytier`,
   `/etc/systemd/system/{easytier-blur,blur-online-firewall}.service`,
   `/usr/local/sbin/blur-online-firewall.sh`, `/var/log/easytier`,
   `/var/lib/easytier`.
4. **Never bundle Npcap.** `Packet.dll` is our own shim
   (`packaging/shims/packet/`). Keep it that way.
5. **Never bundle or modify Blur.** The launcher detects and launches the
   installed game only.
6. **Do not run BlurLink and the built-in broadcast relay together.**

## Layout

* `client/core` — pure-ish logic with unit tests (`cargo test` from
  `client/core`). Add tests here, not in the GUI.
* `client/launcher` — GUI (`app.rs`), supervision (`engine.rs`), Windows glue
  (`platform.rs`, `game.rs`). Release build uses LTO + `panic=abort`.
* `linux/` — native Linux service, on/off helper, discovery route helper,
  installer.
  Windows hosts; Linux joins. See `docs/linux.md`.
* `packaging` — `build-runtime.sh`, manifest, shim.
* `server` — idempotent deploy/update/rollback and health check. Keep them
  re-runnable and safe for a production host.
* `scripts` — fetch third-party, cross-build, live relay test.

## Build / test

```sh
cd client/core && cargo test                 # 41 tests, no Windows needed
./packaging/build-runtime.sh                 # needs third-party/dist
./scripts/build-client.sh                    # windows-gnu cross build
bash -n linux/blur-online && sh -n linux/blur-online-broadcast  # Linux helpers
```

The client build needs `BLURONLINE_*` env from `.secrets/network.env`; the
script handles it. `runtime.zip` is gitignored, so a fresh clone must run
`scripts/fetch-third-party.sh` then `packaging/build-runtime.sh`.

## Style

* Rust 2021, no `unwrap()` on user/host input paths; prefer `Result` with
  human-readable errors. Existing code uses small focused modules and tolerant
  parsing.
* UI copy is short, sentence case, no exclamation marks, no fake progress.
* Comments explain *why* (protocol quirks, security choices), not *what*.
* Logs: include peer/IP/state, never secrets or raw `easytier-cli node` JSON.

## Facts verified against EasyTier 2.6.4

* CLI flags used by the client were checked against `easytier-core --help`.
* Peer JSON keys and units are handled in `client/core/src/protocol.rs` and
  covered by tests.
* Windows broadcast relay is Windows-only; its metrics only appear after the
  first captured packet, so the launcher also reads the start/failure lines
  from the child log.
* Linux EasyTier has no broadcast *capture*, but it forwards any TUN packet
  for `255.255.255.255` to every peer (`peer_manager.rs`,
  `is_all_peers_broadcast_ipv4`). `blur-online-broadcast` adds a
  `255.255.255.255/32 dev easytier0` route so Blur's own query enters the
  tunnel. Lab-verified with two 2.6.4 nodes in namespaces; not verified with
  Wine/Blur.
* Blur's query carries an 8-byte request ID at offset `0x0C` that the host
  echoes (BlurLink `docs/packet-research.md`). Never synthesise a query: a
  made-up ID gets an answer Blur ignores. That is why the old replay nudge
  was removed.
* Windows Firewall: the EasyTier adapter is an unidentified (Public) network.
  A Block rule for Blur.exe from Blur's first-run prompt beats our allow rule
  and hides a Windows-hosted lobby; joining still works because Windows lets
  replies to its own broadcasts in. The launcher detects and offers to
  disable such rules. Pass netsh arguments with `raw_arg`.
* `easytier-cli node` embeds the secret in `config`; parse only known fields.
* EasyTier 2.6.4 pins outgoing sockets to the local IP from connect time; a
  Wi-Fi change breaks reconnection until the process restarts. Linux uses
  `blur-online-netwatch.timer` (physical LAN addresses only); Windows restarts
  only when `bind addr fail` names the relay endpoint and no relay peer is
  present. Stale link-local addresses on unused adapters are harmless.
* EasyTier 2.6.4's DHCP allocator (`instance.rs`, `check_dhcp_ip_conflict`)
  deterministically takes the first free address it knows (`.2` for a fresh
  client), never `.0`/`.255`, and re-checks every 5–10 s. It relies on route
  convergence to detect collisions; `.254` is allocatable but last in line. The Linux PC is therefore fixed at
  `10.77.50.254`; the Windows launcher moves to `.32-.239` if a peer already
  owns its address. Do not put any client back on plain DHCP without reading
  `docs/networking.md`.

## Before changing the relay

* Re-run `ssh relay 'sudo /opt/easytier/health-check.sh'` before and after.
* Keep `ET_LISTENERS` comma-separated.
* Keep RPC on loopback, `private-mode`, whitelist `blur-online`, no exit node.
* Keep the `BLURONLINE_TUN` guard; it is the only thing keeping the host's
  services off the overlay.
* A reboot test is allowed only with the owner's approval; crash-restart is a
  safe substitute.
