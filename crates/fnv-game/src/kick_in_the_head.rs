//! Another Kick in the Head (Nexus mod 54359, `Another-Kick-in-the-Head.esm`): its knockout
//! in place of the death that a single hit deals (NVU-F local change 52) [design: the
//! owner, 2026-12-22, "freeze the health value and then unfreeze it just before blacking
//! out"].
//!
//! The mod looks at the player's Health from a quest script, every half second in combat
//! and every two seconds out of it. Below a threshold it raises the player's DR and DT
//! ("Blacking Out"); when the Health drops again, or is under 6 %, it rolls against its
//! knockout chance and casts its knockout spell, whose start fades the screen to black and
//! sends the player to a dream or a rescue [observed: the mod's scripts]. A hit that takes
//! the player from above the threshold to 0 is over before the script looks: the player
//! dies [observed: the same; its readme says a death stays possible].
//!
//! So, while the mod is ready to knock the player out (its watching quest runs, and its
//! main quest's hero value, which also counts its cool-down, is 0), a hit that would kill
//! the player leaves 1 Health instead: the hold. While it lasts nothing takes the player
//! below 1 Health; healing goes on. It ends:
//! - when the mod's knockout spell is cast on the player, before the spell's start runs:
//!   just before the screen blacks out. The mod sets the Health itself;
//! - after the watching quest's next pass that cast nothing, as the mod's roll or its own
//!   reasons to stand back said no: the hit held lands. All the Health the hold kept off
//!   is taken then, so the player dies of the hit, its attacker the killer, unless healed
//!   meanwhile by more than that. A pass that put the knockout off for later (its
//!   `iActivate`, while the player's controls are off) keeps the hold;
//! - when the watching quest stops: the hit held lands, the same way.
//!
//! Without the mod's records, or while it cools down, a hit kills as before. Only a hit
//! starts the hold, not a script's DamageActorValue. The hold is not saved: a game saved
//! during it loads with the player at 1 Health [design].

use crate::actor_values::HEALTH;
use crate::functions::actor;
use crate::game::{Game, InstKey, LastHit};
use fnv_sim::FormId;
use tracing::info;

/// The mod's records, by their Editor IDs [observed: the mod's plugin].
const WATCHER: &str = "RobARFastDamageQuest";
const MAIN: &str = "RobARQuest";
const HERO: &str = "iHeroValue";
const PUT_OFF: &str = "iActivate";
const KNOCKOUT: &str = "RobARSEFFOnHit";

/// The Health the hold leaves the player [design: as ToggleImmortalMode 1's].
const FLOOR: f64 = 1.0;

#[derive(Debug, Clone, Copy)]
struct Records {
    watcher: FormId,
    /// The main quest's hero value: 0 when the mod is ready.
    hero: (InstKey, u16),
    /// The watching quest's knockout put off for later.
    put_off: Option<(InstKey, u16)>,
    knockout: FormId,
}

/// The hit that would have killed the player.
#[derive(Debug, Clone, Copy)]
struct Hold {
    killer: Option<FormId>,
    hit: LastHit,
    /// The Health the hold kept off, taken when the hold ends without the knockout.
    kept: f64,
}

#[derive(Debug, Default)]
pub struct Kick {
    /// The mod's records, looked up once: `Some(None)` without the mod.
    records: Option<Option<Records>>,
    hold: Option<Hold>,
}

impl Game<'_> {
    /// Whether the hold is on (module notes).
    pub fn kick_holding(&self) -> bool {
        self.kick.hold.is_some()
    }

    fn kick_records(&mut self) -> Option<Records> {
        if let Some(r) = self.kick.records {
            return r;
        }
        let quest = |g: &Self, edid: &str| g.data.by_edid(edid).filter(|q| g.data.is_quest(*q));
        let var = |g: &Self, q: FormId, name: &str| {
            let (key, script) = g.instance_of(q)?;
            Some((key, g.data.script(script)?.var_index(name)?))
        };
        let found = (|| {
            let watcher = quest(self, WATCHER)?;
            let hero = var(self, quest(self, MAIN)?, HERO)?;
            let knockout = self.data.by_edid(KNOCKOUT)?;
            Some(Records { watcher, hero, put_off: var(self, watcher, PUT_OFF), knockout })
        })();
        if found.is_some() {
            info!("Another Kick in the Head: a hit that would kill the player waits for the mod's next look while it is ready (NVU-F local change 52)");
        }
        self.kick.records = Some(found);
        found
    }

    /// The mod is ready to knock the player out.
    fn kick_ready(&mut self) -> bool {
        let Some(r) = self.kick_records() else { return false };
        self.quests.get(&r.watcher).is_some_and(|s| s.running) && self.var(r.hero.0, r.hero.1).num() == 0.0
    }

    /// In [`Game::hit`] on the player, before the damage: whether the hold keeps the hit's
    /// `damage` from taking the player, at `before` Health, below 1. A hit that would kill
    /// starts the hold when the mod is ready.
    pub(crate) fn kick_holds(&mut self, before: f64, damage: f64, killer: Option<FormId>, hit: LastHit) -> bool {
        let kept = (damage - (before - FLOOR).max(0.0)).max(0.0);
        if let Some(h) = self.kick.hold.as_mut() {
            h.kept += kept;
            return true;
        }
        if before - damage > 0.0 || !self.kick_ready() {
            return false;
        }
        self.kick.hold = Some(Hold { killer, hit, kept });
        info!("Another Kick in the Head: a hit of {damage:.1} would kill the player: held at 1 Health for the mod's next look");
        true
    }

    /// While the hold is on: the player's Health raised back to 1 if something took it
    /// lower (a hit's own OnHit script, a script's DamageActorValue). Whether it is on.
    pub(crate) fn kick_keeps_up(&mut self) -> bool {
        if self.kick.hold.is_none() {
            return false;
        }
        let health = actor::actor_value(self, FormId::PLAYER_REF, HEALTH).unwrap_or(FLOOR);
        if health < FLOOR {
            crate::functions::restore_actor_value_damage(self, FormId::PLAYER_REF, HEALTH, FLOOR - health);
            if let Some(h) = self.kick.hold.as_mut() {
                h.kept += FLOOR - health;
            }
        }
        true
    }

    /// A magic item `spell` is applied to the player, before its effects start: the mod's
    /// knockout ends the hold.
    pub(crate) fn kick_cast(&mut self, spell: FormId) {
        if self.kick.hold.is_some() && self.kick.records.flatten().is_some_and(|r| r.knockout == spell) {
            self.kick.hold = None;
            info!("Another Kick in the Head: its knockout begins: the hold ends");
        }
    }

    /// A GameMode pass of `quest` that began while the hold was on has ended, its casts
    /// applied (module notes).
    pub(crate) fn kick_after_pass(&mut self, quest: FormId) {
        let Some(r) = self.kick.records.flatten().filter(|r| r.watcher == quest) else { return };
        let Some(h) = self.kick.hold else { return };
        if r.put_off.is_some_and(|(key, i)| self.var(key, i).num() != 0.0) {
            info!("Another Kick in the Head: the mod put its knockout off: the hold stays");
            return;
        }
        self.kick.hold = None;
        self.kick_lands(h, "the mod did not knock the player out");
    }

    /// `quest` stops: the watching quest ends the hold, and the hit held lands.
    pub(crate) fn kick_quest_stopped(&mut self, quest: FormId) {
        if !self.kick.records.flatten().is_some_and(|r| r.watcher == quest) {
            return;
        }
        if let Some(h) = self.kick.hold.take() {
            self.kick_lands(h, "its watching quest stopped");
        }
    }

    /// The hold has ended without the knockout: the Health it kept off is taken now. The
    /// player dies of the hit held unless healed meanwhile by more than that (a bit of
    /// regeneration is not).
    fn kick_lands(&mut self, h: Hold, why: &str) {
        let health = actor::actor_value(self, FormId::PLAYER_REF, HEALTH).unwrap_or(0.0);
        actor::add_damage(self, FormId::PLAYER_REF, HEALTH, h.kept);
        let left = health - h.kept;
        if left > 0.0 {
            info!("Another Kick in the Head: {why}: the hit held lands on the Health healed meanwhile: {left:.1} left");
            return;
        }
        info!("Another Kick in the Head: {why}: the player dies of the hit held");
        self.die(FormId::PLAYER_REF, h.killer, Some(h.hit), None);
    }
}
