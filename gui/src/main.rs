#![cfg_attr(windows, windows_subsystem = "windows")]

mod engine;

use eframe::egui::{
    self, Align, Button, CentralPanel, Color32, Id, Layout, Modal, Panel, ProgressBar, RichText, ScrollArea, Sense, Ui,
};
use engine::{Item, Level, Message, Outcome, Status};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::mpsc::{channel, Receiver, Sender},
};

#[derive(PartialEq)]
enum Phase {
    Idle,
    Scanning,
    Cleaning,
}

struct App {
    phase: Phase,
    french: bool,
    status: Status,
    folder: Option<PathBuf>,
    items: Option<Vec<Item>>,
    unreadable: u64,
    docker: Option<String>,
    selection: HashSet<String>,
    clean_docker: bool,
    confirming: bool,
    outcomes: Vec<Outcome>,
    show_results: bool,
    error: Option<String>,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
}

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("valid icon");
    let viewport = egui::ViewportBuilder::default()
        .with_title("DevLighten")
        .with_app_id("devlighten")
        .with_inner_size([920.0, 640.0])
        .with_min_inner_size([720.0, 440.0])
        .with_icon(icon);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("devlighten", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

fn human(bytes: u64, french: bool) -> String {
    let b = bytes as f64;
    let (value, digits, unit) = match bytes {
        0..=1_048_575 => (b / 1024.0, 0, "K"),
        1_048_576..=1_073_741_823 => (b / 1_048_576.0, 0, "M"),
        _ => (b / 1_073_741_824.0, 1, "G"),
    };
    format!("{value:.digits$} {unit}{}", if french { "o" } else { "B" })
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let (sender, receiver) = channel();
        let app = Self {
            phase: Phase::Idle,
            french: sys_locale::get_locale().is_some_and(|l| l.starts_with("fr")),
            status: Status::default(),
            folder: None,
            items: None,
            unreadable: 0,
            docker: None,
            selection: HashSet::new(),
            clean_docker: false,
            confirming: false,
            outcomes: vec![],
            show_results: false,
            error: None,
            sender,
            receiver,
        };
        app.work(ctx, |send| send(engine::status()));
        app
    }

    fn t(&self, en: &'static str, fr: &'static str) -> &'static str {
        if self.french {
            fr
        } else {
            en
        }
    }

    fn size(&self, bytes: u64) -> String {
        human(bytes, self.french)
    }

    fn work(&self, ctx: &egui::Context, job: impl FnOnce(&dyn Fn(Message)) + Send + 'static) {
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        std::thread::spawn(move || {
            job(&|m| {
                let _ = sender.send(m);
                ctx.request_repaint();
            })
        });
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Status(s) => {
                    // The configuration file may ask for French; only read at the first start.
                    if self.status.total == 0 {
                        self.french |= s.french;
                    }
                    self.status = s;
                }
                Message::Report(r) => {
                    self.phase = Phase::Idle;
                    self.unreadable = r.unreadable;
                    self.selection =
                        r.items.iter().filter(|i| i.level == Level::Safe).map(|i| i.path.clone()).collect();
                    let cache = r.docker.into_iter().find(|d| d.kind == "Build Cache");
                    self.docker = cache.map(|d| d.reclaimable).filter(|r| !r.starts_with("0B"));
                    self.clean_docker = false;
                    self.items = Some(r.items);
                    self.work(ctx, |send| send(engine::status()));
                }
                Message::Outcome(o) => {
                    if o.status == "removed" {
                        if o.path == "Docker" {
                            self.docker = None;
                        }
                        self.selection.remove(&o.path);
                        self.items.iter_mut().for_each(|items| items.retain(|i| i.path != o.path));
                    }
                    self.outcomes.push(o);
                }
                Message::Cleaned => {
                    self.phase = Phase::Idle;
                    self.clean_docker = false;
                    self.show_results = true;
                    self.work(ctx, |send| send(engine::status()));
                }
                Message::Failed(e) => {
                    self.phase = Phase::Idle;
                    self.error = Some(e);
                }
            }
        }
    }

    fn selected(&self) -> Vec<&Item> {
        let items = self.items.iter().flatten();
        items.filter(|i| i.level != Level::Blocked && self.selection.contains(&i.path)).collect()
    }

    fn count(&self) -> usize {
        self.selected().len() + usize::from(self.clean_docker)
    }

    fn scan(&mut self, ctx: &egui::Context) {
        self.phase = Phase::Scanning;
        let (folder, french) = (self.folder.clone(), self.french);
        self.work(ctx, move |send| send(engine::scan(folder, french)));
    }

    fn clean(&mut self, ctx: &egui::Context) {
        self.phase = Phase::Cleaning;
        self.outcomes.clear();
        let paths: Vec<String> = self.selected().iter().map(|i| i.path.clone()).collect();
        let (docker, french) = (self.clean_docker, self.french);
        self.work(ctx, move |send| engine::clean(&paths, docker, french, send));
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if self.status.total > 0 {
                let used = 1.0 - self.status.free as f32 / self.status.total as f32;
                let (free, total) = (self.size(self.status.free), self.size(self.status.total));
                ui.vertical(|ui| {
                    let text = if self.french {
                        format!("{free} libres sur {total}")
                    } else {
                        format!("{free} free of {total}")
                    };
                    ui.strong(text);
                    let bar = ProgressBar::new(used).desired_width(280.0).desired_height(8.0);
                    ui.add(if used > 0.9 { bar.fill(Color32::from_rgb(200, 60, 50)) } else { bar });
                });
            }
            let idle = self.phase == Phase::Idle;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(idle, Button::new(self.t("Analyse", "Analyser"))).clicked() {
                    self.scan(ui.ctx());
                }
                let name = self.folder.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned());
                let name = name.unwrap_or_else(|| self.t("Home folder", "Dossier personnel").into());
                ui.add_enabled_ui(idle, |ui| {
                    ui.menu_button(name, |ui| {
                        if ui.button(self.t("Whole home folder", "Tout le dossier personnel")).clicked() {
                            self.folder = None;
                            ui.close();
                        }
                        if ui.button(self.t("Choose a folder…", "Choisir un dossier…")).clicked() {
                            ui.close();
                            if let Some(f) = rfd::FileDialog::new().pick_folder() {
                                self.folder = Some(f);
                            }
                        }
                    });
                    if ui.button(if self.french { "English" } else { "Français" }).clicked() {
                        self.french = !self.french;
                    }
                });
            });
        });
        ui.add_space(8.0);
    }

    fn footer(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if self.phase == Phase::Cleaning {
                ui.spinner();
                ui.label(self.t("Cleaning…", "Nettoyage…"));
            } else if self.items.is_some() {
                let bytes = self.selected().iter().map(|i| i.bytes).sum();
                ui.label(format!("{} {}", self.count(), self.t("selected", "sélectionné(s)")));
                ui.strong(self.size(bytes));
                if self.clean_docker {
                    ui.strong("+ Docker");
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ready = self.phase == Phase::Idle && self.count() > 0;
                if ui.add_enabled(ready, Button::new(self.t("Delete…", "Supprimer…"))).clicked() {
                    self.confirming = true;
                }
            });
        });
        ui.add_space(8.0);
    }

    fn welcome(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.3);
            if self.phase == Phase::Scanning {
                ui.add(egui::Spinner::new().size(32.0));
                ui.heading(self.t("Analysing your projects…", "Analyse de tes projets…"));
            } else {
                ui.heading(self.t("Find what your projects waste", "Trouve ce que tes projets gaspillent"));
                ui.label(self.t("The analysis deletes nothing.", "L'analyse ne supprime rien."));
                ui.add_space(8.0);
                if ui.button(RichText::new(self.t("Analyse", "Analyser")).size(16.0)).clicked() {
                    self.scan(ui.ctx());
                }
            }
        });
    }

    fn list(&mut self, ui: &mut Ui) {
        let items = self.items.clone().unwrap_or_default();
        ui.add_enabled_ui(self.phase == Phase::Idle, |ui| {
            let safe = self.t("Safe: rebuilt automatically", "Sans risque : se recrée tout seul");
            self.group(ui, &items, Level::Safe, safe, Color32::from_rgb(60, 160, 80));
            if let Some(size) = self.docker.clone() {
                ui.add_space(12.0);
                ui.strong("Docker");
                ui.separator();
                let label = self.t("Docker build cache", "Cache de build Docker");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.clean_docker, label);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(size));
                });
                ui.weak(self.t(
                    "Images, containers and databases are not touched",
                    "Les images, conteneurs et bases ne sont pas touchés",
                ));
            }
            let confirm =
                self.t("To confirm: must be reinstalled or checked", "À confirmer : à réinstaller ou à vérifier");
            self.group(ui, &items, Level::Confirm, confirm, Color32::from_rgb(210, 130, 30));
            let blocked = self.t("Blocked: DevLighten will not touch it", "Bloqué : DevLighten n'y touchera pas");
            self.group(ui, &items, Level::Blocked, blocked, Color32::from_rgb(200, 60, 50));
        });
        if items.is_empty() && self.docker.is_none() {
            ui.label(self.t("Nothing to clean.", "Rien à nettoyer."));
        }
        if self.unreadable > 0 {
            ui.add_space(12.0);
            let text = self.t(
                "folder(s) could not be read: totals may be too low.",
                "dossier(s) illisible(s) : totaux peut-être sous-estimés.",
            );
            ui.weak(format!("{} {text}", self.unreadable));
        }
    }

    fn group(&mut self, ui: &mut Ui, items: &[Item], level: Level, title: &str, color: Color32) {
        let group: Vec<&Item> = items.iter().filter(|i| i.level == level).collect();
        if group.is_empty() {
            return;
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, color);
            ui.strong(title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.strong(self.size(group.iter().map(|i| i.bytes).sum()));
                if level != Level::Blocked {
                    let all = group.iter().all(|i| self.selection.contains(&i.path));
                    if ui.link(if all { self.t("None", "Aucun") } else { self.t("All", "Tous") }).clicked() {
                        for i in &group {
                            if all {
                                self.selection.remove(&i.path);
                            } else {
                                self.selection.insert(i.path.clone());
                            }
                        }
                    }
                }
            });
        });
        ui.separator();
        for i in group {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.monospace(format!("{:>8}", self.size(i.bytes)));
                    ui.weak(&i.tech);
                    // What is left of the line belongs to the path, shortened if needed.
                    ui.with_layout(Layout::left_to_right(Align::Center).with_main_wrap(false), |ui| {
                        if level != Level::Blocked {
                            let mut on = self.selection.contains(&i.path);
                            if ui.checkbox(&mut on, "").changed() {
                                if on {
                                    self.selection.insert(i.path.clone());
                                } else {
                                    self.selection.remove(&i.path);
                                }
                            }
                        }
                        ui.add(egui::Label::new(&i.path).truncate()).on_hover_text(&i.path);
                    });
                });
            });
            let mut details = i.notes.clone();
            if i.rebuild != "auto" {
                details.push(format!("{} {}", self.t("to restore:", "pour recréer :"), i.rebuild));
            }
            if let Some(d) = i.inactive_days.filter(|d| *d > 0) {
                details.push(if self.french {
                    format!("inactif depuis {d} j")
                } else {
                    format!("untouched for {d} d")
                });
            }
            if !details.is_empty() {
                ui.label(RichText::new(details.join(" · ")).size(11.5));
            }
            ui.add_space(4.0);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.confirming {
            let closed = Modal::new(Id::unique("confirm")).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.heading(if self.french {
                    format!("Supprimer définitivement {} élément(s) ?", self.count())
                } else {
                    format!("Permanently delete {} item(s)?", self.count())
                });
                ui.label(self.t(
                    "There is no Trash. You will have to rebuild or reinstall them when you need them again.",
                    "Il n'y a pas de Corbeille. Il faudra les recréer ou les réinstaller quand tu en auras besoin.",
                ));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(self.t("Cancel", "Annuler")).clicked() {
                        self.confirming = false;
                    }
                    let delete = RichText::new(self.t("Delete", "Supprimer")).color(Color32::WHITE);
                    if ui.add(Button::new(delete).fill(Color32::from_rgb(180, 50, 40))).clicked() {
                        self.confirming = false;
                        self.clean(ui.ctx());
                    }
                });
            });
            if closed.should_close() {
                self.confirming = false;
            }
        }
        if self.show_results {
            let closed = Modal::new(Id::unique("results")).show(ctx, |ui| {
                ui.set_width(560.0);
                let removed = self.size(self.outcomes.iter().map(|o| o.bytes).sum());
                ui.heading(format!("{removed} {}", self.t("deleted", "supprimés")));
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for o in &self.outcomes {
                        let (color, label) = match o.status.as_str() {
                            "removed" => (Color32::from_rgb(60, 160, 80), self.t("deleted", "supprimé")),
                            "skipped" => (Color32::from_rgb(210, 130, 30), self.t("skipped", "ignoré")),
                            _ => (Color32::from_rgb(200, 60, 50), self.t("incomplete", "incomplet")),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(color, label);
                            ui.label(&o.path);
                            if !o.detail.is_empty() {
                                ui.weak(&o.detail);
                            }
                        });
                    }
                });
                if ui.button("OK").clicked() {
                    self.show_results = false;
                }
            });
            if closed.should_close() {
                self.show_results = false;
            }
        }
        if let Some(e) = self.error.clone() {
            let closed = Modal::new(Id::unique("error")).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.heading(self.t("Something went wrong", "Un problème est survenu"));
                ui.label(e);
                if ui.button("OK").clicked() {
                    self.error = None;
                }
            });
            if closed.should_close() {
                self.error = None;
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        // A deletion must not be cut in the middle.
        if self.phase == Phase::Cleaning && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        Panel::top("header").show(ui, |ui| self.header(ui));
        Panel::bottom("footer").show(ui, |ui| self.footer(ui));
        CentralPanel::default().show(ui, |ui| {
            if self.items.is_none() || self.phase == Phase::Scanning {
                self.welcome(ui);
            } else {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.list(ui));
            }
        });
        self.dialogs(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_command_line_writes() {
        let text = r#"{"items":[{"path":"/a","tech":"Rust","level":"safe","bytes":1,"protected_bytes":0,
            "protected_files":[],"inactive_days":null,"rebuild":"x","notes":[]}],"hidden":{"count":0,"bytes":0},
            "unreadable":0,"docker":[{"kind":"Build Cache","size":"1GB","reclaimable":"1GB"}]}"#;
        let report: engine::Report = serde_json::from_str(text).unwrap();
        assert_eq!(report.items[0].level, Level::Safe);
    }

    #[test]
    fn sizes() {
        assert_eq!(human(5 << 30, true), "5.0 Go");
        assert_eq!(human(70 << 20, false), "70 MB");
    }
}
