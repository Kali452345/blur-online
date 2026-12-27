# Third-party notices

Blur Online itself is MIT licensed (see `LICENSE`). `BlurOnline.exe` embeds a
verified archive that contains the following upstream components.

## Bundled in `packaging/runtime.zip`

| Component | Version | Licence | Source |
| --- | --- | --- | --- |
| `easytier-core.exe`, `easytier-cli.exe` | 2.6.4 | LGPL-3.0 | https://github.com/EasyTier/EasyTier/tree/v2.6.4 |
| `wintun.dll` | 0.14.x (as shipped by EasyTier 2.6.4) | GPL-2.0 | https://www.wintun.net/ / https://github.com/WireGuard/wintun |
| `WinDivert64.sys` | 2.x (as shipped by EasyTier 2.6.4) | LGPL-3.0 or GPL-2.0 (dual) | https://github.com/basil00/WinDivert |
| `Packet.dll` | Blur Online shim | MIT | `packaging/shims/packet/packet_stub.c` in this repository |

Licence texts are included inside the bundle under `LICENSES/`:
`EasyTier-LGPL-3.0.txt`, `Wintun-GPL-2.0.txt`, `WinDivert-LICENSE.txt`,
`PACKET-DLL-SHIM.md`, `NOTICE.txt`.

* EasyTier is used unmodified, as separate executables invoked by the launcher.
  Its source is available at the link above. If you modify and redistribute
  EasyTier, LGPL-3.0 obligations apply to that modified library.
* Wintun and WinDivert are separate components loaded by EasyTier; this
  launcher does not link against them.
* `Packet.dll` is **not** Npcap and contains no Npcap code. It is a ~10 KB
  compatibility shim that satisfies an unused static import of `pnet_datalink`
  in upstream `easytier-core.exe`. See `packaging/shims/packet/README.md`.

## Not bundled

| Component | Why |
| --- | --- |
| Npcap / `Packet.dll` from Nmap | Licence forbids redistribution without an OEM agreement; replaced by the shim above. |
| BlurLink | Optional, mutually exclusive fallback. .NET 10 GUI; would overlap the built-in WinDivert relay. |
| Blur (2010) and any game files | Never redistributed or modified. |
| .NET runtime | Not needed; the launcher is native Rust. |

## Development-only

The repository's `third-party/` directory (gitignored) contains EasyTier source
and BlurLink source used for research. They are not part of the shipped
artifact.

## Build inputs (SHA256)

```
easytier-linux-x86_64-v2.6.4.zip    61b659eaedba658fa66fe47d17e1426cdd77e5d02fa15fed447bb4357c09dfd6
easytier-windows-x86_64-v2.6.4.zip  27af91e270e554709b048bd32327fefd2dfce5062ae1e8701af7550c6f525f84
```

`packaging/runtime-manifest.json` records the SHA256 of the assembled
`runtime.zip` and of every file inside it; the launcher verifies them before
use.

## Native voice

The Windows launcher and Linux voice app link the following audio components.
They are built separately from the EasyTier runtime archive.

* [miniaudio 0.11.23](https://github.com/mackron/miniaudio/tree/0.11.23),
  David Reid, MIT-0.
* [Opus 1.6.1](https://opus-codec.org/) via opusic-sys 0.7.9,
  [BSD licence](third-party/licenses/Opus-BSD.txt).
* [opus 0.4.0](https://github.com/SpaceManiac/opus-rs),
  [MIT licence](third-party/licenses/opus-rs-MIT.txt).
* [getrandom 0.3.4](https://github.com/rust-random/getrandom),
  [MIT licence](third-party/licenses/getrandom-MIT.txt).

Mumble is an optional external compatibility tool and is not distributed.
