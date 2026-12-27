#[cfg(target_os = "linux")]
mod linux {
    use blur_online_core::{protocol::parse_peers, voice::Route};
    use blur_voice::Voice;
    use std::{process::Command, thread, time::Duration};

    fn route() -> Option<Route> {
        let runtime = std::env::var_os("BLUR_ONLINE_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "/opt/blur-online/runtime/2.6.4".into());
        let rpc = std::env::var("BLUR_ONLINE_RPC").unwrap_or_else(|_| "127.0.0.1:15889".into());
        let output = Command::new("timeout")
            .args(["-k", "1s", "2s"])
            .arg(runtime.join("easytier-cli"))
            .args(["-p", &rpc, "-o", "json", "peer"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let peers = parse_peers(std::str::from_utf8(&output.stdout).ok()?).ok()?;
        Route::from_peers("10.77.50.254", &peers, "blur-relay")
    }

    struct Window(Voice);
    impl eframe::App for Window {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            use egui::{Color32, Frame, RichText};
            let backdrop = Frame::NONE
                .fill(Color32::from_rgb(9, 13, 20))
                .inner_margin(18);
            egui::CentralPanel::default().frame(backdrop).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Blur").strong().size(22.).color(Color32::WHITE));
                    ui.label(RichText::new("Online").strong().size(22.).color(Color32::from_rgb(255,135,65)));
                });
                ui.add_space(12.);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let card=Frame::NONE.fill(Color32::from_rgb(20,27,40)).corner_radius(10).inner_margin(14);
                    card.show(ui,|ui|{
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y=10.;
                        self.0.panel(ui);
                    });
                    ui.add_space(14.);
                    ui.label(RichText::new("Everyone in this network room can hear you when you unmute. Use a headset to avoid echo.").size(12.).color(Color32::from_rgb(150,166,189)));
                });
            });
            self.0.overlay(ctx);
            ctx.request_repaint_after(Duration::from_millis(400));
        }
        fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
            [0.; 4]
        }
    }
    pub fn launch() -> eframe::Result {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("Blur Online voice")
                .with_transparent(true)
                .with_inner_size([480., 285.])
                .with_min_inner_size([360., 220.]),
            ..Default::default()
        };
        eframe::run_native(
            "Blur Online voice",
            options,
            Box::new(|cc| {
                cc.egui_ctx.set_visuals(egui::Visuals::dark());
                let voice = Voice::new(true);
                let link = voice.link();
                thread::Builder::new()
                    .name("voice-peers".into())
                    .spawn(move || {
                        let mut missing = 0;
                        let mut last_interface = None;
                        loop {
                            // Also notice a stop/start that completed between two polls.
                            let interface =
                                std::fs::read_to_string("/sys/class/net/easytier0/ifindex").ok();
                            if last_interface.is_some() && last_interface != interface {
                                link.leave();
                            }
                            last_interface = interface;
                            let unit = std::env::var("BLUR_ONLINE_UNIT")
                                .unwrap_or_else(|_| "blur-online.service".into());
                            let active = Command::new("timeout")
                                .args(["2s", "systemctl", "is-active", "--quiet", &unit])
                                .status()
                                .is_ok_and(|s| s.success());
                            if !active {
                                link.leave();
                            }
                            let current = if active { route() } else { None };
                            // Do not silently rejoin a later session. A brief status
                            // failure may recover with the microphone muted.
                            if current.is_none() {
                                missing += 1;
                            } else {
                                missing = 0;
                            }
                            if missing >= 3 {
                                link.leave();
                            }
                            link.update(current);
                            thread::sleep(Duration::from_secs(2));
                        }
                    })?;
                Ok(Box::new(Window(voice)))
            }),
        )
    }
}
#[cfg(target_os = "linux")]
fn main() -> eframe::Result {
    linux::launch()
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("On Windows use the Play tab in Blur Online.")
}
