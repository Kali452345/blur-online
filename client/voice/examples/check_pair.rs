//! A synthetic audio endpoint for tests/voice-native.sh, never shipped.
use blur_online_core::{protocol::parse_peers, voice::Route};
use blur_voice::room::{Room, FRAME, PERIOD};
use std::{
    collections::BTreeMap,
    env,
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn main() {
    let ip = env::args().nth(1).expect("test IP");
    let first = ip.ends_with(".254");
    let (send, expected) = if first { (440., 660.) } else { (660., 440.) };
    let output = Command::new("easytier-cli")
        .args(["-p", "127.0.0.1:15889", "-o", "json", "peer"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let peers = parse_peers(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    let route = Route::from_peers(&ip, &peers, "relay").unwrap();
    assert_eq!(route.players.len(), 1);
    // Someone on the same network with another code must stay invisible.
    if env::args().nth(2).as_deref() == Some("stranger") {
        let mut room = Room::open(&route, "OTHER").unwrap();
        let end = Instant::now() + Duration::from_secs(4);
        while Instant::now() < end {
            let now = Instant::now();
            room.poll(now, false).unwrap();
            assert!(room.members(now).is_empty(), "joined with the wrong code");
            thread::sleep(Duration::from_millis(4));
        }
        println!("{ip} stayed out of the room without its code");
        return;
    }
    let mut room = Room::open(&route, "TEST").unwrap();
    assert!(room.members(Instant::now()).is_empty());
    let mut next = Instant::now();
    let start = next;
    let mut ready = None;
    let mut received = 0;
    let mut speaking = false;
    let mut muted = false;
    let mut left = false;
    let mut silenced = false;
    let mut gains = BTreeMap::new();
    let mut phase = 0.;
    loop {
        let now = Instant::now();
        assert!(
            now.duration_since(start) < Duration::from_secs(10),
            "handshake timeout"
        );
        let time = ready
            .map_or(Duration::ZERO, |t| now.duration_since(t))
            .as_millis();
        let mute = time < 900 || time >= 2700;
        room.poll(now, mute).unwrap();
        let members = room.members(now);
        if let Some(m) = members.first() {
            ready.get_or_insert(now);
            if time > 1100 && time < 2400 {
                speaking |= m.speaking;
                gains.insert(
                    m.player.id.clone(),
                    if (1900..2100).contains(&time) { 0. } else { 1. },
                );
            }
            if time > 3000 {
                muted |= m.muted && !m.speaking;
            }
        } else if time > 3400 {
            left = true;
            break;
        }
        if now >= next {
            let mut pcm = [0; FRAME];
            for sample in &mut pcm {
                phase += std::f64::consts::TAU * send / 48000.;
                *sample = (phase.sin() * 9000.) as i16;
            }
            // Attempt capture even while muted to check the transport gate.
            room.capture(&pcm, now).unwrap();
            let mix = room.playback(now, &gains);
            if (1900..2100).contains(&time) || (3200..3400).contains(&time) {
                assert!(mix.iter().all(|&s| s == 0));
                silenced = true;
            } else if time > 1100 && time < 2400 {
                let hz = mix.windows(2).filter(|p| p[0] < 0 && p[1] >= 0).count() as f64 * 50.;
                if (hz - expected).abs() < 55. {
                    received += 1;
                }
            }
            next += PERIOD;
        }
        if time > if first { 3900 } else { 5000 } {
            break;
        }
        thread::sleep(Duration::from_millis(4));
    }
    assert!(received>25 && speaking && muted && silenced && (first || left),
            "{ip} received={received} speaking={speaking} muted={muted} silenced={silenced} left={left}");
    println!("{ip} decoded {received} frames near {expected} Hz, speaker and mute checks passed");
}
