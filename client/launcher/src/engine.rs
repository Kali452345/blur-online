//! EasyTier child-process supervisor and diagnostics poller.

use blur_online_core::diagnose::{
    conflict, missed_poll, AddressWatch, Conflict, Console, MissedPoll,
};
use blur_online_core::protocol::{
    game_players, local_address, parse_node, parse_peers, parse_stats, relay_peer, stat, NodeInfo,
    PeerInfo, StatEntry,
};
use blur_online_core::provision::{
    NETWORK_NAME, NETWORK_SECRET, RELAY_HOSTNAME, SERVER_HOST, SERVER_PORT,
};
use blur_online_core::redact::log_line;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineStatus {
    Idle,
    Starting,
    Connected,
    Reconnecting { attempt: u32 },
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastState {
    Disabled,
    Starting,
    Enabled { forwarded: u64 },
    Failed,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub status: EngineStatus,
    pub virtual_ip: Option<String>,
    pub node: Option<NodeInfo>,
    pub peers: Vec<PeerInfo>,
    pub stats: Vec<StatEntry>,
    pub broadcast: BroadcastState,
    pub log_tail: Vec<String>,
    pub restart_count: u32,
    pub message: String,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            status: EngineStatus::Idle,
            virtual_ip: None,
            node: None,
            peers: Vec::new(),
            stats: Vec::new(),
            broadcast: BroadcastState::Unknown,
            log_tail: Vec::new(),
            restart_count: 0,
            message: String::new(),
        }
    }
}

impl Snapshot {
    pub fn relay_peer(&self) -> Option<&PeerInfo> {
        relay_peer(&self.peers, RELAY_HOSTNAME)
    }

    pub fn players(&self) -> Vec<&PeerInfo> {
        game_players(&self.peers, RELAY_HOSTNAME)
    }

    pub fn is_connected(&self) -> bool {
        self.status == EngineStatus::Connected && self.virtual_ip.is_some()
    }

    pub fn bytes_forwarded(&self) -> f64 {
        stat(&self.stats, "traffic_bytes_forwarded").unwrap_or(0.0)
    }

    pub fn broadcast_captured(&self) -> f64 {
        stat(&self.stats, "udp_broadcast_relay_packets_captured").unwrap_or(0.0)
    }
}

pub enum CommandMsg {
    Connect,
    Disconnect,
    Discovery(bool),
    Shutdown,
}

pub struct EngineHandle {
    tx: Sender<CommandMsg>,
    rx: Arc<Mutex<Option<Snapshot>>>,
    details: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl EngineHandle {
    pub fn spawn(
        core: PathBuf,
        cli: PathBuf,
        log_dir: PathBuf,
        broadcast_relay: bool,
        voice: blur_voice::Link,
    ) -> Self {
        let (ctx, crx) = mpsc::channel(); // commands: UI -> engine
        let srx = Arc::new(Mutex::new(None));
        let stx = srx.clone();
        let details = Arc::new(AtomicBool::new(false));
        let details_wanted = details.clone();
        let thread = thread::Builder::new()
            .name("easytier-engine".into())
            .spawn(move || {
                Engine {
                    core,
                    cli,
                    log_dir,
                    broadcast_relay,
                    rpc_port: pick_rpc_port(),
                    desired: false,
                    child: None,
                    next_attempt: Instant::now(),
                    backoff: 2,
                    restart_count: 0,
                    job: crate::platform::ChildJob::new(),
                    query_failures: 0,
                    last_query: Instant::now(),
                    fresh: false,
                    details_wanted,
                    details_due: false,
                    node_at: None,
                    stats_at: None,
                    stale_bind_restart: None,
                    conflict_restart: None,
                    forced_ip: None,
                    addr_watch: AddressWatch::default(),
                    last_addr_check: Instant::now(),
                    console: Default::default(),
                    snap: Snapshot::default(),
                }
                .run(crx, stx, voice);
            })
            .expect("spawn engine thread");
        Self {
            tx: ctx,
            rx: srx,
            details,
            thread: Some(thread),
        }
    }

    pub fn send(&self, cmd: CommandMsg) {
        let _ = self.tx.send(cmd);
    }

    pub fn poll(&self) -> Option<Snapshot> {
        self.rx.lock().ok()?.take()
    }

    /// NAT type and traffic counters refresh often only while someone is
    /// looking at them.
    pub fn watch_details(&self, on: bool) {
        self.details.store(on, Ordering::Relaxed);
    }

    pub fn shutdown(&mut self) {
        let _ = self.tx.send(CommandMsg::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Engine {
    core: PathBuf,
    cli: PathBuf,
    log_dir: PathBuf,
    broadcast_relay: bool,
    rpc_port: u16,
    desired: bool,
    child: Option<Child>,
    next_attempt: Instant,
    backoff: u64,
    restart_count: u32,
    job: Option<crate::platform::ChildJob>,
    query_failures: u32,
    last_query: Instant,
    /// The last poll produced something the UI has not seen.
    fresh: bool,
    details_wanted: Arc<AtomicBool>,
    details_due: bool,
    node_at: Option<Instant>,
    stats_at: Option<Instant>,
    stale_bind_restart: Option<Instant>,
    conflict_restart: Option<Instant>,
    forced_ip: Option<String>,
    addr_watch: AddressWatch,
    last_addr_check: Instant,
    console: Arc<Mutex<Console>>,
    snap: Snapshot,
}

impl Engine {
    fn rpc(&self) -> String {
        format!("127.0.0.1:{}", self.rpc_port)
    }

    fn run(
        mut self,
        cmds: Receiver<CommandMsg>,
        snapshots: Arc<Mutex<Option<Snapshot>>>,
        voice: blur_voice::Link,
    ) {
        loop {
            let mut changed = false;
            loop {
                let cmd = match cmds.try_recv() {
                    Ok(cmd) => cmd,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.stop_child();
                        return;
                    }
                };
                changed = true;
                match cmd {
                    CommandMsg::Connect => {
                        self.desired = true;
                        self.backoff = 2;
                        self.next_attempt = Instant::now();
                        self.snap.status = EngineStatus::Starting;
                        self.snap.message = "Starting encrypted tunnel".into();
                    }
                    CommandMsg::Disconnect => {
                        voice.leave();
                        voice.update(None);
                        self.desired = false;
                        self.stop_child();
                        self.snap = Snapshot {
                            broadcast: if self.broadcast_relay {
                                BroadcastState::Unknown
                            } else {
                                BroadcastState::Disabled
                            },
                            message: "Disconnected".into(),
                            ..Snapshot::default()
                        };
                    }
                    CommandMsg::Discovery(enable) => {
                        voice.update(None);
                        self.broadcast_relay = enable;
                        // Keep the user's desired state and pending retry deadline.
                        if self.child.is_some() {
                            self.stop_child();
                            self.next_attempt = Instant::now();
                            self.snap = Snapshot::default();
                        }
                    }
                    CommandMsg::Shutdown => {
                        voice.leave();
                        self.stop_child();
                        return;
                    }
                }
            }

            let previous = (self.snap.status.clone(), self.last_query);
            self.tick();
            let new_status = changed || previous.0 != self.snap.status;
            let polled = previous.1 != self.last_query;
            if new_status || polled {
                // The worker needs fresh routes even when the GUI is minimized.
                // A held poll renews the last route, so voice stays up.
                voice.update(
                    self.snap
                        .virtual_ip
                        .as_deref()
                        .filter(|_| self.snap.is_connected())
                        .and_then(|ip| {
                            blur_online_core::voice::Route::from_peers(
                                ip,
                                &self.snap.peers,
                                RELAY_HOSTNAME,
                            )
                        }),
                );
            }
            // Repeated samples distort jitter and reset the rate interval.
            if new_status || (polled && self.fresh) {
                if let Ok(mut latest) = snapshots.lock() {
                    *latest = Some(self.snap.clone());
                }
            }
            thread::sleep(Duration::from_millis(400));
        }
    }

    fn tick(&mut self) {
        self.poll_child();
        if !self.desired {
            return;
        }
        if self.child.is_none() && Instant::now() >= self.next_attempt {
            self.start_child();
        }
        if self.child.is_some() && self.last_query.elapsed() >= Duration::from_secs(3) {
            self.last_query = Instant::now();
            self.query();
        } else if self.child.is_some() && self.details_due {
            self.details_due = false;
            self.query_details();
        }
        if self.child.is_some() && self.last_addr_check.elapsed() >= Duration::from_secs(5) {
            self.last_addr_check = Instant::now();
            self.watch_lan_address();
        }
    }

    /// EasyTier 2.6.4 snapshots the physical addresses at start. After a
    /// network change its sockets and the broadcast relay's capture filter
    /// still point at the old address, so Blur's discovery query is silently
    /// not forwarded even though the relay link may recover. Restart instead.
    fn watch_lan_address(&mut self) {
        if let Some((old, new)) = self.addr_watch.observe(lan_address()) {
            self.stop_child();
            self.backoff = 2;
            self.schedule_retry(&format!(
                "Network changed ({old} to {new}); restarting EasyTier"
            ));
        }
    }

    fn poll_child(&mut self) {
        let exited = match self.child.as_mut() {
            Some(c) => match c.try_wait() {
                Ok(Some(status)) => Some(format!("EasyTier exited ({status})")),
                Err(e) => Some(format!("EasyTier wait failed: {e}")),
                Ok(None) => None,
            },
            None => None,
        };
        if let Some(reason) = exited {
            self.child = None;
            self.query_failures = 0;
            if self.desired {
                self.schedule_retry(&reason);
            }
        }
    }

    fn schedule_retry(&mut self, reason: &str) {
        let wait = self.backoff;
        self.backoff = (self.backoff * 2).min(30);
        self.next_attempt = Instant::now() + Duration::from_secs(wait);
        self.restart_count += 1;
        self.snap = Snapshot {
            status: EngineStatus::Reconnecting {
                attempt: self.restart_count,
            },
            restart_count: self.restart_count,
            message: format!("{reason}. Retrying in {wait}s"),
            ..Default::default()
        };
    }

    fn start_child(&mut self) {
        let _ = fs::create_dir_all(&self.log_dir);
        let log_path = self.log_dir.join("easytier-console.log");
        if let Ok(meta) = fs::metadata(&log_path) {
            if meta.len() > 2 * 1024 * 1024 {
                let _ = fs::rename(&log_path, self.log_dir.join("easytier-console.log.1"));
            }
        }
        self.console = Default::default();
        self.query_failures = 0;
        self.node_at = None;
        self.stats_at = None;
        if OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .is_err()
        {
            self.snap.status = EngineStatus::Failed("cannot open the log file".into());
            self.schedule_retry("log file unavailable");
            return;
        }

        self.addr_watch.reset(lan_address());
        self.last_addr_check = Instant::now();
        let hostname = hostname();
        let mut cmd = Command::new(&self.core);
        cmd.current_dir(self.core.parent().unwrap_or(std::path::Path::new(".")))
            .env("ET_NETWORK_SECRET", NETWORK_SECRET)
            .arg("--network-name")
            .arg(NETWORK_NAME);
        // Normally let EasyTier lease an address. After a collision the same
        // address would be handed out again (it always gives a fresh client the
        // first address after the relay), so switch to a fixed free one.
        match &self.forced_ip {
            Some(ip) => {
                cmd.arg("--dhcp")
                    .arg("false")
                    .arg("--ipv4")
                    .arg(format!("{ip}/24"));
            }
            None => {
                cmd.arg("--dhcp").arg("true");
            }
        }
        cmd.arg("--peers")
            .arg(format!("udp://{SERVER_HOST}:{SERVER_PORT}"))
            .arg(format!("tcp://{SERVER_HOST}:{SERVER_PORT}"))
            .arg("--listeners")
            .arg("tcp://0.0.0.0:11010")
            .arg("udp://0.0.0.0:11010")
            .arg("--rpc-portal")
            .arg(self.rpc())
            .arg("--rpc-portal-whitelist")
            .arg("127.0.0.0/8,::1/128")
            .arg("--private-mode")
            .arg("true")
            .arg("--relay-network-whitelist")
            .arg(NETWORK_NAME)
            .arg("--latency-first")
            .arg("true")
            .arg("--instance-name")
            .arg("blur-online")
            .arg("--hostname")
            .arg(&hostname)
            .arg("--dev-name")
            .arg("EasyTier")
            .arg("--enable-udp-broadcast-relay")
            .arg(if self.broadcast_relay {
                "true"
            } else {
                "false"
            })
            // Do not ask the player's router for a port mapping. EasyTier can
            // still hole-punch and falls back to the relay; this keeps the
            // client's network footprint as small as the server's.
            .arg("--disable-upnp")
            .arg("true")
            .arg("--file-log-dir")
            .arg(&self.log_dir)
            .arg("--file-log-size")
            .arg("5")
            .arg("--file-log-count")
            .arg("3")
            .arg("--console-log-level")
            .arg("info")
            // Info-level file logs include the full config dump, which carries
            // the network secret. Keep upstream file logging at warn and write
            // our own redacted copy of stdout/stderr instead.
            .arg("--file-log-level")
            .arg("warn")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        match cmd.spawn() {
            Ok(mut child) => {
                if !self.job.as_ref().is_some_and(|job| job.assign(&child)) {
                    if let Ok(mut console) = self.console.lock() {
                        console
                            .record("EasyTier is not tied to the launcher and may outlive a crash");
                    }
                }
                let lock = self.console.clone();
                if let Some(out) = child.stdout.take() {
                    forward_log(out, log_path.clone(), lock.clone());
                }
                if let Some(err) = child.stderr.take() {
                    forward_log(err, log_path.clone(), lock);
                }
                self.child = Some(child);
                self.snap.status = EngineStatus::Starting;
                self.snap.message = format!("Connecting to {SERVER_HOST}:{SERVER_PORT}");
                self.snap.broadcast = if self.broadcast_relay {
                    BroadcastState::Starting
                } else {
                    BroadcastState::Disabled
                };
                self.last_query = Instant::now() - Duration::from_secs(10);
            }
            Err(e) => {
                self.snap.status = EngineStatus::Failed(format!("cannot start EasyTier: {e}"));
                self.schedule_retry("EasyTier failed to start");
            }
        }
    }

    fn stop_child(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// The peer list is all that live status and voice need. Every CLI call
    /// starts a whole process, so this is the only one made every three seconds.
    fn query(&mut self) {
        let Some(peers) = self
            .run_cli(&["peer"], Duration::from_millis(2500))
            .and_then(|s| parse_peers(&s).ok())
        else {
            return self.query_failed();
        };
        self.query_failures = 0;
        self.fresh = true;
        self.details_due = true;

        self.snap.virtual_ip = local_address(&peers);
        self.snap.peers = peers;
        self.snap.restart_count = self.restart_count;
        if let Some(relay) = self.snap.relay_peer() {
            let lat = relay.latency_ms();
            let lat = lat.map(|v| format!(" · {v:.0} ms")).unwrap_or_default();
            self.snap.message = format!("Relay connected{lat}");
        } else {
            self.snap.message = "Waiting for relay connection".into();
        }
        // A stale lease can survive a lost uplink. A direct player path
        // still works during a relay outage.
        let has_path = self.snap.relay_peer().is_some()
            || self.snap.players().iter().any(|p| {
                p.role(RELAY_HOSTNAME) == blur_online_core::protocol::Role::Direct
                    && blur_online_core::voice::player_ip(&p.ipv4).is_some()
            });
        if self.snap.virtual_ip.is_some() && has_path {
            self.snap.status = EngineStatus::Connected;
            self.backoff = 2;
        } else {
            self.snap.status = EngineStatus::Starting;
        }

        let mut needs_rebind = false;
        if let Ok(mut console) = self.console.lock() {
            needs_rebind = console.needs_rebind(has_path, Instant::now());
            self.snap.log_tail = console.tail.iter().cloned().collect();
            self.snap.broadcast = if !self.broadcast_relay {
                BroadcastState::Disabled
            } else if console.failed {
                BroadcastState::Failed
            } else if console.started
                || stat(&self.snap.stats, "udp_broadcast_relay_packets_captured").is_some()
            {
                BroadcastState::Enabled {
                    forwarded: stat(&self.snap.stats, "udp_broadcast_relay_packets_forwarded")
                        .unwrap_or(0.0) as u64,
                }
            } else {
                BroadcastState::Starting
            };
        }
        if self.resolve_conflict() {
            return;
        }

        // Restarting EasyTier also tears down healthy direct races.
        if self.child.is_some()
            && needs_rebind
            && self
                .stale_bind_restart
                .map_or(true, |t| t.elapsed() > Duration::from_secs(30))
        {
            self.stale_bind_restart = Some(Instant::now());
            self.stop_child();
            self.schedule_retry("Relay address changed; restarting EasyTier");
        }
    }

    /// Refreshes the NAT type or the counters, whichever is older. At most one
    /// call runs between two peer polls, because voice stops when its peer list
    /// is seven seconds old. The result is shown with the next peer poll.
    fn query_details(&mut self) {
        let every = Duration::from_secs(if self.details_wanted.load(Ordering::Relaxed) {
            5
        } else {
            30
        });
        let limit = Duration::from_secs(2);
        let node_first = self.node_at <= self.stats_at;
        let oldest = if node_first {
            self.node_at
        } else {
            self.stats_at
        };
        if oldest.is_some_and(|t| t.elapsed() < every) {
            return;
        }
        // A failed call keeps the old values and waits its turn again.
        if node_first {
            self.node_at = Some(Instant::now());
            if let Some(node) = self
                .run_cli(&["node"], limit)
                .and_then(|s| parse_node(&s).ok())
            {
                self.snap.node = Some(node);
            }
        } else {
            self.stats_at = Some(Instant::now());
            if let Some(stats) = self
                .run_cli(&["stats"], limit)
                .and_then(|s| parse_stats(&s).ok())
            {
                self.snap.stats = stats;
            }
        }
    }

    fn query_failed(&mut self) {
        self.query_failures += 1;
        match missed_poll(self.query_failures) {
            MissedPoll::Hold => self.fresh = false,
            MissedPoll::Stale => {
                // Never count the previous peers and byte counters as a fresh poll.
                self.fresh = true;
                self.node_at = None;
                self.stats_at = None;
                self.snap = Snapshot {
                    status: EngineStatus::Starting,
                    restart_count: self.restart_count,
                    message: "Waiting for current tunnel status".into(),
                    ..Snapshot::default()
                };
            }
            MissedPoll::Restart => {
                self.stop_child();
                self.schedule_retry("Local management interface stopped responding");
            }
        }
    }

    fn resolve_conflict(&mut self) -> bool {
        let Some(cidr) = self.snap.virtual_ip.as_deref() else {
            return false;
        };
        let action = conflict(cidr, &self.snap.peers);
        if action == Conflict::Clear {
            return false;
        }
        self.snap.status = EngineStatus::Starting;
        self.snap.message = format!("Waiting for the address conflict on {cidr} to clear");
        if let Conflict::Move(next) = action {
            if self
                .conflict_restart
                .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
            {
                return true;
            }
            let reason = format!("Overlay address {cidr} is already in use; retrying as {next}");
            self.conflict_restart = Some(Instant::now());
            self.forced_ip = Some(next);
            self.stop_child();
            self.schedule_retry(&reason);
        }
        true
    }

    fn run_cli(&self, args: &[&str], limit: Duration) -> Option<String> {
        let rpc = self.rpc();
        let mut cmd = Command::new(&self.cli);
        cmd.args(["-p", rpc.as_str(), "-o", "json"]).args(args);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        // Drain stdout from a thread: Windows pipe buffers are small and the
        // `stats` JSON is several kilobytes, so waiting for exit first would
        // deadlock until the timeout.
        let mut stdout = child.stdout.take()?;
        let reader = thread::spawn(move || {
            let mut out = String::new();
            let _ = stdout.read_to_string(&mut out);
            out
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if start.elapsed() < limit => {
                    thread::sleep(Duration::from_millis(25));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let output = reader.join().ok()?;
        match status {
            Some(status) if status.success() => Some(output),
            _ => None,
        }
    }
}

/// Copy a child pipe into the launcher log, redacting credentials.
fn forward_log<R: Read + Send + 'static>(reader: R, path: PathBuf, lock: Arc<Mutex<Console>>) {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let clean = log_line(line.trim_end_matches(['\r', '\n']), NETWORK_SECRET);
            if let Ok(mut guard) = lock.lock() {
                guard.observe_bind(&clean, SERVER_HOST, Instant::now());
                guard.record(&clean);
                if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
                    let _ = writeln!(file, "{clean}");
                    let _ = file.flush();
                }
                drop(guard);
            }
        }
    });
}

/// The local address the OS uses to reach the relay: the active Wi-Fi or
/// Ethernet address. A UDP `connect` only selects a route; nothing is sent.
fn lan_address() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    sock.connect(format!("{SERVER_HOST}:{SERVER_PORT}")).ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(addr) => Some(addr),
        IpAddr::V6(_) => None,
    }
}

fn pick_rpc_port() -> u16 {
    for port in 15888..15900 {
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
    15888
}

pub fn hostname() -> String {
    let raw = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "blur-pc".into());
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(24)
        .collect();
    if clean.is_empty() {
        "blur-pc".into()
    } else {
        clean
    }
}
