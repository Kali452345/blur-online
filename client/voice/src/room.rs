use blur_online_core::voice::{
    playout::{Playout, Step},
    Body, Packet, Player, Presence, Quality, Route, HEADER, MAX_AUDIO, PORT,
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
    decoder: Decoder,
    audio: Playout,
    lit_until: Instant,
    retired: u64,
    online: bool,
}
impl Listener {
    fn new(player: Player, now: Instant) -> Result<Self, String> {
        Ok(Self {
            player,
            presence: Presence::default(),
            decoder: Decoder::new(48000, Channels::Mono).map_err(|e| e.to_string())?,
            audio: Playout::default(),
            lit_until: now,
            retired: 0,
            online: false,
        })
    }
    fn reset(&mut self, now: Instant) {
        self.audio.clear();
        self.lit_until = now;
        let _ = self.decoder.reset_state();
    }
    fn session(&mut self, nonce: u64, now: Instant) {
        if self.presence.nonce != 0 {
            self.retired = self.presence.nonce;
        }
        self.presence = Presence::session(nonce);
        self.audio = Playout::default();
        self.online = false;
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
        let mut samples = [0; FRAME];
        let (result, original) = match self.audio.take(now) {
            Step::Silent => return,
            Step::Frame(data) => (self.decoder.decode(&data, &mut samples, false), true),
            Step::Repair(next) => (self.decoder.decode(next, &mut samples, true), false),
            Step::Conceal => (self.decoder.decode(&[], &mut samples, false), false),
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
    nonce: u64,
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
    pub fn open(route: &Route) -> Result<Self, String> {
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
            nonce,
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
        room.sync(route)?;
        Ok(room)
    }
    pub fn sync(&mut self, route: &Route) -> Result<(), String> {
        self.members
            .retain(|ip, m| route.players.get(ip) == Some(&m.player));
        for (ip, player) in &route.players {
            if let std::collections::btree_map::Entry::Vacant(e) = self.members.entry(*ip) {
                e.insert(Listener::new(player.clone(), Instant::now())?);
                self.hello = Instant::now();
            }
        }
        Ok(())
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
            self.send(Body::Hello { muted }, now);
        }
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
                if size == 25 && buf.starts_with(b"BVO1") && buf[4] <= 1 {
                    self.old_client_until = now + Duration::from_secs(3);
                }
                continue;
            };
            let valid = p.echo == self.nonce && p.sender == peer.presence.nonce;
            match p.body {
                Body::Hello { muted } if p.sender != peer.retired => {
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
