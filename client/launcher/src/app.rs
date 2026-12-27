use crate::engine::{BroadcastState, CommandMsg, EngineHandle, EngineStatus, Snapshot};
use crate::game;
use crate::logger::Logger;
use crate::platform;
use blur_online_core::diagnose::RttSamples;
use blur_online_core::protocol::{nat_type_name, Role};
use blur_online_core::provision::{
    self, EASYTIER_VERSION, NETWORK_NAME, RELAY_HOSTNAME, SERVER_HOST, SERVER_PORT,
};
use blur_online_core::settings::{AppPaths, Settings};
use blur_online_core::{human_bytes, human_rate};
use egui::{Color32, RichText};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BG: Color32 = Color32::from_rgb(9, 13, 20);
const PANEL: Color32 = Color32::from_rgb(14, 19, 29);
const CARD: Color32 = Color32::from_rgb(20, 27, 40);
const CARD_ALT: Color32 = Color32::from_rgb(24, 33, 49);
const BORDER: Color32 = Color32::from_rgb(38, 50, 70);
const TEXT: Color32 = Color32::from_rgb(231, 237, 247);
const MUTED: Color32 = Color32::from_rgb(142, 156, 178);
const GREEN: Color32 = Color32::from_rgb(74, 222, 128);
const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
const RED: Color32 = Color32::from_rgb(248, 113, 113);
const ORANGE: Color32 = Color32::from_rgb(255, 122, 26);
const BLUE: Color32 = Color32::from_rgb(59, 130, 246);

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Play,
    Players,
    Diagnostics,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    Host,
    Join,
}

#[derive(Default, Clone)]
struct RateSample {
    rx: u64,
    tx: u64,
    at: Option<Instant>,
    rx_rate: f64,
    tx_rate: f64,
}

struct Toast {
    text: String,
    until: Instant,
    error: bool,
}

pub struct App {
    paths: AppPaths,
    logger: Arc<Logger>,
    settings: Settings,
    engine: EngineHandle,
    voice: blur_voice::Voice,
    snap: Snapshot,
    view: View,
    runtime_core: PathBuf,
    runtime_ok: bool,
    runtime_error: Option<String>,
    game_path: Option<PathBuf>,
    game_note: String,
    pending: Option<Pending>,
    pending_at: Option<Instant>,
    auto_attempted: bool,
    last_size_save: Instant,
    toast: Option<Toast>,
    rates: HashMap<String, RateSample>,
    jitter: HashMap<String, RttSamples>,
    show_logs: bool,
    confirm_cleanup: bool,
    confirm_uninstall: bool,
    last_status: EngineStatus,
    /// Enabled inbound Block rules for Blur.exe (see `firewall::block_rules_script`).
    blur_blocked: Vec<String>,
    block_check: Option<Receiver<Result<Vec<String>, String>>>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        paths: AppPaths,
        logger: Arc<Logger>,
        runtime_dir: PathBuf,
        runtime_error: Option<String>,
    ) -> Self {
        style(&cc.egui_ctx);
        let settings = Settings::load(&paths.settings_file);
        let game_path = settings
            .game_path
            .as_ref()
            .map(PathBuf::from)
            .filter(|p| game::validate_blur(p).is_ok())
            .or_else(|| game::detect());
        let game_note = match &game_path {
            Some(_) => "Blur installation detected".into(),
            None => "Blur not found yet".into(),
        };
        let runtime_ok = runtime_error.is_none() && runtime_dir.join("easytier-core.exe").exists();
        let core = runtime_dir.join("easytier-core.exe");
        let cli = runtime_dir.join("easytier-cli.exe");
        let voice = blur_voice::Voice::new(false);
        let engine = EngineHandle::spawn(
            core.clone(),
            cli,
            paths.log_dir.clone(),
            settings.broadcast_relay,
            voice.link(),
        );
        Self {
            paths,
            logger,
            settings,
            engine,
            voice,
            snap: Snapshot::default(),
            view: View::Play,
            runtime_core: core,
            runtime_ok,
            runtime_error,
            game_path,
            game_note,
            pending: None,
            pending_at: None,
            auto_attempted: false,
            last_size_save: Instant::now(),
            toast: None,
            rates: HashMap::new(),
            jitter: HashMap::new(),
            show_logs: false,
            confirm_cleanup: false,
            confirm_uninstall: false,
            last_status: EngineStatus::Idle,
            blur_blocked: Vec::new(),
            block_check: None,
        }
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            until: Instant::now() + Duration::from_secs(6),
            error,
        });
        if error {
            self.logger.warn(&self.toast.as_ref().unwrap().text);
        }
    }

    fn save_settings(&self) {
        if let Err(e) = self.settings.save(&self.paths.settings_file) {
            self.logger.warn(&format!("settings save failed: {e}"));
        }
    }

    fn connect(&mut self) {
        if !self.runtime_ok {
            self.toast(
                self.runtime_error
                    .clone()
                    .unwrap_or_else(|| "Networking runtime is missing.".into()),
                true,
            );
            return;
        }
        if !provision::is_provisioned() {
            self.toast(
                "This build has no network credentials. Use the provisioned build.",
                true,
            );
            return;
        }
        platform::note_windivert_origin(&self.paths.runtime_dir);
        self.apply_firewall_rules();
        self.engine.send(CommandMsg::Connect);
        self.last_status = EngineStatus::Starting;
    }

    fn apply_firewall_rules(&mut self) {
        match platform::apply_firewall(&self.runtime_core, self.game_path.as_deref()) {
            Ok(()) => self.logger.info("firewall rules applied"),
            Err(e) => {
                self.logger.warn(&format!("firewall rules failed: {e}"));
                self.toast(format!("Firewall rules failed: {e}"), true);
            }
        }
        self.start_block_check();
    }

    /// The Blur allow rule is created on connect. A path picked later would
    /// otherwise have no rule until the next reconnect.
    fn game_path_changed(&mut self) {
        if !matches!(self.snap.status, EngineStatus::Idle) {
            self.apply_firewall_rules();
        } else {
            self.start_block_check();
        }
    }

    /// Off the UI thread: listing every firewall rule can take a few seconds.
    fn start_block_check(&mut self) {
        let Some(path) = self.game_path.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(platform::blur_block_rules(&path));
        });
        self.block_check = Some(rx);
    }

    fn poll_block_check(&mut self) {
        let Some(rx) = &self.block_check else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.block_check = None;
                return;
            }
        };
        self.block_check = None;
        match result {
            Ok(names) => {
                let newly_blocked = !names.is_empty() && self.blur_blocked.is_empty();
                if names.is_empty() {
                    self.logger.info("no Windows Firewall rule blocks Blur.exe");
                } else {
                    self.logger.warn(&format!(
                        "Windows Firewall blocks Blur.exe with {} rule(s)",
                        names.len()
                    ));
                }
                self.blur_blocked = names;
                if newly_blocked {
                    self.toast(
                        "Windows Firewall blocks Blur, so friends cannot see a lobby you host. Open Diagnostics to allow it.",
                        true,
                    );
                }
            }
            Err(e) => self.logger.warn(&format!("firewall check failed: {e}")),
        }
    }

    fn allow_blur(&mut self) {
        let names = self.blur_blocked.clone();
        match platform::disable_firewall_rules(&names) {
            Ok(()) => {
                self.logger.info(&format!(
                    "disabled {} Windows Firewall rule(s) that blocked Blur.exe",
                    names.len()
                ));
                self.blur_blocked.clear();
                self.toast(
                    "Blur is allowed through Windows Firewall. Reopen Blur's LAN screen.",
                    false,
                );
                self.start_block_check();
            }
            Err(e) => self.toast(e, true),
        }
    }

    fn disconnect(&mut self) {
        self.voice.link().leave();
        self.engine.send(CommandMsg::Disconnect);
        self.pending = None;
        self.pending_at = None;
    }

    fn pick_game(&mut self) {
        let picked = rfd::FileDialog::new()
            .add_filter("Blur executable", &["exe"])
            .set_title("Select Blur.exe")
            .pick_file();
        if let Some(path) = picked {
            match game::validate_blur(&path) {
                Ok(()) => {
                    self.game_note = "Blur installation selected".into();
                    self.game_path = Some(path.clone());
                    self.settings.game_path = Some(path.to_string_lossy().to_string());
                    self.save_settings();
                    self.toast("Blur path saved.", false);
                    self.game_path_changed();
                }
                Err(e) => self.toast(e, true),
            }
        }
    }

    fn detect_game(&mut self) {
        match game::detect() {
            Some(path) => {
                self.game_note = "Blur installation detected".into();
                self.game_path = Some(path.clone());
                self.settings.game_path = Some(path.to_string_lossy().to_string());
                self.save_settings();
                self.toast("Blur found automatically.", false);
                self.game_path_changed();
            }
            None => {
                self.game_note = "Not found. Locate Blur.exe manually.".into();
                self.toast("Blur was not found in the usual places.", true);
            }
        }
    }

    fn request_launch(&mut self, mode: Pending) {
        if self.game_path.is_none() {
            self.view = View::Settings;
            self.toast("Select your Blur.exe first.", true);
            return;
        }
        self.pending = Some(mode);
        self.pending_at = Some(Instant::now());
        if !self.snap.is_connected() {
            self.connect();
            self.toast("Connecting, then launching Blur…", false);
        } else {
            self.launch_pending();
        }
    }

    fn launch_pending(&mut self) {
        let Some(mode) = self.pending.take() else {
            return;
        };
        self.pending_at = None;
        let Some(path) = self.game_path.clone() else {
            return;
        };
        match game::launch(&path) {
            Ok(()) => {
                self.settings.last_mode = match mode {
                    Pending::Host => "host".into(),
                    Pending::Join => "join".into(),
                };
                self.save_settings();
                self.logger.info(match mode {
                    Pending::Host => "Blur launched (host)",
                    Pending::Join => "Blur launched (join)",
                });
                self.toast(
                    match mode {
                        Pending::Host => "Blur launched. Multiplayer → LAN → Host Game.",
                        Pending::Join => {
                            "Blur launched. Multiplayer → LAN → pick your friend's lobby."
                        }
                    },
                    false,
                );
            }
            Err(e) => self.toast(e, true),
        }
    }

    fn launch_only(&mut self) {
        let Some(path) = self.game_path.clone() else {
            self.view = View::Settings;
            self.toast("Select your Blur.exe first.", true);
            return;
        };
        if let Err(e) = game::launch(&path) {
            self.toast(e, true);
        }
    }

    fn handle_snapshot(&mut self, snap: Snapshot) {
        let now = Instant::now();
        if !snap.is_connected() {
            self.rates.clear();
            self.jitter.clear();
        }
        let mut previous = std::mem::take(&mut self.jitter);
        for p in &snap.peers {
            let key = if p.id.is_empty() {
                p.ipv4.clone()
            } else {
                p.id.clone()
            };
            let entry = self.rates.entry(key.clone()).or_default();
            let (rx, tx) = (p.rx(), p.tx());
            if let Some(at) = entry.at {
                let secs = now.duration_since(at).as_secs_f64();
                if secs >= 0.5 {
                    entry.rx_rate = rx.saturating_sub(entry.rx) as f64 / secs;
                    entry.tx_rate = tx.saturating_sub(entry.tx) as f64 / secs;
                }
            }
            entry.rx = rx;
            entry.tx = tx;
            entry.at = Some(now);

            if let Some(lat) = p.latency_ms().filter(|_| snap.is_connected()) {
                let mut samples = previous.remove(&key).unwrap_or_default();
                samples.observe(lat);
                self.jitter.insert(key, samples);
            }
        }
        let was = self.last_status.clone();
        self.last_status = snap.status.clone();
        let connected = snap.is_connected();
        self.snap = snap;
        if connected && self.pending.is_some() {
            self.launch_pending();
        }
        if connected && was != EngineStatus::Connected {
            self.logger.info("tunnel connected");
        }
    }

    fn diagnostics_text(&self) -> String {
        let mut s = String::new();
        s.push_str("Blur Online diagnostics\r\n");
        s.push_str(&format!("relay={}:{}\r\n", SERVER_HOST, SERVER_PORT));
        s.push_str(&format!("network={}\r\n", NETWORK_NAME));
        s.push_str(&format!("easytier={}\r\n", EASYTIER_VERSION));
        s.push_str(&format!(
            "virtual_ip={}\r\n",
            self.snap.virtual_ip.as_deref().unwrap_or("-")
        ));
        s.push_str(&format!(
            "relay_reachable={}\r\n",
            self.snap.relay_peer().is_some()
        ));
        s.push_str(&format!("broadcast={:?}\r\n", self.snap.broadcast));
        s.push_str(&format!(
            "blur_firewall_block_rules={}\r\n",
            self.blur_blocked.len()
        ));
        if let Some(n) = &self.snap.node {
            s.push_str(&format!(
                "nat={} public_ip={:?}\r\n",
                nat_type_name(n.stun_info.udp_nat_type),
                n.stun_info.public_ip
            ));
        }
        for p in &self.snap.peers {
            s.push_str(&format!(
                "peer host={} ip={} cost={} role={:?} lat={} loss={} proto={} nat={} rx={} tx={}\r\n",
                p.hostname,
                p.ipv4,
                p.cost,
                p.role(RELAY_HOSTNAME),
                p.lat_ms,
                p.loss_rate,
                p.protocol(),
                p.nat_type,
                p.rx_bytes,
                p.tx_bytes
            ));
        }
        s.push_str(&format!(
            "relay_forwarded_bytes={}\r\n",
            self.snap.bytes_forwarded()
        ));
        s
    }

    fn do_cleanup(&mut self) {
        self.engine.shutdown();
        platform::remove_firewall();
        platform::remove_windivert_if_ours(&self.paths.runtime_dir);
        platform::cleanup_data(&self.paths, false);
        platform::message_box(
            "Blur Online",
            "Networking components, firewall rules and the extracted runtime were removed.\n\nYour settings and the BlurOnline.exe file were kept.",
        );
        std::process::exit(0);
    }

    fn do_uninstall(&mut self) {
        self.engine.shutdown();
        platform::remove_firewall();
        platform::remove_windivert_if_ours(&self.paths.runtime_dir);
        platform::cleanup_data(&self.paths, true);
        platform::message_box(
            "Blur Online",
            "Blur Online removed its networking components, firewall rules, runtime and settings.\n\nYou can delete BlurOnline.exe yourself.",
        );
        std::process::exit(0);
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .frame(
                egui::Frame::NONE
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(22, 14)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("BLUR").color(ORANGE).size(24.0).strong());
                    ui.label(RichText::new("ONLINE").color(TEXT).size(24.0).strong());
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("open LAN over EasyTier")
                            .color(MUTED)
                            .size(12.0),
                    );
                    ui.add_space(28.0);
                    for (v, label) in [
                        (View::Play, "Play"),
                        (View::Players, "Players"),
                        (View::Diagnostics, "Diagnostics"),
                        (View::Settings, "Settings"),
                    ] {
                        let selected = self.view == v;
                        let text = RichText::new(label)
                            .color(if selected { TEXT } else { MUTED })
                            .size(15.0);
                        if ui
                            .add(
                                egui::Button::new(text)
                                    .fill(if selected {
                                        CARD_ALT
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .corner_radius(8)
                                    .min_size(egui::vec2(86.0, 32.0)),
                            )
                            .clicked()
                        {
                            self.view = v;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        status_pill(ui, &self.snap);
                    });
                });
            });
    }

    fn play_view(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.heading(
            RichText::new("Your private Blur network")
                .color(TEXT)
                .size(26.0),
        );
        ui.label(
            RichText::new("No Radmin, no Hamachi, no public servers. Encrypted peer-to-peer with a relay fallback.")
                .color(MUTED)
                .size(13.5),
        );
        ui.add_space(18.0);

        ui.columns(2, |cols| {
            card(&mut cols[0], CARD, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (label, color) = status_text(&self.snap);
                    ui.label(RichText::new("●").color(color).size(18.0));
                    ui.add_space(4.0);
                    ui.label(RichText::new(label).color(color).size(19.0).strong());
                });
                ui.add_space(10.0);
                ui.label(RichText::new(&self.snap.message).color(MUTED).size(12.5));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    stat_chip(
                        ui,
                        "VIRTUAL IP",
                        self.snap.virtual_ip.as_deref().unwrap_or("—"),
                        self.snap.virtual_ip.is_some(),
                    );
                    ui.add_space(8.0);
                    let relay = if self.snap.relay_peer().is_some() {
                        let lat = self
                            .snap
                            .relay_peer()
                            .and_then(|p| p.latency_ms())
                            .map(|v| format!(" · {v:.0} ms"))
                            .unwrap_or_default();
                        (format!("online{lat}"), true)
                    } else {
                        ("waiting".to_string(), false)
                    };
                    stat_chip(ui, "RELAY", &relay.0, relay.1);
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let (label, ok) = match self.snap.broadcast {
                        BroadcastState::Enabled { .. } => ("on".to_string(), true),
                        BroadcastState::Starting => ("starting".to_string(), false),
                        BroadcastState::Failed => ("failed".to_string(), false),
                        BroadcastState::Disabled => ("off".to_string(), false),
                        BroadcastState::Unknown => ("waiting".to_string(), false),
                    };
                    stat_chip(ui, "DISCOVERY BRIDGE", &label, ok);
                    ui.add_space(8.0);
                    stat_chip(
                        ui,
                        "PLAYERS",
                        &self.snap.players().len().to_string(),
                        !self.snap.players().is_empty(),
                    );
                });
                ui.add_space(12.0);
                // Keep the off switch available while connecting or retrying,
                // not only after a lease has arrived.
                let tunnel_active = !matches!(self.snap.status, EngineStatus::Idle);
                if tunnel_active {
                    if big_button(
                        ui,
                        "Turn off tunnel",
                        "Stops the tunnel. Blur keeps running.",
                        RED,
                    ) {
                        self.disconnect();
                    }
                } else if big_button(
                    ui,
                    "Turn on tunnel",
                    "Join the shared LAN. Blur can stay open.",
                    BLUE,
                ) {
                    self.connect();
                }
            });

            cols[1].add_space(14.0);
            card(&mut cols[1], CARD, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("Jump into Blur")
                        .color(TEXT)
                        .size(17.0)
                        .strong(),
                );
                ui.label(
                    RichText::new(
                        "Connect first, then choose a role. In Blur open Multiplayer → LAN.",
                    )
                    .color(MUTED)
                    .size(12.5),
                );
                ui.add_space(14.0);
                if big_button(ui, "Host Game", "Create a LAN lobby", ORANGE) {
                    self.request_launch(Pending::Host);
                }
                ui.add_space(8.0);
                if big_button(ui, "Join Game", "Find a friend's lobby", BLUE) {
                    self.request_launch(Pending::Join);
                }
                ui.add_space(8.0);
                if big_button(ui, "Launch Blur", "Just open the game", CARD_ALT) {
                    self.launch_only();
                }
            });
        });

        ui.add_space(12.0);
        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            self.voice.panel(ui);
        });

        ui.add_space(16.0);
        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Blur installation").color(MUTED).size(12.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Change").clicked() {
                        self.pick_game();
                    }
                    if ui.button("Auto-detect").clicked() {
                        self.detect_game();
                    }
                });
            });
            let path = self
                .game_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| "No Blur.exe selected".into());
            ui.label(
                RichText::new(path)
                    .color(if self.game_path.is_some() {
                        TEXT
                    } else {
                        AMBER
                    })
                    .size(13.0),
            );
            ui.label(RichText::new(&self.game_note).color(MUTED).size(11.5));
        });

        ui.add_space(12.0);
        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Recent activity")
                        .color(TEXT)
                        .size(14.0)
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(if self.show_logs {
                            "Hide logs"
                        } else {
                            "Show logs"
                        })
                        .clicked()
                    {
                        self.show_logs = !self.show_logs;
                    }
                });
            });
            ui.add_space(4.0);
            let lines: Vec<String> = if self.show_logs {
                self.snap.log_tail.clone()
            } else {
                self.snap.log_tail.iter().rev().take(3).cloned().collect()
            };
            if lines.is_empty() {
                ui.label(
                    RichText::new("Waiting for the tunnel…")
                        .color(MUTED)
                        .size(11.5),
                );
            }
            for line in lines {
                ui.label(RichText::new(line).color(MUTED).monospace().size(10.5));
            }
        });
    }

    fn players_view(&mut self, ui: &mut egui::Ui) {
        let players = self.snap.players();
        ui.add_space(8.0);
        ui.heading(RichText::new(format!("Connected players · {}", players.len())).color(TEXT));
        ui.label(
            RichText::new("Everyone running BlurOnline on the same network appears here.")
                .color(MUTED)
                .size(12.5),
        );
        ui.add_space(14.0);
        if players.is_empty() {
            card(ui, CARD, |ui| {
                ui.set_width(ui.available_width());
                ui.add_space(18.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("No other players yet")
                            .color(TEXT)
                            .size(17.0),
                    );
                    ui.label(
                        RichText::new(
                            "Send them BlurOnline.exe. Once they connect, their PC shows up here.",
                        )
                        .color(MUTED)
                        .size(12.5),
                    );
                });
                ui.add_space(18.0);
            });
        }
        for p in &players {
            let key = if p.id.is_empty() {
                p.ipv4.clone()
            } else {
                p.id.clone()
            };
            let rate = self.rates.get(&key).cloned().unwrap_or_default();
            let jitter = self
                .jitter
                .get(&key)
                .and_then(|j| j.jitter)
                .map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"));
            card(ui, CARD, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&p.hostname).color(TEXT).size(16.0).strong());
                        ui.label(RichText::new(&p.ipv4).color(MUTED).monospace().size(11.5));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        role_badge(ui, p.role(RELAY_HOSTNAME));
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    metric(ui, "LATENCY", p.lat_ms.as_str(), "ms");
                    metric(ui, "LOSS", p.loss_rate.as_str(), "");
                    metric(ui, "JITTER", &jitter, "ms");
                    metric(ui, "PROTOCOL", p.protocol(), "");
                    metric(ui, "DOWN", &human_rate(rate.rx_rate), "");
                    metric(ui, "UP", &human_rate(rate.tx_rate), "");
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "NAT {} · virtual {} · EasyTier {}",
                        p.nat_type, p.cidr, p.version
                    ))
                    .color(MUTED)
                    .size(10.5),
                );
            });
            ui.add_space(8.0);
        }

        if let Some(r) = self.snap.relay_peer() {
            ui.add_space(4.0);
            card(ui, CARD_ALT, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Relay server").color(MUTED).size(11.5));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{} · {} ms", r.hostname, r.lat_ms))
                                .color(TEXT)
                                .size(12.0),
                        );
                    });
                });
            });
        }
    }

    fn diagnostics_view(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.heading(RichText::new("Network diagnostics").color(TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Copy diagnostics").clicked() {
                    let text = self.diagnostics_text();
                    ui.ctx().copy_text(text);
                    self.toast("Diagnostics copied (no credentials included).", false);
                }
                if ui.button("Open logs").clicked() {
                    platform::open_path(&self.paths.log_dir);
                }
            });
        });
        ui.label(
            RichText::new("Live values from EasyTier's management API. Jitter and throughput are measured locally between refreshes.")
                .color(MUTED)
                .size(12.0),
        );
        ui.add_space(14.0);

        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let nat = self
                    .snap
                    .node
                    .as_ref()
                    .map(|n| nat_type_name(n.stun_info.udp_nat_type))
                    .unwrap_or("—");
                info_cell(ui, "YOUR NAT", nat);
                info_cell(
                    ui,
                    "VIRTUAL IP",
                    self.snap.virtual_ip.as_deref().unwrap_or("—"),
                );
                info_cell(ui, "RELAY", &format!("{}:{}", SERVER_HOST, SERVER_PORT));
                let lat = self
                    .snap
                    .relay_peer()
                    .and_then(|p| p.latency_ms())
                    .map(|v| format!("{v:.1} ms"))
                    .unwrap_or_else(|| "—".into());
                info_cell(ui, "RELAY RTT", &lat);
                info_cell(
                    ui,
                    "RELAY TRAFFIC",
                    &human_bytes(self.snap.bytes_forwarded() as u64),
                );
            });
        });
        ui.add_space(10.0);

        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let bridge = match self.snap.broadcast {
                    BroadcastState::Enabled { forwarded } => format!("on · {forwarded} forwarded"),
                    BroadcastState::Starting => "starting".to_string(),
                    BroadcastState::Failed => "failed".to_string(),
                    BroadcastState::Disabled => "disabled".to_string(),
                    BroadcastState::Unknown => "waiting".to_string(),
                };
                info_cell(ui, "DISCOVERY BRIDGE", &bridge);
                info_cell(
                    ui,
                    "BROADCAST CAPTURED",
                    &format!("{:.0} pkts", self.snap.broadcast_captured()),
                );
                info_cell(ui, "RESTARTS", &self.snap.restart_count.to_string());
                info_cell(ui, "VERSION", EASYTIER_VERSION);
            });
        });
        ui.add_space(14.0);

        if !self.blur_blocked.is_empty() {
            let count = self.blur_blocked.len();
            let mut allow = false;
            card(ui, CARD_ALT, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("Windows Firewall blocks Blur")
                        .color(AMBER)
                        .size(15.0)
                        .strong(),
                );
                ui.label(
                    RichText::new(format!(
                        "{count} rule(s) block incoming traffic to Blur.exe, usually from Blur's first-run network prompt. The tunnel counts as a public network, so you can join games but nobody can see a lobby you host."
                    ))
                    .color(MUTED)
                    .size(12.0),
                );
                ui.add_space(6.0);
                if ui.button("Allow Blur (turns those rules off)").clicked() {
                    allow = true;
                }
            });
            if allow {
                self.allow_blur();
            }
            ui.add_space(14.0);
        }

        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Peers").color(TEXT).size(15.0).strong());
            ui.add_space(6.0);
            egui::Grid::new("peer-grid")
                .num_columns(9)
                .spacing([14.0, 7.0])
                .striped(true)
                .show(ui, |ui| {
                    for h in [
                        "PEER",
                        "VIRTUAL IP",
                        "PATH",
                        "TUNNEL",
                        "RTT",
                        "LOSS",
                        "JITTER",
                        "RX",
                        "TX",
                    ] {
                        ui.label(RichText::new(h).color(MUTED).size(10.0).strong());
                    }
                    ui.end_row();
                    for p in &self.snap.peers {
                        let key = if p.id.is_empty() {
                            p.ipv4.clone()
                        } else {
                            p.id.clone()
                        };
                        let rate = self.rates.get(&key).cloned().unwrap_or_default();
                        let jitter = self
                            .jitter
                            .get(&key)
                            .and_then(|j| j.jitter)
                            .map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"));
                        ui.label(RichText::new(&p.hostname).color(TEXT).size(11.5));
                        ui.label(RichText::new(&p.ipv4).color(MUTED).monospace().size(10.5));
                        let role = p.role(RELAY_HOSTNAME);
                        let path = match role {
                            Role::Local => "local",
                            Role::Server => "server",
                            Role::Direct => "direct",
                            Role::Relay => "relay",
                            Role::Other => &p.cost,
                        };
                        ui.label(
                            RichText::new(path)
                                .color(match role {
                                    Role::Direct => GREEN,
                                    Role::Relay => AMBER,
                                    _ => MUTED,
                                })
                                .size(11.0),
                        );
                        ui.label(RichText::new(p.protocol()).color(MUTED).size(11.0));
                        ui.label(RichText::new(&p.lat_ms).color(TEXT).size(11.0));
                        ui.label(RichText::new(&p.loss_rate).color(TEXT).size(11.0));
                        ui.label(RichText::new(jitter).color(TEXT).size(11.0));
                        ui.label(
                            RichText::new(human_rate(rate.rx_rate))
                                .color(MUTED)
                                .size(10.5),
                        );
                        ui.label(
                            RichText::new(human_rate(rate.tx_rate))
                                .color(MUTED)
                                .size(10.5),
                        );
                        ui.end_row();
                    }
                });
        });

        ui.add_space(12.0);
        if !self.snap.log_tail.is_empty() {
            card(ui, CARD, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("EasyTier log tail")
                        .color(TEXT)
                        .size(13.0)
                        .strong(),
                );
                for line in &self.snap.log_tail {
                    ui.label(RichText::new(line).color(MUTED).monospace().size(10.0));
                }
            });
        }
    }

    fn settings_view(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.heading(RichText::new("Settings").color(TEXT));
        ui.add_space(12.0);
        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Game").color(TEXT).size(15.0).strong());
            ui.label(RichText::new("Blur.exe location").color(MUTED).size(11.5));
            ui.horizontal(|ui| {
                let path = self
                    .game_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|| "not selected".into());
                ui.add(
                    egui::TextEdit::singleline(&mut path.clone())
                        .desired_width(430.0)
                        .interactive(false),
                );
                if ui.button("Browse…").clicked() {
                    self.pick_game();
                }
                if ui.button("Detect").clicked() {
                    self.detect_game();
                }
            });
            ui.label(RichText::new(&self.game_note).color(MUTED).size(11.0));
        });
        ui.add_space(10.0);

        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Connection").color(TEXT).size(15.0).strong());
            let mut auto = self.settings.auto_connect;
            if ui
                .checkbox(&mut auto, "Connect automatically when Blur Online opens")
                .changed()
            {
                self.settings.auto_connect = auto;
                self.save_settings();
            }
            let mut relay = self.settings.broadcast_relay;
            if ui
                .checkbox(
                    &mut relay,
                    "Relay Blur LAN discovery over the tunnel (recommended)",
                )
                .changed()
            {
                self.settings.broadcast_relay = relay;
                self.save_settings();
                self.engine.send(CommandMsg::Discovery(relay));
                self.toast("Discovery bridge setting updated.", false);
            }
            ui.label(
                RichText::new("The bridge needs the bundled WinDivert driver and administrator rights. It is only active while connected.")
                    .color(MUTED)
                    .size(11.0),
            );
        });
        ui.add_space(10.0);

        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Network")
                    .color(TEXT)
                    .size(15.0)
                    .strong(),
            );
            ui.horizontal(|ui| {
                info_cell(ui, "RELAY", &format!("{}:{}", SERVER_HOST, SERVER_PORT));
                info_cell(ui, "NETWORK", NETWORK_NAME);
                info_cell(ui, "EASYTIER", EASYTIER_VERSION);
                info_cell(ui, "LAUNCHER", env!("CARGO_PKG_VERSION"));
            });
            ui.label(
                RichText::new("The network key is built in, so there is nothing to configure. Anyone with this build can join the same network.")
                    .color(MUTED)
                    .size(11.0),
            );
            if ui.button("Open data folder").clicked() {
                platform::open_path(&self.paths.data_dir);
            }
        });
        ui.add_space(10.0);

        card(ui, CARD, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Cleanup").color(TEXT).size(15.0).strong());
            ui.label(
                RichText::new("Remove only what Blur Online created: firewall rules, extracted runtime, the WinDivert driver we installed, and logs.")
                    .color(MUTED)
                    .size(11.0),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Remove networking components").clicked() {
                    self.confirm_cleanup = true;
                }
                if ui.button("Uninstall Blur Online").clicked() {
                    self.confirm_uninstall = true;
                }
            });
        });
    }

    fn modals(&mut self, ctx: &egui::Context) {
        if self.confirm_cleanup {
            egui::Window::new("Remove networking components?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("This stops the tunnel and removes the extracted runtime and firewall rules. Settings are kept.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Remove").clicked() {
                            self.confirm_cleanup = false;
                            self.do_cleanup();
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_cleanup = false;
                        }
                    });
                });
        }
        if self.confirm_uninstall {
            egui::Window::new("Uninstall Blur Online?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("This removes the runtime, firewall rules, drivers created by this app and your settings. BlurOnline.exe remains on disk for you to delete.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Uninstall").clicked() {
                            self.confirm_uninstall = false;
                            self.do_uninstall();
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_uninstall = false;
                        }
                    });
                });
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(s) = self.engine.poll() {
            self.handle_snapshot(s);
        }
        self.poll_block_check();
        if let Some(at) = self.pending_at {
            if Instant::now().duration_since(at) > Duration::from_secs(120) {
                self.pending = None;
                self.pending_at = None;
                self.toast(
                    "The tunnel did not come up in time, so Blur was not launched.",
                    true,
                );
            }
        }

        let (inner_rect, maximized) = ctx.input(|i| {
            let vp = i.viewport();
            (vp.inner_rect, vp.maximized)
        });
        if let Some(rect) = inner_rect {
            if maximized != Some(true) && rect.width() >= 860.0 && rect.height() >= 600.0 {
                let size = [rect.width(), rect.height()];
                let changed = self
                    .settings
                    .window_size
                    .map(|old| (old[0] - size[0]).abs() > 4.0 || (old[1] - size[1]).abs() > 4.0)
                    .unwrap_or(true);
                if changed {
                    self.settings.window_size = Some(size);
                    if self.last_size_save.elapsed() > Duration::from_secs(2) {
                        self.last_size_save = Instant::now();
                        self.save_settings();
                    }
                }
            }
        }

        if !self.auto_attempted && self.settings.auto_connect && self.runtime_ok {
            self.auto_attempted = true;
            self.connect();
        }

        // Not while a game has focus, even if this page was left open.
        self.engine
            .watch_details(self.view == View::Diagnostics && ctx.input(|i| i.focused));

        self.top_bar(ctx);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(22, 18)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.view {
                        View::Play => self.play_view(ui),
                        View::Players => self.players_view(ui),
                        View::Diagnostics => self.diagnostics_view(ui),
                        View::Settings => self.settings_view(ui),
                    });
            });

        if let Some(t) = &self.toast {
            if Instant::now() < t.until {
                egui::Area::new(egui::Id::new("toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -18.0])
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(if t.error {
                                Color32::from_rgb(70, 24, 28)
                            } else {
                                CARD_ALT
                            })
                            .corner_radius(10)
                            .inner_margin(egui::Margin::symmetric(16, 10))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(&t.text)
                                        .color(if t.error { RED } else { TEXT })
                                        .size(12.5),
                                );
                            });
                    });
                ctx.request_repaint_after(Duration::from_millis(200));
            } else {
                self.toast = None;
            }
        }

        self.modals(ctx);
        self.voice.overlay(ctx);
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.; 4]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_settings();
        self.engine.shutdown();
    }
}

fn style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = CARD;
    style.visuals.window_stroke = egui::Stroke::new(1.0_f32, BORDER);
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.widgets.noninteractive.bg_fill = CARD;
    style.visuals.widgets.inactive.bg_fill = CARD_ALT;
    style.visuals.widgets.inactive.weak_bg_fill = CARD_ALT;
    style.visuals.widgets.hovered.bg_fill = BORDER;
    style.visuals.widgets.active.bg_fill = BLUE;
    style.visuals.selection.bg_fill = BLUE;
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(24.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::new(13.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::new(13.5, egui::FontFamily::Proportional),
    );
    ctx.set_style(style);
}

fn card<R>(ui: &mut egui::Ui, fill: Color32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::NONE
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .corner_radius(12)
        .inner_margin(egui::Margin::same(16))
        .show(ui, add)
        .inner
}

fn status_pill(ui: &mut egui::Ui, snap: &Snapshot) {
    let (label, color) = status_text(snap);
    egui::Frame::NONE
        .fill(CARD)
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .corner_radius(20)
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("●").color(color).size(12.0));
                ui.label(RichText::new(label).color(color).size(11.5).strong());
            });
        });
}

fn status_text(snap: &Snapshot) -> (&'static str, Color32) {
    match &snap.status {
        EngineStatus::Connected => ("Online", GREEN),
        EngineStatus::Starting => ("Connecting", AMBER),
        EngineStatus::Reconnecting { .. } => ("Reconnecting", AMBER),
        EngineStatus::Failed(_) => ("Needs attention", RED),
        EngineStatus::Idle => ("Offline", MUTED),
    }
}

fn stat_chip(ui: &mut egui::Ui, label: &str, value: &str, good: bool) {
    egui::Frame::NONE
        .fill(CARD_ALT)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(label).color(MUTED).size(9.0).strong());
                ui.label(
                    RichText::new(value)
                        .color(if good { TEXT } else { MUTED })
                        .size(12.5)
                        .monospace(),
                );
            });
        });
}

fn metric(ui: &mut egui::Ui, label: &str, value: &str, unit: &str) {
    ui.vertical(|ui| {
        ui.label(RichText::new(label).color(MUTED).size(9.0).strong());
        let text = if unit.is_empty() {
            value.to_string()
        } else {
            format!("{value} {unit}")
        };
        ui.label(RichText::new(text).color(TEXT).size(12.0));
    });
    ui.add_space(12.0);
}

fn info_cell(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.label(RichText::new(label).color(MUTED).size(9.0).strong());
        ui.label(RichText::new(value).color(TEXT).size(11.5).monospace());
    });
    ui.add_space(18.0);
}

fn role_badge(ui: &mut egui::Ui, role: Role) {
    let (text, color) = match role {
        Role::Direct => ("DIRECT".to_string(), GREEN),
        Role::Relay => ("RELAYED".to_string(), AMBER),
        Role::Server => ("SERVER".to_string(), BLUE),
        Role::Local => ("THIS PC".to_string(), MUTED),
        Role::Other => ("PEER".to_string(), MUTED),
    };
    egui::Frame::NONE
        .fill(CARD_ALT)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color).size(9.5).strong());
        });
}

fn big_button(ui: &mut egui::Ui, title: &str, subtitle: &str, color: Color32) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 58.0), egui::Sense::click());
    let hover = resp.hovered();
    let fill = if color == CARD_ALT {
        if hover {
            BORDER
        } else {
            CARD_ALT
        }
    } else if hover {
        color.linear_multiply(1.12)
    } else {
        color
    };
    ui.painter().rect_filled(rect, 10.0, fill);
    let text_color = if color == CARD_ALT {
        TEXT
    } else {
        Color32::WHITE
    };
    ui.painter().text(
        rect.left_center() + egui::vec2(16.0, -8.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(15.0),
        text_color,
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(16.0, 10.0),
        egui::Align2::LEFT_CENTER,
        subtitle,
        egui::FontId::proportional(10.5),
        text_color.gamma_multiply(0.8),
    );
    resp.clicked()
}
