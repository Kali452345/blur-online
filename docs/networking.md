# Networking

## Address plan

| Address | Owner |
| --- | --- |
| `10.77.50.0/24` | virtual LAN |
| `10.77.50.1` | relay (`blur-relay`), DHCP allocator |
| `10.77.50.2` – `10.77.50.254` | allocation pool; Windows players lease here, `.254` is normally the Linux PC |
| `10.77.50.254` | the Linux PC, fixed |

Windows players never type an address. The launcher starts EasyTier with
`--dhcp true`, which leases an address from `10.77.50.0/24`.

The Linux PC uses a fixed `10.77.50.254`. EasyTier 2.6.4's allocator
(`instance.rs`, `check_dhcp_ip_conflict`) gives a fresh client the first
address it believes is free — `.2` when it has only learned the relay's route — so two clients that connect close together can both take
`.2`. The relay then cannot tell them apart and unicast between them stops —
a Windows-hosted lobby never answers the Linux discovery query.

The allocator is deterministic: it takes the lowest address that is not
`.0`, not `.255` and not in a known route, and re-checks every 5–10 seconds,
moving itself if a peer turns out to own the same address. `.254` is
allocatable, but only after `.2`–`.253` are all taken, so it is a safe
default rather than an untouchable one. If it ever clashes
anyway, Windows detects it and moves itself, and the Linux helper refuses to
send to its own address.

When several Windows clients see the same collision, the lowest peer ID
in string order keeps its lease. The others rank their replacement choices
within .32–.239. Windows always yields .254 in a collision with Linux.

## Ports

[Voice](voice.md) uses peer-to-peer UDP 50124 on the overlay. The launcher
allows that port only for itself with local and remote addresses in
10.77.50.0/24. The relay only forwards the normal EasyTier transport.

### Relay (`<relay-address>`)

| Port | Proto | Exposure | Purpose |
| --- | --- | --- | --- |
| 11010 | UDP | internet | primary EasyTier transport, hole punching |
| 11010 | TCP | internet | fallback when UDP is blocked |
| 15888 | TCP | `127.0.0.1` only | management RPC |
| 22 | TCP | internet | existing SSH, unchanged |

No other port is opened for Blur Online. The relay does not route internet
traffic and does not proxy the host's LAN or the cloud metadata service.
Players' clients also pass `--disable-upnp true`: no UPnP/NAT-PMP port mapping
is requested on their routers. EasyTier still attempts UDP/TCP hole punching
and uses the relay when a direct path is impossible.

### Windows client

| Rule | Direction | Scope |
| --- | --- | --- |
| `BlurOnline-EasyTier-UDP-In` | in | `easytier-core.exe`, UDP/11010, any profile |
| `BlurOnline-EasyTier-TCP-In` | in | `easytier-core.exe`, TCP/11010, any profile |
| `BlurOnline-Voice-UDP-In` | in | `BlurOnline.exe`, UDP 50124 on both ends, local and remote `10.77.50.0/24` |
| `BlurOnline-Blur-UDP-In` | in | `Blur.exe`, UDP, remote `10.77.50.0/24`, any profile |

Rules are deleted and re-added on every connect, so duplicates cannot stack.
They are narrow: the EasyTier rules are program-scoped, and Blur may only
receive UDP from the overlay, not from the physical LAN or the internet.

## Path selection

EasyTier gathers several candidate paths per peer:

* direct UDP (preferred, lowest latency)
* direct TCP (when UDP is filtered)
* relayed through `10.77.50.1` (`cost = relay(N)`)

`--latency-first true` biases selection toward the lowest-latency path. A
symmetric NAT on both ends may force relaying; that is expected and still
playable for a co-op LAN game, at the cost of one extra hop.

Observed in testing from a European client to the relay: `p2p` over UDP with
~200–230 ms RTT, and `p2p` over TCP with ~200 ms RTT. Client-to-client latency
is lower when a direct path is found, higher when relayed.

## Blur discovery

Blur's LAN browser:

* broadcasts a 24-byte request to `255.255.255.255:50001`
* hosts answer with a 160-byte reply (`50001 → 50001`) that embeds host
  endpoints and gameplay port `3074`

EasyTier 2.6.4 on Windows includes a UDP broadcast relay built on WinDivert
(`--enable-udp-broadcast-relay true`). It captures local broadcast datagrams,
forwards them to the other peers, and re-injects them with the sender's virtual
IP as the source. Because the source is a `10.77.50.x` address, replies and
subsequent gameplay traffic are routed back through the tunnel.

Requirements for this to work:

* both players' launchers are elevated (WinDivert needs administrator rights),
* the `WinDivert64.sys` shipped inside the bundle is present next to
  `easytier-core.exe`,
* the discovery bridge is enabled in Settings (default) and shows
  `on`/`waiting` in Diagnostics,
* on the **host**, Windows Firewall lets the query reach Blur.exe. The
  EasyTier adapter is an unidentified network, which Windows treats as
  Public; a Block rule for Blur.exe (created when Blur's first-run prompt is
  answered without ticking Public) overrides `BlurOnline-Blur-UDP-In`. The
  launcher detects such rules and offers **Allow Blur** in Diagnostics.
  Joining is not affected, because Windows admits unicast replies to a
  broadcast the PC just sent,
* BlurLink, Radmin, Hamachi or another broadcast relay is **not** running at
  the same time — overlapping relays duplicate or rewrite packets.

The relay only ever forwards the **searching** PC's query; the host's answer
is ordinary unicast. Blur's query carries an 8-byte request ID (offset `0x0C`)
that the host echoes, so the query must be Blur's own: a synthetic query gets
an answer Blur ignores.

EasyTier 2.6.4 builds the relay's WinDivert filter from the PC's physical
addresses once, when the tunnel adapter is created. After a Wi-Fi change the
filter no longer matches, so the launcher restarts EasyTier when the address
it uses to reach the relay changes (confirmed on two polls, 5 s apart).

### Linux

Linux EasyTier has no WinDivert capture, but its packet path forwards any
packet the TUN hands it for `255.255.255.255` (or `10.77.50.255`) to every
peer. `blur-online.service` therefore adds `255.255.255.255/32 dev easytier0`
while it runs, so Blur's own query (with its own request ID) enters the
tunnel with source `10.77.50.254`. Incoming queries from a Windows joiner
arrive on `easytier0` as broadcasts and need nothing extra.

The Diagnostics tab shows `udp_broadcast_relay_packets_captured/forwarded` when
the relay has seen traffic. `waiting` means no counter yet; `failed` means
WinDivert did not start (usually lost elevation or a driver conflict).

## MTU and fragmentation

EasyTier's default tunnel MTU (1380) fits inside a 1500-byte physical MTU with
the EasyTier header. Blur's discovery packets are tiny; gameplay traffic is
small UDP. No manual MTU change is needed. If a specific ISP path fragments,
`--mtu 1300` can be added to the client arguments as a fallback.

## What the relay can see

The relay forwards **encrypted** EasyTier frames. It knows peer IDs, virtual
IPs, packet sizes and timing; it cannot read Blur traffic or the network
secret. Its RPC and TUN are not reachable from the overlay, and the unit runs
as an unprivileged system user with only `CAP_NET_ADMIN` and
`CAP_NET_BIND_SERVICE`.
