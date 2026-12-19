//! JIP's physics functions on the engine's side (`fnv_game::nvse_jip13`): a script's first
//! question about a reference is answered at once ([`PhysAnswer`], lent for the script
//! tick, #7900), and each frame the references the scripts asked about are told as the
//! physics has them (their bodies,
//! contacts, whether the player could grab them, an actor's ground), and what the
//! scripts asked is done (velocities, layers, properties, collision on and off, the
//! gravity, shoves along the ground).

use crate::combat::Knockback;
use crate::phys::PhysState;
use crate::script::ScriptState;
use crate::PlaySet;
use bevy::prelude::*;
use fnv_game::nvse_jip13::{PhysBody, PhysRequest, PhysView};
use fnv_phys::script::BodyProperty;
use fnv_phys::world::{Filter, Owner};
use fnv_sim::FormId;

/// How long a shove pushes, seconds: SetVel's (`crate::console::SET_VEL_SECS`)
/// [hypothesis: a push without a fall slows as a SetVel push does].
const SHOVE_SECS: f32 = crate::console::SET_VEL_SECS;

/// The most a grabbed body may weigh, kilograms: `fGrabMaxWeightWalking`'s default
/// (`crate::grab`) [hypothesis: IsGrabbable asks of the walking limit].
const GRAB_MAX_MASS: f32 = 100.0;

/// How far below an actor's feet its ground is looked for, game units.
const GROUND_REACH: f32 = 24.0;

/// The physics world answering the scripts' first question about a reference during a
/// script tick (`fnv_game::phys_ask`, lent by `crate::script`): the view [`apply`] tells
/// every frame after, now (#7900).
pub(crate) struct PhysAnswer<'a, 'b>(pub(crate) &'a std::cell::RefCell<&'b mut PhysState>);

impl fnv_game::phys_ask::PhysAsk for PhysAnswer<'_, '_> {
    fn view(&self, r: FormId) -> Option<PhysView> {
        // Taken while a ray cast holds it: unanswered then, told from the next frame.
        let mut p = self.0.try_borrow_mut().ok()?;
        p.world.update_queries_no_hitvol();
        view_of(&mut p, r)
    }

    fn velocity(&self, r: FormId) -> Option<[f32; 3]> {
        let p = self.0.try_borrow().ok()?;
        if r == FormId::PLAYER_REF {
            p.player_velocity()
        } else {
            p.npc_velocity(r.0)
        }
    }
}

pub struct JipPhysicsPlugin;

impl Plugin for JipPhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, apply.after(PlaySet::Scripts).before(PlaySet::Ui));
    }
}

/// Whether a `SetActorVelocity` override for `r` asked for in this frame is dropped: the
/// player's when the frame is not `Playing` (the player does not move in a menu), an
/// actor's when the world does not step (`crate::coop_hold::world_goes_on`). The
/// override is for the next stepped frame; one asked for in MenuMode would otherwise
/// fire on the first frame after the menu closes (#8370) [design].
fn drops_actor_velocity(r: FormId, state: crate::PlayState, hold: crate::coop_hold::CoopHold) -> bool {
    if r == FormId::PLAYER_REF {
        state != crate::PlayState::Playing
    } else {
        !crate::coop_hold::world_goes_on(state, hold)
    }
}

/// The frame's state for [`drops_actor_velocity`] (an app without a `PlayState`: playing).
type FrameState<'w> = (Option<Res<'w, State<crate::PlayState>>>, Option<Res<'w, crate::coop_hold::CoopHold>>);

fn apply(script: Option<ResMut<ScriptState>>, phys: Option<ResMut<PhysState>>, mut knocks: MessageWriter<Knockback>, mut gravity: Local<Option<[f32; 3]>>, (state, hold): FrameState) {
    let (Some(mut script), Some(mut phys)) = (script, phys) else { return };
    let Some(rt) = script.rt.as_mut() else { return };
    let g = &mut rt.game;
    let p = &mut *phys;
    let state = state.map_or(crate::PlayState::Playing, |s| *s.get());
    let hold = hold.as_deref().copied().unwrap_or_default();
    for req in g.take_phys_requests() {
        match req {
            PhysRequest::Velocity { r, body, linvel, angvel } => {
                p.world.set_script_velocity(r.0, body, linvel, angvel);
            }
            PhysRequest::Property { r, body, property, value } => {
                if let Some(prop) = BodyProperty::from_index(property) {
                    p.world.set_script_property(r.0, body, prop, value);
                }
            }
            PhysRequest::Layer { r, body, layer } => {
                p.world.set_script_layer(r.0, body, layer);
            }
            PhysRequest::Collision { r, on } => {
                let n = p.world.set_script_collision(r.0, on);
                info!("jip physics: {r} collision {} ({n} colliders)", if on { "on" } else { "off" });
            }
            PhysRequest::Gravity(v) => {
                let own = *gravity.get_or_insert_with(|| p.world.script_gravity());
                let to = v.unwrap_or(own);
                p.world.set_script_gravity(to);
                info!("jip physics: the moving bodies' gravity {to:?}");
            }
            PhysRequest::Shove { r, dir, speed } => {
                if speed != 0.0 {
                    let s = speed.signum();
                    knocks.write(Knockback { form_id: r.0, dir: [dir[0] * s, dir[1] * s], speed: speed.abs(), secs: SHOVE_SECS, attacker: 0, blow: 0, power: false });
                }
            }
            PhysRequest::ActorVelocity { r, velocity } => {
                let is_character = r == FormId::PLAYER_REF || p.npcs.contains_key(&r.0);
                if is_character && drops_actor_velocity(r, state, hold) {
                    continue;
                }
                if !p.apply_script_velocity(r.0, velocity) {
                    for (axis, val) in velocity.into_iter().enumerate() {
                        if let Some(v) = val.and_then(fnv_phys::clamp_char_axis) {
                            p.world.set_ref_velocity(r.0, axis, v);
                        }
                    }
                }
            }
        }
    }
    let watched: Vec<FormId> = g.phys_watched().collect();
    if watched.is_empty() {
        return;
    }
    p.world.update_queries_no_hitvol();
    for r in watched {
        let view = view_of(p, r);
        g.set_phys_view(r, view);
    }
}

/// A reference's physics as the scripts see it; `None` when it has none.
pub(crate) fn view_of(p: &mut PhysState, r: FormId) -> Option<PhysView> {
    let ch = if r == FormId::PLAYER_REF { p.player.as_ref() } else { p.npcs.get(&r.0).map(|n| &n.ch) };
    let ground = ch.and_then(|c| {
        if !c.grounded {
            return None;
        }
        let from = [c.feet[0], c.feet[1], c.feet[2] + 2.0];
        let down = [0.0, 0.0, -1.0];
        let filter = Filter::excluding(c.key());
        let h = p.world.queries_for_ray(from, down, GROUND_REACH, &filter).ray(from, down, GROUND_REACH, &filter);
        Some(match h {
            Some(h) => {
                let on = match h.owner {
                    Owner::Ref { form_id, .. } | Owner::Actor { form_id, .. } => Some(FormId(form_id)),
                    _ => None,
                };
                (on, h.material)
            }
            None => (None, None),
        })
    });
    let bodies: Vec<PhysBody> = p
        .world
        .script_bodies(r.0)
        .into_iter()
        .map(|b| PhysBody {
            node: b.node,
            layer: b.layer,
            dynamic: b.dynamic,
            linvel: b.linvel,
            angvel: b.angvel,
            rotation: b.rotation,
            mass: b.mass,
            friction: b.friction,
            restitution: b.restitution,
            linear_damping: b.linear_damping,
            angular_damping: b.angular_damping,
            inertia: b.inertia,
        })
        .collect();
    if bodies.is_empty() && ch.is_none() {
        return None;
    }
    let mut contacts: Vec<FormId> = p
        .world
        .ref_contacts(r.0)
        .into_iter()
        .filter(|(_, _, d)| *d <= 0.5)
        .filter_map(|(_, o, _)| match o? {
            Owner::Ref { form_id, .. } | Owner::Actor { form_id, .. } if form_id != r.0 => Some(FormId(form_id)),
            _ => None,
        })
        .collect();
    contacts.sort();
    contacts.dedup();
    let grabbable = ch.is_none() && bodies.iter().any(|b| b.dynamic) && p.world.ref_mass(r.0).is_some_and(|m| m <= GRAB_MAX_MASS);
    Some(PhysView { bodies, contacts, grabbable, ground, phantom: false })
}

#[cfg(test)]
mod actor_velocity_gate_tests {
    use super::*;
    use crate::coop_hold::CoopHold;
    use crate::PlayState;

    /// A `SetActorVelocity` asked for in a menu never reaches the next stepped frame: the
    /// player's is dropped in any state but `Playing`, an actor's only while the world
    /// stands (#8370).
    #[test]
    fn menu_time_actor_velocity_is_dropped_for_the_player_and_standing_actors() {
        let npc = FormId(0x0001_2345);
        let alone = CoopHold::default();
        assert!(!drops_actor_velocity(FormId::PLAYER_REF, PlayState::Playing, alone));
        assert!(!drops_actor_velocity(npc, PlayState::Playing, alone));
        for state in [PlayState::Menu, PlayState::Dialogue, PlayState::Loading] {
            assert!(drops_actor_velocity(FormId::PLAYER_REF, state, alone), "{state:?}");
            assert!(drops_actor_velocity(npc, state, alone), "{state:?}");
        }
        // Co-op, another player in play: the world goes on behind this player's menu, so
        // the actors' overrides stay; the player still stands.
        let others_play = CoopHold::of(&[false], true);
        assert!(drops_actor_velocity(FormId::PLAYER_REF, PlayState::Menu, others_play));
        assert!(!drops_actor_velocity(npc, PlayState::Menu, others_play));
    }
}
