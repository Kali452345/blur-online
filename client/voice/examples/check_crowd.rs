//! A full network on isolated loopback addresses: one overfull room, one small
//! room and strangers. Time is simulated, so the run takes seconds.
use blur_online_core::voice::{Player, Route, MAX_ROOM};
use blur_voice::room::Room;
use std::{
    collections::BTreeMap,
    net::Ipv4Addr,
    time::{Duration, Instant},
};

fn received() -> u64 {
    let text = std::fs::read_to_string("/proc/net/snmp").expect("counters");
    let row = text.lines().filter(|l| l.starts_with("Udp:")).nth(1);
    let value = row.and_then(|l| l.split_whitespace().nth(1));
    value.and_then(|v| v.parse().ok()).expect("UDP counter")
}

fn main() {
    let all: Vec<Ipv4Addr> = (2..=254).map(|n| Ipv4Addr::new(10, 77, 50, n)).collect();
    let mut rooms: Vec<Room> = all
        .iter()
        .enumerate()
        .map(|(i, &local)| {
            let players: BTreeMap<_, _> = all
                .iter()
                .filter(|&&ip| ip != local)
                .map(|&ip| {
                    let id = ip.to_string();
                    (
                        ip,
                        Player {
                            name: id.clone(),
                            id,
                        },
                    )
                })
                .collect();
            let code = match i {
                0..=19 => "CROWDED".to_string(),
                20..=24 => "SMALL".to_string(),
                _ => format!("ALONE{i}"),
            };
            Room::open(&Route { local, players }, &code).expect("open room")
        })
        .collect();
    let start = Instant::now() + Duration::from_secs(1);
    let mut before = 0;
    for ms in (0..30_000).step_by(20) {
        let now = start + Duration::from_millis(ms);
        if ms == 20_000 {
            before = received();
        }
        for room in &mut rooms {
            room.poll(now, true).expect("poll");
        }
    }
    let now = start + Duration::from_secs(30);
    let sizes: Vec<_> = rooms.iter().map(|r| r.members(now).len()).collect();
    // The first sixteen all hear each other, the rest are told why they cannot.
    assert!(sizes[..16].iter().all(|&n| n == MAX_ROOM - 1), "{sizes:?}");
    assert!(sizes[16..20].iter().all(|&n| n == 0), "{sizes:?}");
    assert!(
        rooms[16..20].iter().all(|r| r.full(now)),
        "full room not reported"
    );
    assert!(sizes[20..25].iter().all(|&n| n == 4), "{sizes:?}");
    assert!(sizes[25..].iter().all(|&n| n == 0), "{sizes:?}");
    let rate = (received() - before) as f64 / 10. / all.len() as f64;
    println!("253 voice clients: rooms stay separate, {rate:.0} packets/s received per client");
    assert!(rate < 80., "greetings flood the network");
}
