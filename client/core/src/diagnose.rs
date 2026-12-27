//! Log predicates and address helpers shared by the supervisor and tests.

use std::{
    net::Ipv4Addr,
    time::{Duration, Instant},
};

/// What to do after consecutive failed status polls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissedPoll {
    /// Keep the last known state. A loading game can starve one CLI process.
    Hold,
    /// The last state is too old to show or to route voice with.
    Stale,
    /// Over half a minute without an answer: EasyTier itself is hung.
    Restart,
}

/// Restarting drops healthy races, so a slow CLI alone must not cause it
/// quickly. A crashed EasyTier is noticed separately, by its exit.
pub fn missed_poll(consecutive: u32) -> MissedPoll {
    match consecutive {
        0..=2 => MissedPoll::Hold,
        3..=11 => MissedPoll::Stale,
        _ => MissedPoll::Restart,
    }
}

/// The first sample establishes a baseline. Unknown variation is distinct
/// from two equal RTT readings.
#[derive(Default, Clone, Copy, Debug)]
pub struct RttSamples {
    pub latest: Option<f64>,
    pub jitter: Option<f64>,
}
impl RttSamples {
    pub fn observe(&mut self, ms: f64) {
        if !ms.is_finite() || ms < 0.0 {
            *self = Self::default();
            return;
        }
        if let Some(prev) = self.latest {
            let delta = (ms - prev).abs();
            self.jitter = Some(self.jitter.map_or(delta, |j| j * 0.7 + delta * 0.3));
        }
        self.latest = Some(ms);
    }
}

/// EasyTier 2.6.4 captures the physical source address when it connects and
/// rebinds every outgoing socket to it. Wi-Fi changes invalidate that address;
/// the process then logs one of these lines once a second forever and never
/// recovers until it is restarted. The tunnel still reports its old lease, so
/// this is the only reliable signal that the connection is dead.
pub fn stale_local_address(line: &str) -> bool {
    line.contains("bind addr fail") || line.contains("can not find interface name")
}

/// A bind failure that specifically prevents reconnecting to the relay.
///
/// On Windows EasyTier tries every local address, including stale APIPA
/// addresses on disconnected VPN/Hyper-V adapters. Those attempts fail with
/// the same `bind addr fail` text but are harmless while the relay connection
/// is up, so restarting on every one of them would thrash the tunnel. Only a
/// failure for the relay endpoint means the tunnel is actually dead.
pub fn stale_relay_bind(line: &str, relay_host: &str) -> bool {
    stale_local_address(line) && line.contains(&format!("addr={relay_host}:"))
}

/// Notices when the PC's own LAN address changes (Wi-Fi switch, new network).
///
/// EasyTier 2.6.4 reads the physical addresses once, when the tunnel starts:
/// outgoing sockets stay bound to the old one, and the Windows broadcast relay
/// keeps a WinDivert filter that only matches broadcasts from the old source
/// address. After a network change the tunnel can look healthy while Blur's
/// discovery query is silently no longer forwarded, so the supervisor restarts
/// EasyTier when this reports a change.
///
/// A new address must be seen on two consecutive polls; DHCP and Wi-Fi roaming
/// briefly expose transitional addresses. Missing, loopback and link-local
/// (169.254/16, "no DHCP yet") readings are ignored.
#[derive(Debug, Default, Clone)]
pub struct AddressWatch {
    baseline: Option<Ipv4Addr>,
    pending: Option<Ipv4Addr>,
}

impl AddressWatch {
    /// Start tracking from the address EasyTier is starting with.
    pub fn reset(&mut self, current: Option<Ipv4Addr>) {
        self.baseline = current.filter(|a| usable_lan_address(*a));
        self.pending = None;
    }

    /// Returns `(old, new)` once a change is confirmed.
    pub fn observe(&mut self, current: Option<Ipv4Addr>) -> Option<(Ipv4Addr, Ipv4Addr)> {
        let Some(addr) = current.filter(|a| usable_lan_address(*a)) else {
            self.pending = None;
            return None;
        };
        let Some(old) = self.baseline else {
            self.baseline = Some(addr);
            return None;
        };
        if addr == old {
            self.pending = None;
            return None;
        }
        if self.pending == Some(addr) {
            self.baseline = Some(addr);
            self.pending = None;
            return Some((old, addr));
        }
        self.pending = Some(addr);
        None
    }
}

fn usable_lan_address(addr: Ipv4Addr) -> bool {
    !(addr.is_unspecified() || addr.is_loopback() || addr.is_link_local())
}

/// The next free address in `10.77.50.32-10.77.50.239`.
///
/// Used only when a Windows client discovers that another peer already owns
/// its leased address. EasyTier 2.6.4 hands a fresh client the first address
/// it believes is free (`.2` when only the relay's route has arrived), which
/// collides when the client cannot see the other player's route yet. Linux is
/// pinned to `.254`, the last address EasyTier would ever pick, and a
/// clashing Windows client moves into this range.
pub fn free_overlay_ip(ours: &str, taken: &[&str]) -> Option<String> {
    const FIRST: u8 = 32;
    const LAST: u8 = 239;
    let octet = ours
        .split('.')
        .nth(3)
        .and_then(|s| s.split('/').next())
        .and_then(|s| s.parse::<u8>().ok());
    let start = octet
        .filter(|ip| (FIRST..=LAST).contains(ip))
        .unwrap_or(FIRST);
    let candidates = (start..=LAST).chain(FIRST..start);
    for last in candidates {
        let candidate = format!("10.77.50.{last}");
        if candidate != ours && !taken.contains(&candidate.as_str()) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELAY: &str = "203.0.113.10";

    #[test]
    fn a_slow_poll_is_held_before_it_is_stale_or_fatal() {
        assert_eq!(missed_poll(1), MissedPoll::Hold);
        assert_eq!(missed_poll(2), MissedPoll::Hold);
        assert_eq!(missed_poll(3), MissedPoll::Stale);
        assert_eq!(missed_poll(11), MissedPoll::Stale);
        assert_eq!(missed_poll(12), MissedPoll::Restart);
    }

    #[test]
    fn detects_the_stale_bind_lines() {
        assert!(stale_local_address(
            "ERROR easytier::tunnel::udp: bind addr fail bind_addr=192.0.2.54:0"
        ));
        assert!(stale_local_address(
            "ERROR easytier::tunnel::common: can not find interface name by ip local_ip=169.254.1.2"
        ));
    }

    #[test]
    fn ignores_normal_lines() {
        assert!(!stale_local_address(
            "INFO CORE::INSTANCE: dhcp ip changed old=None new=Some(10.77.50.2/24)"
        ));
        assert!(!stale_local_address(
            "WARN easytier::peers::peer_ospf_route: remove_peer from synced_route_info"
        ));
        assert!(!stale_local_address(""));
    }

    #[test]
    fn only_a_relay_bind_failure_is_fatal() {
        assert!(stale_relay_bind(
            "ERROR easytier::tunnel::udp: bind addr fail error=IOError(...) bind_addr=169.254.63.61:0 addr=203.0.113.10:11010",
            RELAY
        ));
        assert!(stale_relay_bind(
            "ERROR easytier::tunnel::tcp: bind addr fail bind_addr=192.0.2.54:0 addr=203.0.113.10:11010 error=...",
            RELAY
        ));
        // Stale APIPA adapter while trying a direct peer path: harmless.
        assert!(!stale_relay_bind(
            "ERROR easytier::tunnel::tcp: bind addr fail bind_addr=169.254.63.61:0 addr=154.163.223.213:11010 error=...",
            RELAY
        ));
        assert!(!stale_relay_bind(
            "INFO CORE::INSTANCE: dhcp ip changed old=None new=Some(10.77.50.2/24)",
            RELAY
        ));
    }

    #[test]
    fn address_change_needs_two_polls() {
        let a = Ipv4Addr::new(192, 168, 1, 20);
        let b = Ipv4Addr::new(172, 20, 10, 3);
        let mut w = AddressWatch::default();
        w.reset(Some(a));
        assert_eq!(w.observe(Some(a)), None);
        assert_eq!(w.observe(Some(b)), None, "first sighting is only pending");
        assert_eq!(w.observe(Some(b)), Some((a, b)));
        assert_eq!(w.observe(Some(b)), None, "a confirmed change fires once");
        // A flap back to the old address cancels a pending change.
        let c = Ipv4Addr::new(10, 0, 0, 9);
        assert_eq!(w.observe(Some(c)), None);
        assert_eq!(w.observe(Some(b)), None);
        assert_eq!(w.observe(Some(c)), None);
    }

    #[test]
    fn address_watch_ignores_unusable_readings() {
        let a = Ipv4Addr::new(192, 168, 1, 20);
        let mut w = AddressWatch::default();
        w.reset(None);
        assert_eq!(w.observe(None), None);
        assert_eq!(w.observe(Some(Ipv4Addr::new(169, 254, 3, 4))), None);
        assert_eq!(w.observe(Some(Ipv4Addr::new(169, 254, 3, 4))), None);
        // The first usable address becomes the baseline, not a change.
        assert_eq!(w.observe(Some(a)), None);
        assert_eq!(w.observe(Some(a)), None);
        assert_eq!(w.observe(None), None);
    }

    #[test]
    fn picks_a_non_colliding_address() {
        assert_eq!(
            free_overlay_ip("10.77.50.2", &["10.77.50.2"]).as_deref(),
            Some("10.77.50.32")
        );
        // Starts after our own octet and skips addresses that a peer owns.
        assert_eq!(
            free_overlay_ip("10.77.50.32", &["10.77.50.33", "10.77.50.34"]).as_deref(),
            Some("10.77.50.35")
        );
        // Wraps around instead of leaving the range.
        assert_eq!(
            free_overlay_ip("10.77.50.239", &["10.77.50.239"]).as_deref(),
            Some("10.77.50.32")
        );
    }
}

/// One buffer per child. Startup messages must outlive the visible tail,
/// while old bind failures must never trigger a restart of the next child.
#[derive(Default)]
pub struct Console {
    pub tail: std::collections::VecDeque<String>,
    pub started: bool,
    pub failed: bool,
    bind_failures: [Option<Instant>; 2],
}

impl Console {
    /// Only the two latest matching events matter. The six display lines
    /// can turn over many times between polls or truncate the endpoint.
    pub fn observe_bind(&mut self, line: &str, relay: &str, now: Instant) {
        if stale_relay_bind(line, relay) {
            self.bind_failures = [self.bind_failures[1], Some(now)];
        }
    }
    pub fn needs_rebind(&mut self, path_available: bool, now: Instant) -> bool {
        if path_available {
            self.bind_failures = [None; 2];
            return false;
        }
        self.bind_failures[0]
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(10))
    }

    pub fn record(&mut self, clean: &str) {
        self.started |= clean.contains("Windows UDP broadcast relay started");
        self.failed |= clean.contains("failed to start Windows UDP broadcast relay")
            || clean.contains("administrator privileges are required")
            || clean.contains("stopping relay");
        if !clean.trim().is_empty() {
            if self.tail.len() == 6 {
                self.tail.pop_front();
            }
            self.tail.push_back(clean.chars().take(220).collect());
        }
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn jitter_requires_two_valid_samples() {
        let mut r = RttSamples::default();
        r.observe(25.);
        assert_eq!(r.jitter, None);
        r.observe(25.);
        assert_eq!(r.jitter, Some(0.));
        r.observe(35.);
        assert_eq!(r.jitter, Some(3.));
        r.observe(f64::NAN);
        assert!(r.latest.is_none() && r.jitter.is_none());
    }

    #[test]
    fn recovery_preserves_direct_routes_and_ignores_log_churn() {
        let now = Instant::now();
        let mut log = Console::default();
        let line = format!("bind addr fail {} addr=relay:11010", "x".repeat(260));
        for _ in 0..2 {
            log.observe_bind(&line, "relay", now);
        }
        for _ in 0..40 {
            log.record("other activity");
        }
        assert!(log.needs_rebind(false, now));
        assert!(!log.needs_rebind(true, now));
        assert!(!log.needs_rebind(false, now));
        log.observe_bind(&line, "relay", now);
        assert!(!log.needs_rebind(false, now));
        log.observe_bind(&line, "relay", now);
        assert!(!log.needs_rebind(false, now + Duration::from_secs(11)));
    }

    #[test]
    fn interrupted_change_needs_two_fresh_samples() {
        let mut watch = AddressWatch::default();
        let old = Ipv4Addr::new(192, 168, 1, 2);
        let new = Ipv4Addr::new(192, 168, 2, 2);
        watch.reset(Some(old));
        assert_eq!(watch.observe(Some(new)), None);
        assert_eq!(watch.observe(None), None);
        assert_eq!(watch.observe(Some(new)), None);
        assert_eq!(watch.observe(Some(new)), Some((old, new)));
    }

    #[test]
    fn bounded_tail_retains_relay_state() {
        let mut log = Console::default();
        log.record("Windows UDP broadcast relay started");
        for _ in 0..100 {
            log.record(&"界".repeat(300));
        }
        assert_eq!(log.tail.len(), 6);
        assert_eq!(log.tail[0].chars().count(), 220);
        assert!(log.started && !log.failed);
        log.record("stopping relay");
        assert!(log.failed);
    }

    #[test]
    fn high_collision_stays_in_reserved_range() {
        assert_eq!(
            free_overlay_ip("10.77.50.254", &[]).as_deref(),
            Some("10.77.50.32")
        );
        let ips: Vec<_> = (32..=239).map(|i| format!("10.77.50.{i}")).collect();
        let taken: Vec<_> = ips.iter().map(String::as_str).collect();
        assert_eq!(free_overlay_ip("10.77.50.254", &taken), None);
    }
}

#[derive(Debug, PartialEq)]
pub enum Conflict {
    Clear,
    Wait,
    Move(String),
}

/// A simultaneous collision needs one winner, even with identical PC names.
/// The fixed Linux address wins unconditionally against a Windows lease.
/// For three or more claimants, rank the losers so they also pick distinct IPs.
pub fn conflict(ours: &str, peers: &[crate::protocol::PeerInfo]) -> Conflict {
    let ours = ours.split('/').next().unwrap_or_default();
    let local = |p: &&crate::protocol::PeerInfo| p.cost.eq_ignore_ascii_case("local");
    let mut owners: Vec<_> = peers
        .iter()
        .filter(|p| !local(p) && p.ipv4 == ours)
        .collect();
    if owners.is_empty() {
        return Conflict::Clear;
    }
    let mut rank = 0;
    if ours != "10.77.50.254" {
        let Some(me) = peers.iter().find(local) else {
            return Conflict::Wait;
        };
        owners.push(me);
        if owners.iter().any(|p| p.id.is_empty()) {
            return Conflict::Wait;
        }
        owners.sort_by_key(|p| &p.id);
        let Some(position) = owners.iter().position(|p| p.id == me.id) else {
            return Conflict::Wait;
        };
        if position == 0 {
            return Conflict::Wait;
        }
        rank = position - 1;
    }
    let mut taken: Vec<_> = peers.iter().map(|p| p.ipv4.as_str()).collect();
    let mut reserved = Vec::new();
    for _ in 0..rank {
        // Include the choices of lower-ranked peers in our view.
        let mut occupied = taken.clone();
        occupied.extend(reserved.iter().map(String::as_str));
        let Some(next) = free_overlay_ip(ours, &occupied) else {
            return Conflict::Wait;
        };
        reserved.push(next);
    }
    taken.extend(reserved.iter().map(String::as_str));
    free_overlay_ip(ours, &taken).map_or(Conflict::Wait, Conflict::Move)
}

#[cfg(test)]
mod collisions {
    use super::*;
    use crate::protocol::PeerInfo;
    fn view(own_id: u8, ip: &str) -> Vec<PeerInfo> {
        (1..=3)
            .map(|id| PeerInfo {
                hostname: "shared".into(),
                ipv4: ip.into(),
                id: id.to_string(),
                cost: if id == own_id { "Local" } else { "p2p" }.into(),
                ..Default::default()
            })
            .collect()
    }
    #[test]
    fn simultaneous_claimants_agree_on_one_winner() {
        let ip = "10.77.50.2";
        assert_eq!(conflict(ip, &view(1, ip)), Conflict::Wait);
        assert_eq!(
            conflict(ip, &view(2, ip)),
            Conflict::Move("10.77.50.32".into())
        );
        assert_eq!(
            conflict(ip, &view(3, ip)),
            Conflict::Move("10.77.50.33".into())
        );
        assert_eq!(conflict("10.77.50.9/24", &view(1, ip)), Conflict::Clear);
    }
    #[test]
    fn windows_yields_linux_address() {
        let ip = "10.77.50.254";
        assert_eq!(
            conflict(ip, &view(1, ip)),
            Conflict::Move("10.77.50.32".into())
        );
    }
}
