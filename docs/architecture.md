# Architecture

## Goals

* One executable for players. No IP entry, no account, no config file editing.
* Closed protocol: membership requires a 256-bit secret; no internet exit,
  no proxying of other subnets.
* Prefer direct peer-to-peer paths, fall back to the relay when NAT or firewalls
  prevent them.
* Leave the relay host's other services untouched and unreachable from the
  overlay.
* Be honest about what has and has not been verified.

## Components

```
┌──────────────────────────── Windows player ────────────────────────────┐
│ BlurOnline.exe (Rust + egui)                                          │
│  ├─ embedded: network secret, relay endpoint, runtime.zip (13.7 MB)   │
│  ├─ engine thread: spawns/monitors easytier-core, polls its JSON RPC   │
│  ├─ extracts runtime to Program Files\Blur Online\runtime\2.6.4       │
│  ├─ verifies every file against packaging/runtime-manifest.json       │
│  ├─ creates narrow Windows Firewall rules (netsh)                     │
│  └─ launches Blur.exe de-elevated through Explorer                    │
└───────────────────────────────────────────────────────────────────────┘
             │ encrypted EasyTier tunnel (AES-GCM)
             │ UDP 11010 preferred, TCP 11010 fallback, P2P or relayed
┌────────────▼──────────────────── Relay server ────────────────────────┐
│ easytier-blur.service (native, hardened)                              │
│  easytier0 = 10.77.50.1/24, DHCP allocator                            │
│  listeners tcp/udp 0.0.0.0:11010                                      │
│  RPC 127.0.0.1:15888 (loopback only)                                  │
│  private-mode, relay whitelist = blur-online, no exit node            │
│ blur-online-firewall.service                                          │
│  iptables BLURONLINE_TUN: allow ICMP, drop everything else inbound    │
└───────────────────────────────────────────────────────────────────────┘
```

## Linux player (Lutris / Wine)

Blur runs under Lutris/Wine, but the Windows launcher's kernel pieces do not:
Wine has no TUN adapter or WinDivert driver. The Linux side is a native
component instead:

```
Blur under Lutris/Wine
        │ ordinary Linux sockets (UDP 50001 discovery, 3074 gameplay)
        ▼
native EasyTier 2.6.4 (systemd, blurtunnel user, TUN easytier0, 10.77.50.254)
        │ encrypted tunnel to <relay-address>:11010
        ▼
Windows host running BlurOnline.exe (WinDivert broadcast relay)
```

A 10-second timer restarts EasyTier when the default-route address changes,
because 2.6.4 otherwise keeps binding to the local IP it captured at connect
time.

EasyTier's WinDivert broadcast capture is Windows-only, but EasyTier on any
platform forwards a TUN packet for `255.255.255.255` to every peer. Linux
would send Blur's discovery broadcast out of Wi-Fi/Ethernet, so the service
adds a `255.255.255.255/32 dev easytier0` route while it runs
(`blur-online-broadcast`). Blur's own query, with its own request ID, reaches
the Windows host from `10.77.50.254:50001`; the host answers unicast and Blur
accepts the answer because the ID matches. The reply embeds the host's overlay
gameplay endpoint, so no NAT or payload rewrite is involved.

## Virtual network

| Item | Value |
| --- | --- |
| Network name | `blur-online` |
| Subnet | `10.77.50.0/24` |
| Relay | `10.77.50.1` (`blur-relay`) |
| Players | Windows: leased by EasyTier DHCP from `.2`; Linux: fixed `10.77.50.254` |
| Public endpoint | `<relay-address>:11010` (TCP and UDP) |
| Encryption | EasyTier default (AES-GCM), 256-bit network secret |

Windows clients use `--dhcp true`, so no per-player configuration is needed.
The Linux PC (one known machine) is pinned to `10.77.50.254`. EasyTier hands a
fresh client `.2` before it has seen the other players' routes; when two
clients both take `.2` the relay cannot route between them, and a
Windows-hosted lobby becomes invisible to Linux. Only the first pick is
deterministic, so `.254` (the last pick) is effective; a Windows client
could still take it once `.2`–`.253` are in use, which the launcher handles by
moving. The relay is identified in
the UI by hostname, not by the editable virtual IP.

## Data flow

1. On launch, the launcher extracts the pinned EasyTier runtime, verifies its
   SHA256 manifest, then starts `easytier-core.exe` with the embedded secret in
   `ET_NETWORK_SECRET` (environment only, never argv).
2. The client connects to the relay over UDP, then TCP if needed
   (`--peers udp://… tcp://…`). The relay authenticates the secret; a wrong
   secret produces an isolated node that sees no peers.
3. EasyTier performs UDP/TCP hole punching. Peer entries report `p2p` for a
   direct path or `relay(N)` when traffic is relayed.
4. Both sides run EasyTier's Windows UDP broadcast relay (WinDivert). Blur's
   LAN discovery broadcast (`255.255.255.255:50001`) is captured, forwarded
   over the tunnel, re-injected on the other PC, and the source address is
   rewritten to the sender's virtual IP.
5. Blur replies to the virtual IP and the game's gameplay traffic (UDP 3074)
   follows the same tunnel. Peer-to-peer traffic never leaves the tunnel
   unencrypted; the relay only sees ciphertext.
6. The launcher polls `easytier-cli -o json peer` every three seconds for
   status, peers, latency and loss. NAT type and counters (`node`, `stats`)
   refresh every 30 seconds, or about every 5 while Diagnostics is in view,
   because each call starts a whole process. Two missed polls keep the last
   state; twelve in a row restart EasyTier. The launcher never logs the raw JSON (the `node`
   dump includes the secret).

## Launcher internals

* `client/core` — dependency-light library with unit tests:
  * `protocol.rs`: tolerant EasyTier 2.6.4 JSON parsing (`"-"`, `"1.44 kB"`,
    `"0.0%"`), role classification (`Local`/server/direct/relay)
  * `runtime.rs`: path-traversal-safe zip extraction, SHA256 verification,
    atomic promotion, every file re-hashed at each start
  * `settings.rs`: JSON settings with atomic replace
  * `firewall.rs`: netsh argv generation (pure, testable)
  * `redact.rs`: scrubs EasyTier's config dump out of captured logs
  * `provision.rs`: build-time embedded endpoint/secret
* `client/launcher` — GUI + supervision:
  * `engine.rs`: process lifetime, exponential backoff (2 s → 30 s), RPC
    polling, stdout/stderr capture with redaction, relay peer detection, adaptive
    broadcast-relay state
  * `app.rs`: Play / Players / Diagnostics / Settings views, one-button
    tunnel on/off, host/join/launch, rate and jitter computation, modals,
    toasts
  * `platform.rs`: single-instance mutex, UAC check, firewall apply/remove,
    WinDivert-ownership marker, cleanup/uninstall, Explorer launch
  * `game.rs`: Blur detection (registry uninstall keys, Steam libraryfolders,
    known paths), size sanity check, de-elevated launch

The Windows engine publishes only the latest snapshot on commands, status
changes and polls. Each child has its own six-line redacted console tail
and startup flags. The supervisor tracks relay bind failures independently
of the displayed lines. It requires two failures within ten seconds and
clears them when a direct player or the relay is available.
The optional [voice room](voice.md) uses the same overlay. The Windows
launcher and Linux voice app share the audio worker and speaker panel in
`client/voice`. Each participant binds UDP 50124 on its overlay IP and
sends a numbered probe every 500 ms. Each BVO2 acknowledgement must match
the peer, session and an outstanding probe. A peer expires three seconds
after its last confirmed probe was sent. Microphone state has its own
counter so delayed packets cannot undo a newer mute. Audio from a newer
generation confirms unmute even if the state announcement was lost.

A missing or stale peer table closes audio and the socket. The worker
captures 20 ms mono frames at 48 kHz and encodes once per frame. Each
speaker has a six-packet queue with a 20–60 ms target based on recent
frame spacing. The receiver tries Opus in-band recovery for a missing
frame and conceals up to two gaps. It skips old speech after a stall and
remembers played sequence numbers across silence.

## Trust boundaries

| Boundary | Protection |
| --- | --- |
| Player ↔ player | EasyTier encryption, secret-authenticated membership |
| Player ↔ relay | same; relay forwards ciphertext |
| Overlay → relay host services | TUN input chain drops everything except ICMP |
| Internet → relay | only 11010 is intentionally exposed; RPC is loopback |
| Launcher → local system | UAC elevation, program-scoped firewall rules, no service installs other than WinDivert's own driver (removed on uninstall if we created it) |
| Logs → reader | secret redacted from captured EasyTier output; raw JSON never logged |

## Deliberate non-goals

* No exit node or internet routing through the relay.
* No proxy of the host's LAN or cloud metadata endpoints.
* No game files, no game modification, no anti-cheat bypass.
* No BlurLink integration in v1: BlurLink is a .NET 10 GUI with its own
  WinDivert helper and must never run at the same time as the built-in relay.
  It remains a documented fallback, not a dependency.
