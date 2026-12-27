//! The shell harness supplies three isolated loopback addresses. This forwarder
//! lets the real room sockets and codec run against a deterministic packet trace.
use blur_online_core::voice::{proof, Body, Packet, Player, Route, HEADER, MAX_AUDIO, PORT};
use blur_voice::room::{level, Room, FRAME};
use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, UdpSocket},
    time::{Duration, Instant},
};

fn ip(n: u8) -> Ipv4Addr {
    Ipv4Addr::new(10, 77, 50, n)
}
fn endpoint(n: u8) -> Room {
    Room::open(&Route {
        local: ip(n),
        players: BTreeMap::from([(
            ip(3),
            Player {
                id: "1".into(),
                name: "Test peer".into(),
            },
        )]),
    }, "TEST")
    .expect("test endpoint")
}
fn main() {
    let hub = UdpSocket::bind((ip(3), PORT)).expect("isolated forwarder");
    hub.set_nonblocking(true).expect("nonblocking");
    let (mut a, mut b) = (endpoint(2), endpoint(254));
    let start = Instant::now() + Duration::from_secs(1);
    let mut inflight: Vec<(u64, u8, Vec<u8>)> = Vec::new();
    let tone: [i16; FRAME] =
        std::array::from_fn(|i| ((i as f64 * std::f64::consts::TAU / 80.).sin() * 9000.) as i16);
    let gains = BTreeMap::new();
    let mut dropped = false;
    let mut duplicate = false;
    let mut first = None;
    let mut resumed = false;
    for ms in (0u64..10500).step_by(5) {
        let now = start + Duration::from_millis(ms);
        inflight.retain(|(due, dest, data)| {
            if *due > ms {
                return true;
            }
            hub.send_to(data, (ip(*dest), PORT)).expect("deliver");
            false
        });
        a.poll(now, ms < 2000).expect("poll sender");
        b.poll(now, true).expect("poll listener");
        if ms % 20 == 0 {
            if (2000..2200).contains(&ms) || (3000..10500).contains(&ms) {
                a.capture(&tone, now).expect("send frame");
            }
            let audio = b.playback(now, &gains);
            if level(&audio) > 0.003 {
                first.get_or_insert(ms);
                assert!(!(2600..3000).contains(&ms), "old audio replayed at {ms}");
                if ms > 9500 {
                    resumed = true;
                }
            }
        }
        if ms == 1800 {
            let quality = a.members(now)[0].quality;
            assert_eq!(quality.ping_ms, 80.);
            assert_eq!(quality.jitter_ms, Some(0.));
        }
        if ms == 7500 {
            assert!(
                a.members(now).is_empty() && b.members(now).is_empty(),
                "one-way peer still listed"
            );
        }
        let mut buf = [0u8; 1024];
        loop {
            let (n, addr) = match hub.recv_from(&mut buf) {
                Ok(pair) => pair,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => panic!("forwarder: {e}"),
            };
            let dest = if addr.ip() == ip(2) { 254 } else { 2 };
            // Both ends see the forwarder's address, so greetings must prove it.
            let mut out = [0; HEADER + MAX_AUDIO];
            let mut packet = Packet::parse(&buf[..n]).expect("voice packet");
            if let Body::Hello { proof: shown, .. } = &mut packet.body {
                *shown = proof("TEST", packet.sender, ip(3));
            }
            assert_eq!(packet.write(&mut out), n);
            if dest == 254 && ms == 2000 && matches!(packet.body, Body::Hello { muted: false, .. }) {
                dropped = true;
                continue;
            }
            if dest == 254 && (4000..8000).contains(&ms) {
                if ms >= 7100 {
                    assert!(
                        !matches!(packet.body, Body::Audio(_)),
                        "sending on expired path"
                    );
                }
                continue;
            }
            if matches!(packet.body, Body::Audio(_)) && packet.sequence == 10 {
                duplicate = true;
                inflight.push((ms + 600, dest, out[..n].to_vec()));
            }
            inflight.push((ms + 40, dest, out[..n].to_vec()));
        }
    }
    assert!(dropped && duplicate && resumed);
    assert_eq!(first, Some(2080), "unmute lost the first frame");
    println!(
        "Dropped unmute, delayed duplicate, round-trip metrics, one-way expiry and recovery passed"
    );
}
