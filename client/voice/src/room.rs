use blur_online_core::voice::{
    playout::{Playout, Step},
    proof, Body, Packet, Player, Presence, Proof, Quality, Route, HEADER, MAX_AUDIO, MAX_ROOM,
    PORT,
};
use opus::{Application, Bitrate, Channels, Decoder, Encoder};
use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

pub const FRAME: usize = 960;
pub type Pcm = [i16; FRAME];
pub use blur_online_core::voice::PERIOD;

/// How long a new or recently heard player is greeted twice a second. Everyone
/// else gets a rare greeting, or a full network would flood the relay.
const GREET_NEW: Duration = Duration::from_secs(3);
const GREET_HEARD: Duration = Duration::from_secs(10);
const GREET_REST: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Member {
    pub ip: Ipv4Addr,
    pub player: Player,
    pub muted: bool,
    pub speaking: bool,
    pub quality: Quality,
}

struct Listener {
    player: Player,
    presence: Presence,
    /// Only for players in our room. A decoder for everyone wastes memory.
    decoder: Option<Decoder>,
    audio: Playout,
    lit_until: Instant,
    retired: u64,
    online: bool,
    greet_fast_until: Instant,
    next_greeting: Instant,
    slot: u32,
}
impl Listener {
    /// `slot` spreads the rare greetings, so a full network does not send or
    /// receive hundreds of packets in one burst and lose the last ones.
    fn new(player: Player, now: Instant, slot: u32) -> Self {
        Self {
            player,
            presence: Presence::default(),
            decoder: None,
            audio: Playout::default(),
            lit_until: now,
            retired: 0,
            online: false,
            greet_fast_until: now + GREET_NEW,
            next_greeting: now,
            slot,
        }
    }
    fn greeting_due(&mut self, now: Instant) -> bool {
        if now >= self.greet_fast_until && now < self.next_greeting {
            return false;
        }
        self.next_greeting = if now < self.greet_fast_until {
            now + GREET_REST * (self.slot % 10 + 1) / 10
        } else {
            now + GREET_REST
        };
        true
    }
    fn reset(&mut self, now: Instant) {
        self.audio.clear();
        self.lit_until = now;
        if let Some(decoder) = &mut self.decoder {
            let _ = decoder.reset_state();
        }
    }
    fn session(&mut self, nonce: u64, now: Instant) {
        if self.presence.nonce != 0 {
            self.retired = self.presence.nonce;
        }
        self.presence = Presence::session(nonce);
        self.audio = Playout::default();
        self.online = false;
        if nonce == 0 {
            self.decoder = None;
        } else if self.decoder.is_none() {
            self.decoder = Decoder::new(48000, Channels::Mono).ok();
        }
        self.reset(now);
    }
    fn state(&mut self, generation: u32, muted: bool, now: Instant) -> bool {
        match self.presence.mic_state(generation, muted) {
            Some(changed) => {
                if changed {
                    self.reset(now);
                }
                true
            }
            None => false,
        }
    }
    fn mix(&mut self, now: Instant, output: &mut [f32; FRAME], volume: f32) {
        let Some(decoder) = &mut self.decoder else {
            return;
        };
        let mut samples = [0; FRAME];
        let (result, original) = match self.audio.take(now) {
            Step::Silent => return,
            Step::Frame(data) => (decoder.decode(&data, &mut samples, false), true),
            Step::Repair(next) => (decoder.decode(next, &mut samples, true), false),
            Step::Conceal => (decoder.decode(&[], &mut samples, false), false),
        };
        if !matches!(result, Ok(FRAME)) {
            return;
        }
        if original && level(&samples) > 0.003 {
            self.lit_until = now + Duration::from_millis(270);
        }
        for (out, s) in output.iter_mut().zip(samples) {
            *out += s as f32 * volume;
        }
    }
}

pub fn level(frame: &Pcm) -> f32 {
    (frame.iter().map(|&s| (s as f32).powi(2)).sum::<f32>() / FRAME as f32).sqrt() / 32768.0
}

pub struct Room {
    socket: UdpSocket,
    code: String,
    nonce: u64,
    proof: Proof,
    full_until: Instant,
    seq: u32,
    generation: u32,
    probe: u32,
    old_client_until: Instant,
    members: BTreeMap<Ipv4Addr, Listener>,
    hello: Instant,
    muted: bool,
    encoder: Encoder,
    pub send_errors: u64,
}

impl Room {
    pub fn open(route: &Route, code: &str) -> Result<Self, String> {
        let socket = UdpSocket::bind((route.local, PORT))
            .map_err(|e| format!("Cannot open voice on {} port {PORT}. {e}", route.local))?;
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        let nonce = getrandom::u64().map_err(|e| e.to_string())?.max(1);
        let mut encoder =
            Encoder::new(48000, Channels::Mono, Application::Voip).map_err(|e| e.to_string())?;
        encoder
            .set_bitrate(Bitrate::Bits(24000))
            .map_err(|e| e.to_string())?;
        encoder.set_complexity(5).map_err(|e| e.to_string())?;
        // Opus can spend part of the existing bitrate on recovery data.
        encoder.set_inband_fec(true).map_err(|e| e.to_string())?;
        encoder.set_packet_loss_perc(5).map_err(|e| e.to_string())?;
        let mut room = Self {
            socket,
            code: code.into(),
            nonce,
            proof: proof(code, nonce, route.local),
            full_until: Instant::now(),
            seq: 0,
            generation: 0,
            probe: 0,
            old_client_until: Instant::now(),
            members: BTreeMap::new(),
            hello: Instant::now(),
            muted: true,
            encoder,
            send_errors: 0,
        };
        room.sync(route);
        Ok(room)
    }
    pub fn sync(&mut self, route: &Route) {
        self.members
            .retain(|ip, m| route.players.get(ip) == Some(&m.player));
        for (ip, player) in &route.players {
            if let std::collections::btree_map::Entry::Vacant(e) = self.members.entry(*ip) {
                let slot = ip.octets()[3] as u32 + route.local.octets()[3] as u32;
                e.insert(Listener::new(player.clone(), Instant::now(), slot));
                self.hello = Instant::now();
            }
        }
    }
    /// Someone with our code was turned away because the room is full.
    pub fn full(&self, now: Instant) -> bool {
        now < self.full_until
    }
    pub fn old_client(&self, now: Instant) -> bool {
        now < self.old_client_until
    }
    fn send(&mut self, body: Body, now: Instant) {
        let hello = matches!(body, Body::Hello { .. });
        if hello {
            self.probe = self.probe.wrapping_add(1);
        }
        let mut packet = Packet {
            sender: self.nonce,
            echo: 0,
            sequence: if hello { self.probe } else { self.seq },
            generation: self.generation,
            body,
        };
        let mut bytes = [0; HEADER + MAX_AUDIO];
        for (ip, peer) in &mut self.members {
            if hello {
                if !peer.greeting_due(now) {
                    continue;
                }
                peer.presence.probe(self.probe, now);
            } else if !peer.presence.active(now) {
                continue;
            }
            packet.echo = peer.presence.nonce;
            let n = packet.write(&mut bytes);
            if self.socket.send_to(&bytes[..n], (*ip, PORT)).is_err() {
                self.send_errors += 1;
            }
        }
    }
    pub fn poll(&mut self, now: Instant, muted: bool) -> io::Result<()> {
        for peer in self.members.values_mut() {
            if peer.online && !peer.presence.active(now) {
                peer.reset(now);
                peer.online = false;
            }
        }
        if self.muted != muted {
            self.generation = self.generation.wrapping_add(1);
            self.muted = muted;
            self.hello = now;
        }
        if now >= self.hello {
            self.hello = now + Duration::from_millis(500);
            let proof = self.proof;
            self.send(Body::Hello { muted, proof }, now);
        }
        let mut others = self
            .members
            .values()
            .filter(|m| m.presence.nonce != 0 && now < m.greet_fast_until)
            .count();
        let mut buf = [0; HEADER + MAX_AUDIO + 1];
        // Bound work per tick, even if a peer floods the private port.
        for _ in 0..64 {
            let (size, source) = match self.socket.recv_from(&mut buf) {
                Ok(pair) => pair,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                // Windows returns this after an ICMP reply from a closed UDP port.
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused
                    ) || e.raw_os_error() == Some(10040) =>
                {
                    continue
                }
                Err(e) => return Err(e),
            };
            let SocketAddr::V4(addr) = source else {
                continue;
            };
            if addr.port() != PORT {
                continue;
            }
            let Some(peer) = self.members.get_mut(addr.ip()) else {
                continue;
            };
            let Some(p) = Packet::parse(&buf[..size]) else {
                let old = (size == 25 && buf.starts_with(b"BVO1"))
                    || (size == HEADER && buf.starts_with(b"BVO2"));
                if old && buf[4] <= 1 {
                    self.old_client_until = now + Duration::from_secs(3);
                }
                continue;
            };
            let valid = p.echo == self.nonce && p.sender == peer.presence.nonce;
            match p.body {
                // Another room, or a stranger guessing. Stay silent.
                Body::Hello { proof: shown, .. }
                    if shown != proof(&self.code, p.sender, *addr.ip()) => {}
                Body::Hello { muted, .. } if p.sender != peer.retired => {
                    if peer.presence.nonce == 0 || now >= peer.greet_fast_until {
                        if others + 1 >= MAX_ROOM {
                            // Outlasts the gap between two rare greetings.
                            self.full_until = now + GREET_REST + Duration::from_secs(1);
                            continue;
                        }
                        others += 1;
                    }
                    peer.greet_fast_until = now + GREET_HEARD;
                    if peer.presence.nonce != p.sender {
                        peer.session(p.sender, now);
                        self.hello = now;
                    }
                    peer.state(p.generation, muted, now);
                    // Reply only to a known overlay endpoint. Only the far end
                    // can use this acknowledgement to renew its own probe.
                    let reply = Packet {
                        sender: self.nonce,
                        echo: p.sender,
                        sequence: p.sequence,
                        generation: self.generation,
                        body: Body::Ack,
                    };
                    let mut answer = [0; HEADER + MAX_AUDIO];
                    let n = reply.write(&mut answer);
                    if self.socket.send_to(&answer[..n], addr).is_err() {
                        self.send_errors += 1;
                    }
                }
                Body::Ack if valid => {
                    peer.presence.ack(p.sequence, now);
                    peer.online = peer.presence.active(now);
                }
                Body::Leave if valid => peer.session(0, now),
                Body::Audio(data) if valid && peer.presence.active(now) => {
                    if peer.state(p.generation, false, now) {
                        peer.audio.push(p.sequence, data, now)
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    pub fn has_listeners(&self, now: Instant) -> bool {
        self.members.values().any(|m| m.presence.active(now))
    }
    pub fn capture(&mut self, pcm: &Pcm, now: Instant) -> Result<(), String> {
        if self.muted || !self.has_listeners(now) {
            return Ok(());
        }
        let mut data = [0; MAX_AUDIO];
        let n = self
            .encoder
            .encode(pcm, &mut data)
            .map_err(|e| e.to_string())?;
        self.seq = self.seq.wrapping_add(1);
        self.send(Body::Audio(&data[..n]), now);
        Ok(())
    }
    pub fn playback(&mut self, now: Instant, volumes: &BTreeMap<String, f32>) -> Pcm {
        let mut mix = [0.; FRAME];
        for peer in self.members.values_mut() {
            if peer.presence.active(now) {
                peer.mix(
                    now,
                    &mut mix,
                    volumes.get(&peer.player.id).copied().unwrap_or(1.0),
                );
            }
        }
        mix.map(|s| s as i16)
    }
    pub fn members(&self, now: Instant) -> Vec<Member> {
        self.members
            .iter()
            .filter_map(|(&ip, m)| {
                Some(Member {
                    quality: m.presence.quality(now)?,
                    ip,
                    player: m.player.clone(),
                    muted: m.presence.muted,
                    speaking: now < m.lit_until && !m.presence.muted,
                })
            })
            .collect()
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        self.send(Body::Leave, Instant::now());
    }
}
