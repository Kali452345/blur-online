use crate::{State, Voice};
use blur_online_core::voice::{room_code, Quality};
use egui::{self, Color32, RichText, ViewportBuilder, ViewportId};
use std::time::Duration;

const GREEN: Color32 = Color32::from_rgb(84, 226, 157);
const GRAY: Color32 = Color32::from_rgb(166, 181, 199);
const AMBER: Color32 = Color32::from_rgb(255, 198, 104);

fn quality_label(ui: &mut egui::Ui, q: Quality, name: &str) {
    let ms = |v: Option<f64>| v.map_or_else(|| "—".to_string(), |x| format!("{x:.0}"));
    let loss = q
        .loss_percent
        .map_or_else(|| "—".to_string(), |x| format!("{x:.0}%"));
    let text = if q.delayed {
        "Voice link unstable · waiting for reply".to_string()
    } else {
        format!(
            "Ping {:.0} ms   Jitter {} ms   Loss {loss}",
            q.ping_ms,
            ms(q.jitter_ms)
        )
    };
    let warn = q.delayed
        || q.ping_ms >= 180.
        || q.jitter_ms.is_some_and(|x| x >= 30.)
        || q.loss_percent.is_some_and(|x| x >= 5.);
    ui.label(RichText::new(text).size(11.).color(if warn {AMBER} else {GRAY}))
        .on_hover_text(format!("{name}\nVoice round-trip time, variation between replies and missed probes over 15 seconds. A dash means more samples are needed."));
}

// Draw levels directly so status does not depend on Unicode font coverage.
fn activity(ui: &mut egui::Ui, active: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14., 16.), egui::Sense::hover());
    let color = if active { GREEN } else { GRAY };
    for (i, height) in [7., 14., 9.].into_iter().enumerate() {
        let center = rect.center() + egui::vec2((i as f32 - 1.) * 4., 0.);
        let size = egui::vec2(2.5, if active { height } else { 3. });
        ui.painter()
            .rect_filled(egui::Rect::from_center_size(center, size), 1.0, color);
    }
}

/// Random enough that strangers do not land in a room by chance. Leaves out
/// characters that are easily confused when read aloud.
fn new_code() -> Option<String> {
    const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let mut bits = getrandom::u64().ok()?;
    let mut code = String::new();
    for i in 0..8 {
        if i == 4 {
            code.push('-');
        }
        code.push(LETTERS[(bits % LETTERS.len() as u64) as usize] as char);
        bits /= LETTERS.len() as u64;
    }
    Some(code)
}

fn mic_button(ui: &mut egui::Ui, s: &mut State) {
    if ui.button(if s.mic { "Mute" } else { "Unmute" }).clicked() {
        s.mic = !s.mic;
        s.warning.clear();
    }
}

impl Voice {
    pub fn panel(&self, ui: &mut egui::Ui) {
        let Ok(mut guard) = self.link.0.lock() else {
            return;
        };
        let s = &mut *guard;
        if self.worker.as_ref().is_none_or(|w| w.is_finished()) {
            ui.colored_label(AMBER, "Voice worker unavailable. Restart the app.");
            return;
        }
        let ready = s.available();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Voice chat").size(15.).strong());
            if s.joined {
                if s.report.running && ready {
                    ui.colored_label(GREEN, format!("{} in voice", s.report.members.len() + 1));
                    mic_button(ui, s);
                } else {
                    ui.colored_label(
                        AMBER,
                        if ready {
                            "Opening audio"
                        } else {
                            "Waiting for the tunnel · muted"
                        },
                    );
                }
                if ui.button("Leave").clicked() {
                    s.leave();
                }
                ui.colored_label(GRAY, format!("Room {}", s.room.trim()));
                if ui.small_button("Copy code").clicked() {
                    ui.ctx().copy_text(s.room.trim().to_string());
                }
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut s.room)
                        .hint_text("Room code")
                        .char_limit(32)
                        .desired_width(110.),
                );
                let valid = room_code(&s.room).is_some();
                let join = ui
                    .add_enabled(ready && valid, egui::Button::new("Join voice"))
                    .on_disabled_hover_text("Enter a room code of at least 4 letters or digits.");
                let create = ui.add_enabled(ready, egui::Button::new("New room"));
                if create.clicked() {
                    match new_code() {
                        Some(code) => s.room = code,
                        None => s.warning = "Cannot create a room code. Type one instead.".into(),
                    }
                }
                if join.clicked() || (create.clicked() && room_code(&s.room).is_some()) {
                    s.joined = true;
                    s.mic = false;
                    s.warning.clear();
                }
                ui.colored_label(
                    GRAY,
                    if ready {
                        "Share the code with friends · join muted"
                    } else {
                        "Waiting for confirmed tunnel addresses"
                    },
                );
            }
        });
        if !s.warning.is_empty() {
            ui.colored_label(AMBER, &s.warning);
        }
        if !s.joined {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut s.overlay, "Always on top");
            let can_ptt = cfg!(windows)
                || (std::env::var_os("DISPLAY").is_some()
                    && std::env::var_os("WAYLAND_DISPLAY").is_none());
            if can_ptt {
                if ui.checkbox(&mut s.ptt, "Hold F8 to talk").changed() {
                    s.mic = false;
                }
            }
            ui.colored_label(
                if s.mic { GREEN } else { GRAY },
                if !s.mic {
                    "Mic muted"
                } else if s.ptt {
                    "Push to talk"
                } else {
                    "Voice activation"
                },
            );
            if s.mic {
                ui.add(
                    egui::ProgressBar::new((s.report.level * 9.).min(1.))
                        .desired_width(68.)
                        .desired_height(6.),
                );
            }
        });
        if s.report.old_client {
            ui.colored_label(
                AMBER,
                "Older voice client detected. Update both players to talk.",
            );
        } else if s.report.running && s.report.members.is_empty() {
            ui.colored_label(GRAY, "Waiting for friends to join with this code");
        }
        if s.report.full {
            ui.colored_label(AMBER, "Room is full. Up to 16 people fit in one room.");
        }
        for m in &s.report.members {
            ui.push_id(m.ip, |ui| {
                ui.horizontal_wrapped(|ui| {
                    activity(ui, m.speaking);
                    ui.colored_label(
                        if m.speaking { GREEN } else { GRAY },
                        RichText::new(&m.player.name).strong(),
                    )
                    .on_hover_text(m.ip.to_string());
                    ui.small(if m.muted {
                        "Muted"
                    } else if m.speaking {
                        "Speaking"
                    } else {
                        "Listening"
                    });
                    let gain = s.volumes.entry(m.player.id.clone()).or_insert(1.);
                    if ui
                        .small_button(if *gain == 0. { "Restore" } else { "Silence" })
                        .clicked()
                    {
                        *gain = if *gain == 0. { 1. } else { 0. };
                    }
                    ui.add(egui::Slider::new(gain, 0.0..=1.5).show_value(false));
                    ui.small(format!("{:.0}%", *gain * 100.));
                });
                quality_label(ui, m.quality, &m.player.name);
            });
        }
        if s.report.errors > 0 {
            ui.colored_label(
                AMBER,
                format!("{} voice packets could not be sent", s.report.errors),
            );
        }
        ui.ctx().request_repaint_after(Duration::from_millis(120));
    }

    pub fn overlay(&self, ctx: &egui::Context) {
        if !self.link.0.lock().is_ok_and(|s| s.overlay && s.joined) {
            return;
        }
        let link = self.link.clone();
        let x = ctx.input(|i| {
            i.viewport()
                .monitor_size
                .map_or(16., |m| (m.x - 262.).max(0.))
        });
        ctx.show_viewport_deferred(
            ViewportId::from_hash_of("blur-speakers"),
            ViewportBuilder::default()
                .with_title("Blur Online · Voice")
                .with_inner_size([242., 114.])
                .with_position([x, 24.])
                .with_decorations(false)
                .with_resizable(false)
                .with_transparent(true)
                .with_active(false)
                .with_taskbar(false)
                .with_always_on_top(),
            move |ctx, _| {
                let Ok(mut s) = link.0.lock() else { return };
                if ctx.input(|i| i.viewport().close_requested()) {
                    s.overlay = false;
                    ctx.request_repaint_of(ViewportId::ROOT);
                    return;
                }
                let frame = egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(12, 20, 33, 222))
                    .corner_radius(10)
                    .inner_margin(10);
                egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
                    ui.visuals_mut().override_text_color = Some(Color32::WHITE);
                    ui.horizontal(|ui| {
                        let count = s.report.members.len() + 1;
                        let title = if s.report.running {
                            format!("Voice  ·  {count}")
                        } else {
                            "Waiting".into()
                        };
                        let drag = ui.add_sized(
                            [95., 23.],
                            egui::Label::new(RichText::new(title).strong())
                                .sense(egui::Sense::drag()),
                        );
                        if drag.on_hover_text("Drag to move").drag_started() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        if s.report.running {
                            mic_button(ui, &mut s);
                        }
                        if ui.small_button("×").on_hover_text("Hide panel").clicked() {
                            s.overlay = false;
                            ctx.request_repaint_of(ViewportId::ROOT);
                        }
                    });
                    let local = if !s.mic {
                        "You · muted"
                    } else if s.report.talking {
                        "You · speaking"
                    } else if s.ptt {
                        "You · hold F8"
                    } else {
                        "You · mic on"
                    };
                    ui.colored_label(
                        if s.mic && s.report.talking {
                            GREEN
                        } else {
                            GRAY
                        },
                        local,
                    );
                    // Show one real connection at a time. The full panel
                    // names each player and exposes their individual readings.
                    if let Some(m) = s.report.members.iter().max_by_key(|m| {
                        let q = m.quality;
                        (
                            q.delayed,
                            q.loss_percent.unwrap_or(0.) as u32,
                            q.ping_ms as u32,
                        )
                    }) {
                        quality_label(ui, m.quality, &m.player.name);
                    }
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        if !s.report.members.iter().any(|m| m.speaking) {
                            ui.small(if s.report.members.is_empty() {
                                "Waiting for friends"
                            } else {
                                "No one speaking"
                            });
                        }
                        for m in s.report.members.iter().filter(|m| m.speaking) {
                            let quiet = s.volumes.get(&m.player.id) == Some(&0.);
                            ui.horizontal(|ui| {
                                activity(ui, !quiet);
                                let name = format!(
                                    "{}{}",
                                    m.player.name,
                                    if quiet { " · silenced" } else { "" }
                                );
                                let label = RichText::new(name).strong().color(if quiet {
                                    GRAY
                                } else {
                                    GREEN
                                });
                                ui.add(egui::Label::new(label).truncate());
                            });
                        }
                    });
                });
                let speakers = s
                    .report
                    .members
                    .iter()
                    .filter(|m| m.speaking)
                    .count()
                    .clamp(1, 5);
                let height = if s.report.members.is_empty() {
                    94.
                } else {
                    114. + 20. * (speakers - 1) as f32
                };
                if ctx.input(|i| {
                    i.viewport()
                        .inner_rect
                        .is_some_and(|r| (r.height() - height).abs() > 1.)
                }) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                        242., height,
                    )));
                }
                ctx.request_repaint_after(Duration::from_millis(90));
            },
        );
    }
}
