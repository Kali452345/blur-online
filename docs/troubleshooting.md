# Troubleshooting

Start here: **Diagnostics → Copy diagnostics** (no secret included) and
`%LOCALAPPDATA%\BlurOnline\logs\launcher.log`.

## Launcher

| Symptom | Cause / fix |
| --- | --- |
| Nothing happens after double-click | UAC was declined. Run `BlurOnline.exe` again and approve the prompt. |
| "Windows protected your PC" | Unsigned build. **More info → Run anyway**, or verify SHA256 first. |
| "Blur Online is already open" | Another instance owns the single-instance mutex. Check the taskbar / Task Manager. |
| "The bundled networking runtime could not be prepared" | Antivirus removed or quarantined an extracted file, or the disk is full. Add an exclusion for `C:\Program Files\Blur Online`, then restart the launcher; it repairs the files. |
| Window opens but is blank / crashes | Graphics driver/OpenGL problem. Update the GPU driver; the app uses OpenGL (no DirectX). |
| Very slow start | First run extracts 13.7 MB and hashes it; later runs only re-check the hashes. |

## Connection

| Symptom | Cause / fix |
| --- | --- |
| Stays **Connecting** | UDP/TCP 11010 blocked on the player's network. EasyTier falls back to TCP; if both fail, try another network (phone hotspot) to confirm. |
| **Relay stays on waiting** | `<relay-address>:11010` is down or its firewall changed. From a PC: `Test-NetConnection <relay-address> -Port 11010`. |
| Online but **no virtual IP** | No lease yet. Disconnect, reconnect; check the relay's health. Windows clients allocate from `10.77.50.2` upward. |
| Status shows a peer with **our own overlay address** | Address collision: EasyTier gave both clients `.2` before their routes converged and unicast stops. The Linux PC is fixed at `.254`, so this should not happen; if it does, restart the tunnel (`sudo systemctl restart blur-online`). The Windows launcher detects the clash and moves itself to a free address. |
| Reconnecting in a loop | Look at the log tail. Common causes: another VPN client holding the TUN/adapter, endpoint security blocking WinDivert, or the relay being restarted. |
| Online, but Players stays 0 | The other PC is not connected, uses a different (old) executable with a rotated secret, or its EasyTier process failed. Compare Diagnostics on both sides. |
| Players shows 1 but no lobby | The other side is connected but not running Blur, or discovery bridge is `failed`. See below. |

## Blur discovery / lobbies

| Symptom | Cause / fix |
| --- | --- |
| Discovery bridge **failed** | WinDivert did not start. Re-launch the app as administrator (the manifest normally forces this). Check whether another app (BlurLink, Radmin, Hamachi, a packet tool) already owns WinDivert; close it. |
| Discovery bridge stays **waiting** | No broadcast seen yet. Open Blur's **Multiplayer → LAN** screen; the counter should tick. If not, Blur may be binding only the physical adapter — try the other hosting direction. |
| Others can host, nobody sees **your** lobby (Windows host) | Windows Firewall blocks Blur.exe on public networks, and the tunnel is one. Diagnostics shows **Windows Firewall blocks Blur**; click **Allow Blur**. Manually: `Get-NetFirewallRule -Direction Inbound -Action Block \| Get-NetFirewallApplicationFilter \| ? Program -like '*Blur*'`. Also check that "Block all incoming connections" is off for Public networks. |
| Lobby appears for one side only | Have the other player host instead. NAT/discovery asymmetries exist; BlurLink's own docs describe this for strict NATs. |
| Lobby appears, join fails | Gameplay uses UDP 3074 to the host's virtual IP. Confirm the Blur firewall rule exists (`BlurOnline-Blur-UDP-In`) and that both sides are Online. |
| No lobby at all | Both players must be in Blur's LAN menu, not the main menu; Blur's LAN list refreshes only on that screen. Also confirm both saw Players ≥ 1 before launching. |
| Both use BlurLink too | Stop BlurLink. Never run two broadcast relays at once. |
| "Blur not found" | Use **Change** and select `Blur.exe`. The file must be named `Blur.exe` and be at least 5 MB. |

## Game launch

| Symptom | Cause / fix |
| --- | --- |
| Blur opens but Steam overlay is missing | The game is launched de-elevated through Explorer; if Steam is not running, start it first. |
| Blur starts minimized / behind the launcher | Alt-Tab; the launcher does not force window focus. |
| "Windows could not launch Blur.exe" | The path is gone or blocked by policy. Re-detect the game. |
| Anti-cheat / antivirus complains | The launcher embeds a networking runtime and loads WinDivert. Add an exclusion or verify the SHA256. Blur's own anti-cheat is not modified. |

## Reset / uninstall

Settings → **Cleanup**:

* *Remove networking components* — stops the tunnel, deletes extracted runtime,
  firewall rules, WinDivert if we installed it, logs; keeps settings and exe.
* *Uninstall Blur Online* — the above plus settings. Delete `BlurOnline.exe`
  manually.

Manual reset: close the app, delete `%LOCALAPPDATA%\BlurOnline` and `C:\Program Files\Blur Online`, run again.

## Client self-test

The launcher supports a non-GUI self-check:

```powershell
.\BlurOnline.exe --selftest
type %LOCALAPPDATA%\BlurOnline\selftest.txt
```

It verifies the embedded zip hash, extracts and re-hashes every runtime file,
checks provisioning, admin rights and game detection. Use it when a friend
reports a broken download.

## Linux / Lutris

| Symptom | Cause / fix |
| --- | --- |
| `BlurOnline.exe` opens then does nothing in Wine | Expected. Wine cannot load the TUN/WinDivert drivers. Use `linux/install.sh` instead. |
| Desktop icon does nothing | The service or polkit rule is missing. Run `sudo ./linux/install.sh` again, then `blur-online status`. |
| `blur-online on` asks for a password | The polkit rule allows only the `wheel`/`sudo` group; add your user to one, or run `sudo systemctl start blur-online`. |
| Tunnel on but no address | Check `blur-online logs`; another VPN may hold `easytier0`, or the relay is unreachable. |
| Changed Wi-Fi and the tunnel still says Online but has no peers | EasyTier is bound to the old local IP. `blur-online-netwatch` restarts it within 10 s; to do it now: `sudo systemctl restart blur-online`. |
| Windows host is online, no lobby | Run `blur-online lobby` (it checks the discovery route and re-adds it if needed), then wait on Blur's LAN screen; Blur queries in bursts. If it still fails, run `sudo tcpdump -ni easytier0 udp port 50001` while Blur's LAN screen is open: no query from `10.77.50.254` means Wine bound Blur's socket to the LAN adapter; queries but no answer from the host point at the Windows host's firewall (next table). |
| `lobby` says no Windows player | The helper excludes the relay and self. Check `blur-online status` shows a peer with a `10.77.50.x` address. |
| Lobby appears, join fails | Confirm the Windows host is in Blur's LAN lobby; the reply should embed its overlay `10.77.50.x:3074`. |
| Turn off should stay off after reboot | `blur-online off` stops it for this boot; `sudo systemctl disable blur-online` makes it permanent. |

## Windows launcher

| Symptom | Cause / fix |
| --- | --- |
| Blur's window flashes and closes when started from the app | Fixed in the current build: the game is started through a temporary shortcut that sets the working directory to the Blur folder. Older builds passed `Blur.exe` straight to Explorer, which used Explorer's folder. Replace `BlurOnline.exe` with the current `dist` build. |
| Tunnel says Online after a Wi-Fi change but nothing connects | EasyTier is still bound to the old adapter address. Current builds detect the `bind addr fail` lines and restart the tunnel on their own; with an older build click **Turn off tunnel**, then **Turn on tunnel**. |
| `Blur was not found in the usual places` | Use **Change** on the Play tab and pick `Blur.exe`. |

## Server

```sh
ssh relay 'sudo /opt/easytier/health-check.sh'
ssh relay 'sudo journalctl -u easytier-blur.service -n 100 --no-pager'
ssh relay 'sudo systemctl restart easytier-blur.service'
```

A relay restart drops every player briefly; clients reconnect automatically.
Changes to `server/config/easytier.env` require `sudo bash -s < server/deploy.sh`
(or a manual copy + `systemctl restart easytier-blur`). Rotating the secret
requires a client rebuild — see [deployment.md](deployment.md#rotate-after-a-leak).
