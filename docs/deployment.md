# Deployment and operations

The relay runs on any x86-64 or ARM64 Linux server with systemd and a public address.
The commands below use an SSH alias called `relay` for it. Docker is not used.

## Installed layout

| Path | Purpose |
| --- | --- |
| `/opt/easytier/releases/2.6.4/` | pinned `easytier-core`, `easytier-cli` |
| `/opt/easytier/current` | symlink to the active release |
| `/opt/easytier/health-check.sh` | diagnostic script (run with `sudo`) |
| `/etc/easytier/easytier.env` | non-secret configuration (`0640 root:easytier`) |
| `/etc/easytier/secret.env` | `ET_NETWORK_SECRET`, `0600 root:root` |
| `/etc/easytier/backups/<UTC-stamp>/` | config/unit backups made by deploy |
| `/etc/systemd/system/easytier-blur.service` | relay unit |
| `/etc/systemd/system/blur-online-firewall.service` | TUN input guard |
| `/usr/local/sbin/blur-online-firewall.sh` | guard implementation |
| `/var/log/easytier/` | EasyTier file logs (`easytier` user, `0750`) |
| `/var/lib/easytier/` | service state/home |
| `easytier` system user | runs the relay, no shell |

## Deploy / update / rollback

All scripts are idempotent and safe to re-run. Run them from this repository:

```sh
# first install or reinstall 2.6.4
# (the script needs its config/ and systemd/ folders beside it)
scp -r server relay:/tmp/blur-server && ssh relay 'sudo bash /tmp/blur-server/deploy.sh'

# update to a newer pinned release (argument: version sha256-of-the-linux-zip-for-its-cpu)
scp -r server relay:/tmp/blur-server && ssh relay 'sudo bash /tmp/blur-server/update.sh 2.6.5 <sha256>'

# roll back to the previous release recorded at deploy time
scp server/rollback.sh relay:/tmp/ && ssh relay 'sudo bash /tmp/rollback.sh'
```

`deploy.sh` refuses to stomp on an unrelated listener bound to 11010, verifies
the release SHA256, backs up the current configuration, creates the service
user once, generates the network secret only if missing, installs both units,
enables them at boot and restarts them. It never touches other services.

> The scripts download from GitHub on the server. The pinned Linux zip SHA256
> is `61b659eaedba658fa66fe47d17e1426cdd77e5d02fa15fed447bb4357c09dfd6`
> for x86-64 and `f533ec25a7ea714e09f645615012200278058525795cc3bb690ff011aec1a70f`
> for ARM64.

## Health check

```sh
ssh relay 'sudo /opt/easytier/health-check.sh'
```

It checks the unit states, version, listeners, loopback-only RPC, the TUN
address, the iptables guard, node JSON, peers, memory and recent warnings.
Expected output on a healthy relay: every line `[ OK ]`, `connected peers: 0`
when nobody is playing, and no output under "recent errors". A deliberate
crash-recovery test (`systemctl kill -s KILL`) leaves one
`Main process exited, code=killed, status=9/KILL` line in the journal until it
rotates; that entry is expected, not a current fault.

## Logs

```sh
ssh relay 'sudo journalctl -u easytier-blur.service -n 100 --no-pager'
ssh relay 'sudo tail -f /var/log/easytier/easytier.log'
```

EasyTier logs its full config at info level on startup, and that dump contains
`network_secret`. The journal is therefore readable only by the host's
administrators — the same people who can read `/etc/easytier/secret.env`.
The Windows client does **not** keep that dump: it pipes the child's output
through a redactor and keeps upstream file logging at `warn`.

## Credentials

The network secret is generated once on the server with
`openssl rand -base64 32`, stored root-only, and copied into the local
`.secrets/network.env` for the client build. It is embedded in
`BlurOnline.exe`.

Retrieve it only when you need to rebuild:

```sh
ssh relay 'sudo cat /etc/easytier/secret.env'   # do not paste into chat/docs
```

### Rotate after a leak

```sh
ssh relay 'sudo rm /etc/easytier/secret.env'
ssh relay 'sudo bash /tmp/blur-server/deploy.sh' # generates a new secret
ssh -t relay 'sudo cat /etc/easytier/secret.env'   # copy value into .secrets/
./scripts/build-client.sh                        # rebuild and redistribute
```

Everyone on the old secret is cut off as soon as the service restarts; they
need the new executable. Old clients will keep retrying and stay isolated.

## Security group and host firewall

The relay needs **inbound UDP 11010 and TCP 11010** from the internet. Open
both in the cloud firewall; both paths were verified from
outside (a UDP-only client established a `p2p`/`udp` tunnel, and a TCP connect
to 11010 succeeded). Other services on the host are left unchanged.

The host's iptables chain `BLURONLINE_TUN` accepts only ICMP from
`easytier0` and drops everything else, so a member cannot reach sshd or the
host's web services through `10.77.50.1`. A raw-table rule does the same before
Docker can redirect published ports. The guard also opens port 11010 in the
host firewall; the cloud firewall is separate.

## Reboot behavior

Both units are `enabled`; `easytier-blur.service` has `Restart=always` with
`RestartSec=5s`. A reboot was intentionally not performed during this work
because the host runs unrelated production services. Boot-time start was
verified through `systemctl is-enabled`; crash recovery was verified separately
with `systemctl kill -s KILL easytier-blur.service`.

## Troubleshooting the server

| Symptom | Check |
| --- | --- |
| service flapping | `journalctl -u easytier-blur.service -n 100` |
| port not listening | `ss -lntup \| grep 11010`, unit logs |
| clients isolated | secret mismatch? `sudo cat /etc/easytier/secret.env` vs build; check `private-mode`/whitelist |
| overlay can reach host services | `sudo iptables -S BLURONLINE_TUN` must end in DROP |
| high memory | relay RSS is ~31 MB idle; a small server is enough |
