//! Voice is an opt-in, unicast room inside the existing EasyTier network.
//! Peer presence permits a handshake, never transmission of microphone audio.
//! The network is open, so a handshake also needs the room code.
use crate::protocol::{PeerInfo, Role};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    net::Ipv4Addr,
    time::{Duration, Instant},
};

pub mod playout;

pub const PORT: u16 = 50124;
pub const MAX_AUDIO: usize = 400;
pub const HEADER: usize = 29;
pub const MAGIC: &[u8; 4] = b"BVO3";
/// People in one voice room, including us. The network itself can be larger.
pub const MAX_ROOM: usize = 16;
pub type Proof = [u8; 8];

/// Letters and digits only, so `abcd-efgh` and `ABCD EFGH` are the same room.
pub fn room_code(text: &str) -> Option<String> {
    let code: String = text
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (4..=24).contains(&code.len()).then_some(code)
}

/// Shows knowledge of the room code without sending it. Greetings go to every
/// player, so the address and session are included: a stranger who receives
/// one cannot replay it as their own.
pub fn proof(code: &str, sender: u64, ip: Ipv4Addr) -> Proof {
    let mut hash = Sha256::new();
    hash.update(b"blur-voice-room\0");
    hash.update(sender.to_be_bytes());
    hash.update(ip.octets());
    hash.update(code.as_bytes());
    let digest = hash.finalize();
    std::array::from_fn(|i| digest[i])
}
pub const TIMEOUT: Duration = Duration::from_secs(3);
pub const PERIOD: Duration = Duration::from_millis(20);

/// Pace both sides of the codec independently of the device callback rate.
/// A stalled worker skips missed ticks instead of sending a burst.
pub struct FrameClock(Instant);
impl FrameClock {
    pub fn new(start: Instant) -> Self {
        Self(start)
    }
    pub fn due(&mut self, now: Instant) -> bool {
        if now < self.0 {
            return false;
        }
        self.0 += PERIOD;
        if self.0 <= now {
            self.0 = now + PERIOD;
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub local: Ipv4Addr,
    pub players: BTreeMap<Ipv4Addr, Player>,
}

pub fn player_ip(text: &str) -> Option<Ipv4Addr> {
    let ip: Ipv4Addr = text.split('/').next()?.parse().ok()?;
    matches!(ip.octets(), [10, 77, 50, 2..=254]).then_some(ip)
}

impl Route {
    pub fn from_peers(ours: &str, peers: &[PeerInfo], relay: &str) -> Option<Self> {
        let local = player_ip(ours)?;
        let mut players = BTreeMap::new();
        let mut found = false;
        let mut ambiguous = BTreeSet::new();
        for p in peers {
            let role = p.role(relay);
            if role == Role::Local {
                if found || player_ip(&p.ipv4) != Some(local) {
                    return None;
                }
                found = true;
                continue;
            }
            let Some(ip) = player_ip(&p.ipv4) else {
                continue;
            };
            if ip == local {
                return None;
            }
            if !matches!(role, Role::Direct | Role::Relay) || p.id.is_empty() {
                continue;
            }
            let mut name: String = p
                .hostname
                .chars()
                .filter(|c| c.is_alphanumeric() || "-_ .".contains(*c))
                .take(24)
                .collect();
            if name.trim().is_empty() {
                name = ip.to_string();
            }
            if players
                .insert(
                    ip,
                    Player {
                        id: p.id.clone(),
                        name,
                    },
                )
                .is_some()
            {
                ambiguous.insert(ip);
            }
        }
        // Two strangers sharing an address must not end voice for the rest.
        players.retain(|ip, _| !ambiguous.contains(ip));
        found.then_some(Self { local, players })
    }
}

#[derive(Debug, PartialEq)]
pub enum Body<'a> {
    Hello { muted: bool, proof: Proof },
    Audio(&'a [u8]),
    Leave,
    Ack,
}

#[derive(Debug, PartialEq)]
pub struct Packet<'a> {
    pub sender: u64,
    pub echo: u64,
    /// Audio index or the probe number echoed by an acknowledgement.
    pub sequence: u32,
    /// Advances on every mic transition, including changes during silence.
    pub generation: u32,
    pub body: Body<'a>,
}

impl<'a> Packet<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if !(HEADER..=HEADER + MAX_AUDIO).contains(&bytes.len()) || &bytes[..4] != MAGIC {
            return None;
        }
        let sender = u64::from_be_bytes(bytes[5..13].try_into().ok()?);
        if sender == 0 {
            return None;
        }
        let echo = u64::from_be_bytes(bytes[13..21].try_into().ok()?);
        let sequence = u32::from_be_bytes(bytes[21..25].try_into().ok()?);
        let body = match (bytes[4], &bytes[HEADER..]) {
            (0 | 1, data) => Body::Hello {
                muted: bytes[4] == 1,
                proof: data.try_into().ok()?,
            },
            (2, data) if !data.is_empty() => Body::Audio(data),
            (3, []) => Body::Leave,
            (4, []) => Body::Ack,
            _ => return None,
        };
        Some(Self {
            sender,
            echo,
            sequence,
            generation: u32::from_be_bytes(bytes[25..29].try_into().ok()?),
            body,
        })
    }
    pub fn write(&self, buf: &mut [u8; HEADER + MAX_AUDIO]) -> usize {
        buf[..4].copy_from_slice(MAGIC);
        buf[5..13].copy_from_slice(&self.sender.to_be_bytes());
        buf[13..21].copy_from_slice(&self.echo.to_be_bytes());
        buf[21..25].copy_from_slice(&self.sequence.to_be_bytes());
        buf[25..29].copy_from_slice(&self.generation.to_be_bytes());
        buf[4] = match self.body {
            Body::Hello { muted, proof } => {
                buf[HEADER..HEADER + proof.len()].copy_from_slice(&proof);
                muted as u8
            }
            Body::Audio(data) => {
                if data.is_empty() || data.len() > MAX_AUDIO {
                    return 0;
                }
                buf[HEADER..HEADER + data.len()].copy_from_slice(data);
                2
            }
            Body::Leave => 3,
            Body::Ack => 4,
        };
        match self.body {
            Body::Audio(data) => HEADER + data.len(),
            Body::Hello { proof, .. } => HEADER + proof.len(),
            _ => HEADER,
        }
    }
}

/// Serial numbers wrap, but a live queue spans far less than half their range.
pub fn newer(value: u32, previous: u32) -> bool {
    (value.wrapping_sub(previous) as i32) > 0
}

struct Probe {
    id: u32,
    sent: Instant,
    answered: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Quality {
    pub ping_ms: f64,
    pub jitter_ms: Option<f64>,
    pub loss_percent: Option<f64>,
    pub delayed: bool,
}

/// Presence requires a recent round trip. A peer repeating an old session
/// nonce can tell us who it is, but cannot confirm it is still receiving.
#[derive(Default)]
pub struct Presence {
    pub nonce: u64,
    pub muted: bool,
    generation: Option<u32>,
    probes: VecDeque<Probe>,
    confirmed: Option<Instant>,
    rtt: crate::diagnose::RttSamples,
}
impl Presence {
    pub fn probe(&mut self, id: u32, now: Instant) {
        if self.probes.len() == 32 {
            self.probes.pop_front();
        }
        self.probes.push_back(Probe {
            id,
            sent: now,
            answered: false,
        });
    }
    pub fn ack(&mut self, id: u32, now: Instant) {
        let Some(p) = self.probes.iter_mut().find(|p| p.id == id && !p.answered) else {
            return;
        };
        let elapsed = now.saturating_duration_since(p.sent);
        if elapsed >= TIMEOUT {
            return;
        }
        p.answered = true;
        if self.confirmed.is_some_and(|t| t >= p.sent) {
            return;
        }
        self.confirmed = Some(p.sent);
        self.rtt.observe(elapsed.as_secs_f64() * 1000.);
    }
    pub fn active(&self, now: Instant) -> bool {
        self.confirmed
            .is_some_and(|t| now.saturating_duration_since(t) < TIMEOUT)
    }
    pub fn quality(&self, now: Instant) -> Option<Quality> {
        if !self.active(now) {
            return None;
        }
        let mut completed = 0;
        let mut lost = 0;
        for p in &self.probes {
            let age = now.saturating_duration_since(p.sent);
            if age > Duration::from_secs(15) {
                continue;
            }
            if p.answered {
                completed += 1
            } else if age >= TIMEOUT {
                completed += 1;
                lost += 1
            }
        }
        Some(Quality {
            ping_ms: self.rtt.latest?,
            jitter_ms: self.rtt.jitter,
            loss_percent: (completed >= 3).then(|| 100. * lost as f64 / completed as f64),
            delayed: now.saturating_duration_since(self.confirmed?) >= Duration::from_millis(1500),
        })
    }
    /// Returns None for stale/contradictory state, Some(true) for a transition.
    /// Every audio packet also carries an implicit unmute for its generation.
    pub fn mic_state(&mut self, generation: u32, muted: bool) -> Option<bool> {
        if let Some(old) = self.generation {
            if old == generation {
                return (muted == self.muted).then_some(false);
            }
            if !newer(generation, old) {
                return None;
            }
        }
        self.generation = Some(generation);
        self.muted = muted;
        Some(true)
    }
    pub fn session(nonce: u64) -> Self {
        Self {
            nonce,
            muted: true,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_input_is_paced_and_stalls_do_not_cause_bursts() {
        let start = Instant::now();
        let mut clock = FrameClock::new(start);
        let frames = (0..200)
            .filter(|i| clock.due(start + Duration::from_millis(i * 5)))
            .count();
        assert_eq!(frames, 50);
        let resumed = start + Duration::from_secs(2);
        assert!(clock.due(resumed));
        assert!(!clock.due(resumed + Duration::from_millis(5)));
        assert!(clock.due(resumed + PERIOD));
    }
    #[test]
    fn only_a_fresh_reply_renews_presence() {
        let mut peer = Presence::session(9);
        let now = Instant::now();
        peer.probe(1, now);
        peer.ack(2, now);
        assert!(!peer.active(now));
        peer.ack(1, now + Duration::from_millis(150));
        assert!(peer.active(now + Duration::from_secs(1)));
        peer.ack(1, now + Duration::from_secs(2));
        peer.probe(3, now + Duration::from_secs(1));
        assert!(!peer.active(now + TIMEOUT));
        peer.ack(3, now + TIMEOUT + Duration::from_secs(1));
        assert!(!peer.active(now + TIMEOUT + Duration::from_secs(1)));
    }
    #[test]
    fn lost_unmute_does_not_clip_or_resurrect_old_audio() {
        let mut peer = Presence::session(9);
        assert_eq!(peer.mic_state(u32::MAX, true), Some(true));
        assert_eq!(peer.mic_state(0, false), Some(true));
        assert_eq!(peer.mic_state(u32::MAX, true), None);
        assert!(!peer.muted);
        assert_eq!(peer.mic_state(1, true), Some(true));
        assert_eq!(peer.mic_state(0, false), None);
        assert_eq!(peer.mic_state(1, false), None);
        assert!(peer.muted);
    }
    #[test]
    fn probe_metrics_exclude_pending_and_duplicate_replies() {
        let mut peer = Presence::session(42);
        let start = Instant::now();
        for id in 0..5 {
            let now = start + Duration::from_secs(id as u64);
            peer.probe(id, now);
            if id == 0 || id == 4 {
                continue;
            }
            peer.ack(id, now + Duration::from_millis(50 + id as u64 * 10));
            peer.ack(id, now + Duration::from_millis(300));
        }
        let q = peer.quality(start + Duration::from_secs(4)).unwrap();
        assert_eq!(q.ping_ms, 80.);
        assert_eq!(q.jitter_ms, Some(10.));
        assert_eq!(q.loss_percent, Some(25.));
    }
    #[test]
    fn packet_bounds_and_shape() {
        let mut buf = [0; HEADER + MAX_AUDIO];
        for body in [
            Body::Hello {
                muted: true,
                proof: [7; 8],
            },
            Body::Hello {
                muted: false,
                proof: [0; 8],
            },
            Body::Audio(&[1, 2, 3]),
            Body::Leave,
            Body::Ack,
        ] {
            let p = Packet {
                sender: 22,
                echo: 1,
                sequence: u32::MAX,
                generation: 123,
                body,
            };
            let n = p.write(&mut buf);
            assert_eq!(Packet::parse(&buf[..n]), Some(p));
            assert!(Packet::parse(&buf[..HEADER - 1]).is_none());
        }
        assert!(Packet::parse(&buf).is_none());
        buf[4] = 2;
        assert!(Packet::parse(&buf[..HEADER]).is_none());
        buf[4] = 99;
        assert!(Packet::parse(&buf).is_none());
    }
    #[test]
    fn a_full_network_still_has_voice() {
        let mut peers = vec![PeerInfo {
            cost: "Local".into(),
            ipv4: "10.77.50.2".into(),
            ..Default::default()
        }];
        peers.extend((3..=254).map(|n| PeerInfo {
            cost: "p2p".into(),
            ipv4: format!("10.77.50.{n}"),
            id: n.to_string(),
            ..Default::default()
        }));
        let r = Route::from_peers("10.77.50.2", &peers, "relay").unwrap();
        assert_eq!(r.players.len(), 252);
    }
    #[test]
    fn room_codes_match_loosely_and_proofs_cannot_be_reused() {
        assert_eq!(room_code(" abcd-efgh ").as_deref(), Some("ABCDEFGH"));
        assert_eq!(room_code("a-b c"), None);
        assert_eq!(room_code(&"x".repeat(25)), None);
        let (a, b) = (Ipv4Addr::new(10, 77, 50, 2), Ipv4Addr::new(10, 77, 50, 3));
        let p = proof("ABCDEFGH", 9, a);
        assert_eq!(p, proof("ABCDEFGH", 9, a));
        assert_ne!(p, proof("ABCDEFGJ", 9, a));
        assert_ne!(p, proof("ABCDEFGH", 9, b));
        assert_ne!(p, proof("ABCDEFGH", 8, a));
    }
    #[test]
    fn gates_voice_on_unambiguous_overlay_addresses() {
        let me = "10.77.50.2";
        let mut peers = vec![PeerInfo {
            cost: "Local".into(),
            ipv4: me.into(),
            ..Default::default()
        }];
        for ip in ["10.77.50.1", "10.77.50.255", "192.168.1.2", "10.77.50.254"] {
            peers.push(PeerInfo {
                cost: "p2p".into(),
                ipv4: ip.into(),
                id: "10".into(),
                ..Default::default()
            });
        }
        let r = Route::from_peers(me, &peers, "relay").unwrap();
        assert_eq!(r.players.len(), 1);
        assert!(Route::from_peers("192.168.1.1", &peers, "relay").is_none());
        // An address claimed twice is dropped, everyone else stays.
        peers.push(peers[4].clone());
        peers.push(PeerInfo {
            ipv4: "10.77.50.9".into(),
            ..peers[4].clone()
        });
        let r = Route::from_peers(me, &peers, "relay").unwrap();
        assert_eq!(
            r.players.keys().copied().collect::<Vec<_>>(),
            [Ipv4Addr::new(10, 77, 50, 9)]
        );
        peers.truncate(5);
        peers[4].ipv4 = me.into();
        assert!(Route::from_peers(me, &peers, "relay").is_none());
    }
}
