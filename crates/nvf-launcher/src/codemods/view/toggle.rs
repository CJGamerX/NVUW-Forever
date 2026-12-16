//! Turning installed code mods on and off (#8187): the buttons' prompts and writes.

use super::store::permission_list;
use super::*;
use crate::codemods::needs::{self, Blocked, TurnOn};

/// The prompt over the page.
pub(super) enum Prompt {
    On(TurnOn),
    Blocked(String, Blocked),
    /// Turning a mod off takes these, which need it, with it.
    Off(String, Vec<String>),
}

/// The line while the game runs.
pub(super) const RUNNING: &str =
    "The game is running, so code mods can't be changed until it closes.";
pub(super) const RUNNING_DEVELOPER: &str = "The game is running: press your refresh key, or \"Refresh code mods\" (F8), in the game to apply changes made here.";

/// The game's data folder, for the mods installed in it.
fn data(ini: &str) -> Option<std::path::PathBuf> {
    install::game_install(ini).map(|game| game.data)
}

/// Run `change` unless the game has started meanwhile and developer mode is off.
pub(super) fn unless_running(running: &AtomicBool, developer: bool) -> Result<(), String> {
    if running.load(Ordering::Relaxed) && !developer {
        Err(RUNNING.into())
    } else {
        Ok(())
    }
}

impl Browser {
    /// Told by the launcher: whether a game or benchmark it started runs.
    pub(crate) fn set_running(&self, running: bool) {
        self.running.store(running, Ordering::Relaxed);
    }

    /// Whether NVForever.ini was written since the last call.
    pub(crate) fn take_ini_changed(&mut self) -> bool {
        std::mem::take(&mut self.ini_changed)
    }

    pub(super) fn game_running(&self) -> bool {
        self.aid_running || self.running.load(Ordering::Relaxed)
    }

    /// Whether the mods can be changed now.
    pub(super) fn can_change(&self) -> bool {
        self.operation.is_none() && (!self.game_running() || self.developer.mode)
    }

    /// Act on a card's or the details' on/off button, or on a prompt asked for by the aid.
    pub(super) fn switch_asked(&mut self, home: &EngineHome, ini: &str) {
        let Some((id, on)) = self.asked.take() else {
            return;
        };
        let Some(local) = &self.local else { return };
        self.note = None;
        if on {
            match local.plan_on(&id) {
                Ok(plan) if plan.needs_prompt() => self.prompt = Some(Prompt::On(plan)),
                Ok(plan) => self.turn_on(home, ini, &plan),
                Err(blocked) => self.prompt = Some(Prompt::Blocked(id, blocked)),
            }
        } else {
            let dependents = local.dependents(&id);
            if dependents.is_empty() {
                self.turn_off(home, ini, &id, &dependents);
            } else {
                self.prompt = Some(Prompt::Off(id, dependents));
            }
        }
    }

    pub(super) fn turn_on(&mut self, home: &EngineHome, ini: &str, plan: &TurnOn) {
        let result = unless_running(&self.running, self.developer.mode)
            .and_then(|()| needs::turn_on(home, data(ini).as_deref(), plan));
        self.ini_changed |= result.is_ok() && plan.all_off;
        if result.is_ok() && self.review.as_deref() == Some(plan.id.as_str()) {
            self.review = None;
        }
        self.switched(result);
    }

    fn turn_off(&mut self, home: &EngineHome, ini: &str, id: &str, dependents: &[String]) {
        let result = unless_running(&self.running, self.developer.mode)
            .and_then(|()| needs::turn_off(home, data(ini).as_deref(), id, dependents));
        self.switched(result);
    }

    /// Read the mods again after a write, and say why it failed.
    fn switched(&mut self, result: Result<(), String>) {
        self.local = None;
        if let Err(error) = result {
            self.note = Some((error, true));
        }
    }

    /// The source and ID of a listed mod.
    fn listing(&self, id: &str) -> Option<(Repo, String)> {
        self.catalogs
            .iter()
            .find(|(_, c)| c.as_ref().is_ok_and(|c| c.mods.iter().any(|e| e.id == id)))
            .map(|(repo, _)| (repo.clone(), id.to_owned()))
    }

    pub(super) fn switch_dialog(&mut self, ctx: &egui::Context, home: &EngineHome, ini: &str) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        let Some(local) = &self.local else {
            // Read again on the next frame.
            self.prompt = Some(prompt);
            return;
        };
        let can_change = self.can_change();
        let mut apply = false;
        let mut open = None;
        let response = egui::Modal::new(egui::Id::unique("codemod-switch")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            let height = (ui.ctx().content_rect().height() - 180.0).max(120.0);
            let label = match &prompt {
                Prompt::On(plan) => {
                    ui.heading(format!("Turn on {}", local.name(&plan.id)));
                    egui::ScrollArea::vertical()
                        .id_salt("codemod-switch-list")
                        .max_height(height)
                        .show(ui, |ui| turn_on_text(ui, local, plan));
                    Some("Turn on all")
                }
                Prompt::Blocked(id, blocked) => {
                    ui.heading(format!("Can't turn on {}", local.name(id)));
                    ui.label(blocked_words(local, blocked));
                    if let Blocked::Missing { id, .. } | Blocked::Version { id, .. } = blocked {
                        if let Some(key) = self.listing(id) {
                            if ui.button("Open its card").clicked() {
                                open = Some(key);
                            }
                        }
                    }
                    None
                }
                Prompt::Off(id, dependents) => {
                    ui.heading(format!("Turn off {}", local.name(id)));
                    ui.label("These code mods need it and are on:");
                    for other in dependents {
                        ui.label(format!("• {}", local.name(other)));
                    }
                    Some("Turn off all")
                }
            };
            ui.horizontal(|ui| {
                if let Some(label) = label {
                    apply = ui.add_enabled(can_change, egui::Button::new(label)).clicked();
                    ui.button("Cancel").clicked()
                } else {
                    ui.button("Close").clicked()
                }
            })
            .inner
        });
        if let Some(key) = open {
            self.tab = Tab::Browse;
            self.selected = Some(key);
            self.rollback = None;
        } else if apply {
            match prompt {
                Prompt::On(plan) => self.turn_on(home, ini, &plan),
                Prompt::Off(id, dependents) => self.turn_off(home, ini, &id, &dependents),
                Prompt::Blocked(..) => {}
            }
        } else if !(response.inner || response.should_close()) {
            self.prompt = Some(prompt);
        }
    }
}

fn turn_on_text(ui: &mut egui::Ui, local: &Local, plan: &TurnOn) {
    if !plan.needed.is_empty() {
        ui.label("It needs these code mods, which are off:");
        for id in &plan.needed {
            ui.label(format!("• {}", local.name(id)));
        }
    }
    for id in plan.needed.iter().chain([&plan.id]) {
        let Some(permissions) = plan.permissions.get(id) else {
            continue;
        };
        if permissions.is_empty() {
            continue;
        }
        ui.separator();
        ui.strong(format!("{} may:", local.name(id)));
        permission_list(ui, permissions, &BTreeSet::new());
    }
    if !plan.optional.is_empty() {
        ui.separator();
        let names: Vec<_> = plan.optional.iter().map(|id| local.name(id)).collect();
        ui.label(format!("Optional, and left as they are: {}", names.join(", ")));
    }
    if plan.all_off {
        ui.separator();
        ui.colored_label(theme::p().gold, "All code mods are switched off. This switches them on.");
        if !plan.returning.is_empty() {
            let names: Vec<_> = plan.returning.iter().map(|id| local.name(id)).collect();
            ui.label(format!("These are on again with it: {}", names.join(", ")));
        }
    }
}

fn blocked_words(local: &Local, blocked: &Blocked) -> String {
    match blocked {
        Blocked::Missing { by, id, version } => format!(
            "{} needs {id} ({version}), which is not installed.",
            local.name(by)
        ),
        Blocked::Version { by, id, version, installed } => format!(
            "{} needs {} {version}; version {installed} is installed.",
            local.name(by),
            local.name(id)
        ),
        Blocked::Cycle(ids) => {
            let names: Vec<_> = ids.iter().map(|id| local.name(id)).collect();
            format!(
                "These code mods need or load after each other in a circle, so the game runs none of them: {}.",
                names.join(", ")
            )
        }
        Blocked::Broken(why) => why.clone(),
    }
}
