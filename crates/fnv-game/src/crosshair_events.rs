//! Activation-range crosshair event delivery; see ext-events.md.
use crate::game::Game;
use crate::ui_hud::CrosshairPromptPreview;
use fnv_script::vm::XVal;
use fnv_sim::FormId;

impl Game<'_> {
    /// Publish the activation ray's current reference. JohnnyGuitar retains its
    /// existing before-publication callback; OnCrosshairOff (for the previous
    /// reference) and OnCrosshairOn (for the new reference) see the current getter.
    pub fn set_crosshair_ref(&mut self, now: Option<FormId>) {
        self.set_crosshair_ref_with_prompt(now, None);
    }

    /// Publish formatted weight and value for the exact item passed to OnCrosshairOn.
    pub fn set_crosshair_ref_with_item_figures(&mut self, now: Option<FormId>, figures: Option<&[String; 2]>) {
        let preview = figures.cloned().map(|f| CrosshairPromptPreview { figures: Some(f), ..Default::default() });
        self.set_crosshair_ref_with_prompt(now, preview.as_ref());
    }

    /// Publish the full prompt preview (name, verb, key, lock text, and optional item
    /// figures) onto `HUDMainMenu/Info` for the exact target passed to `OnCrosshairOn`.
    pub fn set_crosshair_ref_with_prompt(&mut self, now: Option<FormId>, preview: Option<&CrosshairPromptPreview>) {
        self.set_crosshair_with_water(now, None, preview);
    }

    /// [`Game::set_crosshair_ref_with_prompt`] with the water type of the open water the
    /// crosshair is on (GetCrosshairWater): a placed water's, with `now` its reference, or
    /// the cell's, with `now` none, as cell water has no reference. Moving onto cell water
    /// or off it runs OnCrosshairOn or OnCrosshairOff with an invalid reference, 0
    /// [hypothesis: the original's crosshair reference "is Cell Water" there and invalid,
    /// GECK wiki GetCrosshairRefEx; Bottle the Water's handler asks GetCrosshairWater when
    /// the reference it is given is not one, observed: the mod's script].
    pub fn set_crosshair_with_water(&mut self, now: Option<FormId>, water: Option<FormId>, preview: Option<&CrosshairPromptPreview>) {
        let before = self.crosshair_under();
        let changed = now != self.senses.crosshair_ref;
        if let Some(r) = now.filter(|_| changed) {
            self.jg8_crosshair(r);
        }
        self.senses.crosshair_ref = now;
        self.senses.crosshair_water = water;
        self.sync_pc_target();
        let after = self.crosshair_under();
        if after == before {
            return;
        }
        if let Some(old) = before {
            self.dispatch_crosshair_event("OnCrosshairOff", "oncrosshairoff", old, None);
        }
        if let Some(r) = after {
            self.dispatch_crosshair_event("OnCrosshairOn", "oncrosshairon", r, preview);
        }
    }

    /// What the crosshair is on, as the events tell it: a reference, cell water (by its
    /// water type, so a look from one cell water to another is a change too), or nothing.
    fn crosshair_under(&self) -> Option<Under> {
        match (self.senses.crosshair_ref, self.senses.crosshair_water) {
            (Some(r), _) => Some(Under::Ref(r)),
            (None, Some(w)) => Some(Under::CellWater(w)),
            (None, None) => None,
        }
    }

    fn dispatch_crosshair_event(&mut self, event: &str, lower: &str, under: Under, preview: Option<&CrosshairPromptPreview>) {
        // Cell water: an invalid reference, and no calling reference.
        let on = match under {
            Under::Ref(r) => Some(r),
            Under::CellWater(_) => None,
        };
        let target = on.unwrap_or(FormId(0));
        if !self.handlers.iter().any(|h| {
            h.event == lower
                || (h.event.starts_with(lower)
                    && h.event.as_bytes().get(lower.len()) == Some(&b':'))
        }) {
            return;
        }
        if let Some(preview) = preview {
            crate::ui_hud::publish_prompt_preview(self, preview);
        }
        // Snapshot the type before callbacks can change the reference's data.
        let ty = on
            .and_then(|r| crate::functions::base_of(self, r))
            .and_then(|base| self.data.sig(base))
            .and_then(|sig| fnv_script::vm::form_type_code(&sig));
        self.dispatch_event(event, vec![XVal::Ref(target.0)], on);
        if let Some(ty) = ty {
            self.dispatch_event(
                &format!("{event}:{ty}"),
                vec![XVal::Ref(target.0)],
                on,
            );
        }
    }
}

/// What the crosshair is on, for its events ([`Game::set_crosshair_with_water`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Under {
    Ref(FormId),
    /// Cell water, by its water type.
    CellWater(FormId),
}
