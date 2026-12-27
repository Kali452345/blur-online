# Voice chat while racing

Voice rooms are opt-in and use a code. Only people with the same code can hear
each other. Windows players can talk without a Linux PC. Each participant sends Opus
audio to the other people who joined. There is no voice server to configure.

## Join

1. Use the same release as your friends. Turn on the tunnel. In Windows open
   **Play**. One person selects **New room** and sends the code; the others
   type it and select **Join voice**. Upper case and dashes do not matter. On Linux run `blur-online voice` or
   choose **Join voice chat** from the tunnel desktop shortcut's actions.
   Leave the voice app open while racing.
2. You join muted. Check the names in the participant list, put on your
   headset and select **Unmute**. Voice activation sends sound above a
   fixed threshold. Check the mic level bar while speaking.
3. On Windows and Linux X11, you can instead check **Hold F8 to talk**,
   then select **Unmute**. Hold F8 while speaking. Switching modes mutes
   you. On Wayland use voice activation and the mute button.
4. Drag the floating panel by its title. Speaking players light up in
   green. **Mute** closes microphone capture. **Silence** and the slider
   next to a player affect only what you hear. Hiding the panel with ×
   keeps voice active. Use **Always on top** to restore it.
5. Select **Leave** to close audio and voice networking without stopping
   Blur. After a tunnel interruption check your mic and rejoin if needed.
   Losing the last confirmed listener also mutes you, even when the tunnel
   stays up. Check the roster before unmuting again. Closing the app ends
   the session.

![Linux voice controls and speaker panel during a simulated conversation](voice-preview.png)

The preview shows the Linux app and floating panel with simulated audio on a
virtual desktop.

## Linux setup

The repository build is `dist/blur-online-voice` for x86-64 Linux. With an
existing tunnel, run `./linux/blur-online voice` in this checkout or update
the command and shortcut for your own account with `./linux/update-client.sh`.
The updater uses `~/.local/bin`, `~/.local/lib/blur-online` and the user
applications directory. Use `sudo ./linux/update-client.sh` for system copies
and the network watcher. Neither update restarts the tunnel. User copies
take precedence when `~/.local/bin` comes first on PATH, so keep them updated.

For a first installation use the full installer, which restarts EasyTier.

```sh
./scripts/build-linux-voice.sh   # only needed to build from source
sudo ./linux/install.sh
blur-online on
blur-online voice
```

## What the indicators mean

* **Ping** measures a round trip between the two voice apps over the tunnel.
  **Jitter** shows how much that round-trip time changes between samples.
  **Loss** is the percentage of unanswered voice probes among completed
  probes in the last 15 seconds. A dash means more samples are needed.
  These measurements exclude the microphone, playback device and game.
* The main panel shows each voice peer. The floating panel prioritizes
  delayed replies, then higher loss and ping. Hover over its readings for
  the player's name. Amber indicates a slow or unstable link. No fresh
  round trip for three seconds removes the player and stops audio to them.

* **Waiting for confirmed tunnel addresses** means there is no current,
  unambiguous peer table. Check the tunnel and look for duplicate IPs.
* **Waiting for friends to join with this code** can also mean that someone
  typed a different code.
* **1 in voice** means you joined and no voice peer has responded yet.
  Player count and voice count are separate. Check both PCs joined voice.
  When the Linux firewall filters the tunnel, allow UDP 50124 only on
  `easytier0` from `10.77.50.0/24`. Windows applies an executable-scoped
  rule for the overlay. No router or relay changes are required.
* If the mic or output fails, set the OS default devices and grant microphone
  access, then leave and rejoin. Use a headset to avoid echo. No acoustic
  echo cancellation is included.
* Use windowed or borderless play for the floating panel. Exclusive fullscreen
  can cover desktop windows. On Wayland the compositor may require **Keep
  Above** or manual placement. The panel does not inject into the game.

## Privacy and load

The network is open, but a voice room is limited to people with its code. The
code is never sent: greetings carry a short proof tied to the sender's address
and session. Someone could still guess a short code offline, so prefer **New
room** over a word, and change rooms if a code leaks. Names come from EasyTier
hostnames and are not a proof of identity. People may join after you unmute. Audio relies on EasyTier's encrypted
tunnel and is not recorded by Blur Online.

The voice worker binds UDP 50124 to the local overlay IPv4. It exchanges
small presence packets with listed playing PCs and sends audio only after
a two-way response. Each active speaker targets 24 kbit/s of encoded audio
per listener plus headers and tunnel overhead. Traffic scales with listeners.
A room holds up to 16 people. Players outside your room get one small greeting
every five seconds.

## Compatibility

The current voice protocol (BVO3) adds room codes. Earlier native clients (BVO1
and BVO2) cannot join. The updated app
warns when it receives an older voice greeting. Tunnel and game discovery
settings are unchanged.

The old Mumble room is separate. If you still need it for an older client,
use `blur-online voice host` on Linux and `blur-online voice join` in another
terminal. Connect manually in Mumble on Windows to `10.77.50.254` port
`64738`. This requires a separate Mumble client and Linux Mumble server
plus OpenSSL. Leave the distribution's system-wide server off. Check the
printed certificate fingerprint before trusting a new server. The room has
no separate password. Keep its files under
`${XDG_STATE_HOME:-$HOME/.local/state}/blur-online/voice` private.
Press Ctrl+C to stop hosting. The host monitor also stops the child if the
tunnel service stops or its interface disappears or changes. Avoid joining
both rooms at once.
