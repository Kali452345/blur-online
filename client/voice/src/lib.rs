//! The UI never captures audio or blocks on a network poll. The worker owns
//! the UDP socket and audio devices, including while the game has focus.
mod audio;
pub mod room;
mod ui;

use blur_online_core::voice::{FrameClock, Route};
use room::{Member, Room, FRAME};
use std::{
    collections::BTreeMap,
    net::UdpSocket,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Default, Clone)]
pub struct Link(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    route: Option<Arc<Route>>,
    updated: Option<Instant>,
    joined: bool,
    room: String,
    mic: bool,
    ptt: bool,
    overlay: bool,
    volumes: BTreeMap<String, f32>,
    report: Report,
    warning: String,
    shutdown: bool,
}

#[derive(Default)]
struct Report {
    running: bool,
    old_client: bool,
    full: bool,
    members: Vec<Member>,
    level: f32,
    talking: bool,
    errors: u64,
}

impl State {
    fn available(&self) -> bool {
        self.route.is_some()
            && self
                .updated
                .is_some_and(|t| t.elapsed() < Duration::from_secs(7))
    }
    fn leave(&mut self) {
        self.joined = false;
        self.mic = false;
        self.report = Report::default();
        self.warning.clear();
        self.volumes.clear();
    }
}
impl Link {
    pub fn update(&self, route: Option<Route>) {
        if let Ok(mut state) = self.0.lock() {
            if !state.available()
                || state.route.as_ref().map(|r| r.local) != route.as_ref().map(|r| r.local)
            {
                state.mic = false;
                state.report = Report::default();
            }
            if state.route.as_deref() != route.as_ref() {
                state.route = route.map(Arc::new);
            }
            state.updated = Some(Instant::now());
        }
    }
    pub fn leave(&self) {
        if let Ok(mut s) = self.0.lock() {
            s.leave();
        }
    }
}

pub struct Voice {
    link: Link,
    worker: Option<thread::JoinHandle<()>>,
}
impl Voice {
    pub fn new() -> Self {
        let link = Link::default();
        if let Ok(mut s) = link.0.lock() {
            s.overlay = true;
        }
        let thread_link = link.clone();
        let worker = thread::Builder::new()
            .name("blur-voice".into())
            .spawn(move || worker(thread_link))
            .ok();
        Self { link, worker }
    }
    pub fn link(&self) -> Link {
        self.link.clone()
    }
}
impl Default for Voice {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for Voice {
    fn drop(&mut self) {
        if let Ok(mut s) = self.link.0.lock() {
            s.shutdown = true;
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(windows)]
fn talk_key() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
    }
    unsafe { GetAsyncKeyState(0x77) < 0 } // F8, current state only.
}

#[cfg(target_os = "linux")]
fn talk_key() -> bool {
    use x11_dl::xlib;
    struct Display(xlib::Xlib, *mut xlib::Display, u8);
    impl Drop for Display {
        fn drop(&mut self) {
            unsafe {
                (self.0.XCloseDisplay)(self.1);
            }
        }
    }
    thread_local! {
        static X: Option<Display> = (||{
            let lib=xlib::Xlib::open().ok()?;
            let display=unsafe{(lib.XOpenDisplay)(std::ptr::null())};
            if display.is_null(){return None}
            let code=unsafe{(lib.XKeysymToKeycode)(display,0xffc5)}; // XK_F8
            Some(Display(lib,display,code))
        })();
    }
    X.with(|d| {
        let Some(Display(lib, display, code)) = d else {
            return false;
        };
        let mut keys = [0; 32];
        unsafe {
            (lib.XQueryKeymap)(*display, keys.as_mut_ptr());
        }
        keys[(*code / 8) as usize] & (1 << (*code % 8)) != 0
    })
}

fn worker(link: Link) {
    loop {
        let Ok(mut state) = link.0.lock() else { break };
        if state.shutdown {
            break;
        }
        let route = state
            .route
            .clone()
            .filter(|_| state.joined && state.available());
        let code = blur_online_core::voice::room_code(&state.room);
        if let (Some(route), Some(code)) = (route, code) {
            drop(state);
            let result = run(&link, route, &code);
            if let Ok(mut s) = link.0.lock() {
                s.report = Report::default();
                s.mic = false;
                if let Err(e) = result {
                    if s.joined {
                        s.warning = e;
                        s.joined = false;
                    }
                }
            }
        } else {
            state.mic = false;
            drop(state);
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn run(link: &Link, mut route: Arc<Route>, code: &str) -> Result<(), String> {
    let mut room = Room::open(&route, code)?;
    let mut io = None;
    let mut capturing = false;
    let start = Instant::now();
    let mut clock = FrameClock::new(start);
    let mut next_ui = start;
    let mut next_check = start;
    let mut speech_until = start;
    let mut held = false;
    let mut had_listeners = false;
    let mut meter = 0.0f32;
    let mut frame = [0; FRAME];
    let mut gains = BTreeMap::new();
    loop {
        let now = Instant::now();
        let (current, mic, ptt) = {
            let s = link.0.lock().map_err(|_| "Voice controls unavailable")?;
            // Leaving and joining another room can fall between two checks.
            let same = blur_online_core::voice::room_code(&s.room).as_deref() == Some(code);
            if !s.joined || s.shutdown || !s.available() || !same {
                return Ok(());
            }
            (s.route.clone(), s.mic, s.ptt)
        };
        let Some(current) = current else {
            return Ok(());
        };
        if current.local != route.local {
            return Ok(());
        }
        if !Arc::ptr_eq(&current, &route) {
            room.sync(&current);
            route = current;
        }
        if now >= next_check {
            next_check = now + Duration::from_millis(500);
            if UdpSocket::bind((route.local, 0)).is_err() {
                link.update(None);
                return Ok(());
            }
        }
        if io.is_none() || mic != capturing {
            drop(io.take());
            io = audio::Device::open(mic);
            if io.is_none() && mic {
                if let Ok(mut s) = link.0.lock() {
                    s.mic = false;
                    s.warning =
                        "Cannot open the microphone. Check your default device and permissions."
                            .into();
                }
                continue;
            }
            capturing = mic;
            held = false;
            meter = 0.;
            speech_until = now;
            if io.is_none() {
                return Err(
                    "Cannot open audio output. Check your default playback device and rejoin."
                        .into(),
                );
            }
            // Device startup can block. Recheck mute and tunnel state.
            continue;
        }
        let Some(device) = io.as_mut() else { continue };
        if !device.running() {
            return Err("Audio device stopped. Check your headset and rejoin.".into());
        }
        room.poll(now, !mic)
            .map_err(|e| format!("Voice socket failed. {e}"))?;
        let listeners = room.has_listeners(now);
        if mic && had_listeners && !listeners {
            // Do not reopen a live microphone into a later session.
            let mut s = link.0.lock().map_err(|_| "Voice controls unavailable")?;
            s.mic = false;
            s.warning = "Mic muted because the last voice connection ended.".into();
            had_listeners = false;
            continue;
        }
        had_listeners = listeners;
        if clock.due(now) {
            if mic {
                let pressed = !ptt || talk_key();
                // Discard samples queued before the push-to-talk keypress.
                let flush = ptt && pressed && !held;
                held = pressed;
                if !pressed {
                    speech_until = now;
                }
                if device.read(&mut frame, flush) {
                    let level = room::level(&frame);
                    meter = meter.max(level);
                    if pressed && level > 0.009 {
                        speech_until = now + Duration::from_millis(200);
                    }
                    if pressed && (ptt || now < speech_until) {
                        room.capture(&frame, now)?;
                    }
                }
            }
            device.play(&room.playback(now, &gains));
        }
        if now >= next_ui {
            next_ui = now + Duration::from_millis(70);
            let mut s = link.0.lock().map_err(|_| "Voice controls unavailable")?;
            if !s.joined || !s.available() {
                return Ok(());
            }
            gains.clone_from(&s.volumes);
            s.report = Report {
                running: true,
                old_client: room.old_client(now),
                full: room.full(now),
                members: room.members(now),
                level: meter,
                talking: mic && now < speech_until,
                errors: room.send_errors,
            };
            meter = 0.;
        }
        thread::sleep(Duration::from_millis(5));
    }
}
