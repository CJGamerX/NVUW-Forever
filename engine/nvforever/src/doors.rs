//! Drawing doors that open in place: a DOOR reference without XTEL whose model has
//! "Open" and "Close" sequences is spawned with its node hierarchy (world.rs) and posed
//! every frame its state changes from `nvf_play::doors::Doors`, the clock the physics
//! and waiting actors follow too (docs/design/navmesh.md §6.1, docs/spec-notes/doors.md).
//! At rest a door holds the end of "Open" when open, and its stored pose when closed,
//! which is the end of "Close" for 606 of 610 keyframed door bodies [observed, doors.md
//! §1]; the Lucky 38's outer door's "Close" holds it open (`DoorMotion::closed`, #1541).
//!
//! A load door (with XTEL) whose model has the same sequences is drawn with its node
//! hierarchy only while the seamless-doors `FadeAjar` transition is on ([`AjarRig`]),
//! posed a little open by [`ajar_pose`] while a crossing takes it [design, #8227]; it is
//! never in `nvf_play::doors::Doors`: its open state, bodies and the simulation are
//! untouched, and at rest it holds its stored pose, as the static mesh did.

use bevy::prelude::*;
use fnv_collide::anim::{sequence_end, AnimSequence};
use nvf_assets::anim_play::{Clip, Playing};
use nvf_assets::model::{DoorClips, PreparedModel};
use nvf_play::doors::{initial_open, DoorSound, DoorTiming, Doors};
use nvf_play::seamless::{Ajar, SeamlessSettings, Staged};
use nvf_play::sim::SimState;
use std::collections::HashMap;
use std::sync::Arc;

/// How far into its "Open" sequence an ajar load door stands at progress 1: a bit over a
/// third of the way through opening [design, #8227; the owner, 2026-12-15: the crack was
/// hard to see].
pub const AJAR_FRACTION: f32 = 0.35;

/// Whether load doors are drawn with their node hierarchy for the ajar pose: seamless
/// doors on and the `FadeAjar` transition [design, #8227]. Read where references spawn
/// (world.rs): a door already drawn when the player picks FadeAjar keeps its static
/// mesh until its cell streams in again.
pub fn ajar_drawn(settings: Option<&SeamlessSettings>) -> bool {
    settings.is_some_and(|s| s.on && s.transition.ajar())
}

/// Seconds into "Open" the ajar door stands at `progress` (0 closed, 1 as far as it
/// goes): the progress clamped, times [`AJAR_FRACTION`] of the sequence's end. A
/// non-positive or non-finite end (a model without the sequence) stands closed.
fn ajar_seconds(progress: f32, open_end: f32) -> f32 {
    let p = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
    let end = if open_end.is_finite() && open_end > 0.0 { open_end } else { 0.0 };
    p * AJAR_FRACTION * end
}

/// The ajar pose wanted for door `form_id`: seconds into its "Open", 0 (closed) when no
/// crossing stands it ajar, another door's crossing included.
fn ajar_want(ajar: Option<Ajar>, form_id: u32, open_end: f32) -> f32 {
    ajar.filter(|a| a.door == form_id).map_or(0.0, |a| ajar_seconds(a.progress, open_end))
}

/// On the root of a drawn door that opens in place.
#[derive(Component)]
pub struct DoorRig {
    pub form_id: u32,
    model: Arc<PreparedModel>,
    source: String,
    /// The rig's node entities by name.
    nodes: HashMap<String, Entity>,
    /// ONAM "Open by Default" of the placement.
    open_by_default: bool,
    /// The sequence (true: "Open") and time last shown.
    shown: Option<(bool, f32)>,
}

impl DoorRig {
    pub fn new(form_id: u32, model: Arc<PreparedModel>, source: &str, nodes: HashMap<String, Entity>, open_by_default: bool) -> DoorRig {
        DoorRig { form_id, model, source: source.to_string(), nodes, open_by_default, shown: None }
    }

    fn timing(&self) -> Option<DoorTiming> {
        let d = self.model.rig.as_ref()?.door.as_ref()?;
        Some(DoorTiming::new((d.open.start, d.open.stop, &d.open.text_keys), (d.close.start, d.close.stop, &d.close.text_keys)))
    }
}

/// On the root of a drawn load door (a DOOR reference with XTEL) whose model has
/// "Open"/"Close", drawn with its node hierarchy only for the ajar pose ([`ajar_pose`],
/// [design, #8227]). Unlike [`DoorRig`] it is never known to `nvf_play::doors::Doors`:
/// the simulation, physics bodies, NPC door waits, co-op sharing and `GetOpenState`
/// never see it, and it keeps its closed look and collision at all times.
#[derive(Component)]
pub struct AjarRig {
    pub form_id: u32,
    model: Arc<PreparedModel>,
    source: String,
    /// The rig's node entities by name.
    nodes: HashMap<String, Entity>,
    /// Seconds from the start of "Open" to its end.
    open_end: f32,
    /// The first sound its "Open" sequence names, if any.
    open_sound: Option<String>,
    /// Seconds into "Open" last shown (0: the stored, closed pose).
    shown: Option<f32>,
    /// This crossing's log line and sound have gone out.
    announced: bool,
}

impl AjarRig {
    pub fn new(form_id: u32, model: Arc<PreparedModel>, source: &str, nodes: HashMap<String, Entity>) -> AjarRig {
        let (open_end, open_sound) = model
            .rig
            .as_ref()
            .and_then(|r| r.door.as_ref())
            .map_or((0.0, None), |d| {
                let sound = d.open.text_keys.iter().find_map(|(_, k)| AnimSequence::sound_of(k).map(str::to_string));
                (sequence_end(d.open.start, d.open.stop, &d.open.text_keys), sound)
            });
        AjarRig { form_id, model, source: source.to_string(), nodes, open_end, open_sound, shown: None, announced: false }
    }
}

/// A door a script enabled at run time (`nvf_play::script_draw`) gets a [`DoorRig`] as
/// render streaming's do (world.rs), so it is posed open and shut (#2420).
pub fn script_drawn(mut commands: Commands, mut models: nvf_assets::model::ModelCtx, added: Query<(Entity, &nvf_play::script_draw::ScriptDrawnDoor), Added<nvf_play::script_draw::ScriptDrawnDoor>>) {
    for (e, d) in &added {
        let Some(model) = models.model(&d.path) else { continue };
        commands.entity(e).insert(DoorRig::new(d.reference, model, &d.path, d.nodes.clone(), d.open_by_default));
        info!("door: 0x{:08X} drawn at run time, posed as a door", d.reference);
    }
}

/// Know newly drawn doors in [`Doors`] (as the simulation has them, else as placed).
pub fn register(rigs: Query<&DoorRig, Added<DoorRig>>, mut doors: ResMut<Doors>, sim: Option<Res<SimState>>) {
    for rig in &rigs {
        if let Some(t) = rig.timing() {
            doors.register(rig.form_id, initial_open(sim.as_deref(), rig.form_id, rig.open_by_default), t);
        }
    }
}

/// Test aid `--open-doors`: open each door once, when it is first drawn.
pub fn open_all(rigs: Query<&DoorRig, Added<DoorRig>>, mut doors: ResMut<Doors>) {
    for rig in &rigs {
        doors.set_open(rig.form_id, true);
    }
}

/// The stored (closed) pose in `transforms`: the locals of the nodes the door sequences
/// move, as a closed [`DoorRig`]'s rest (the end of "Close" is the stored pose for 606
/// of 610 keyframed door bodies [observed, docs/spec-notes/doors.md §1]).
fn pose_closed(model: &PreparedModel, nodes: &HashMap<String, Entity>, clips: &DoorClips, transforms: &mut Query<&mut Transform>) {
    let stored = model.rig.as_ref().map(|r| r.nodes.as_slice()).unwrap_or_default();
    for (name, &e) in nodes {
        let moved = [&clips.open, &clips.close].iter().any(|c| c.tracks.iter().any(|(n, _)| n == name));
        let Some(node) = stored.iter().find(|n| n.name.as_deref() == Some(name.as_str())).filter(|_| moved) else { continue };
        if let Ok(mut t) = transforms.get_mut(e) {
            *t = node.local;
        }
    }
}

/// `clip` posed `secs` after its start on the door's nodes.
fn pose_clip(source: &str, clip: &Clip, nodes: &HashMap<String, Entity>, secs: f32, transforms: &mut Query<&mut Transform>) {
    let mut p = Playing::new(source, clip, |n| nodes.get(n).copied());
    p.time = clip.start + secs;
    p.step(0.0, true, transforms);
}

/// Pose each drawn door whose state changed since it was last shown.
pub fn pose(doors: Res<Doors>, mut rigs: Query<&mut DoorRig>, mut transforms: Query<&mut Transform>) {
    for mut rig in &mut rigs {
        let Some(want) = doors.get(rig.form_id).map(|d| d.motion.pose()) else { continue };
        if rig.shown == Some(want) {
            continue;
        }
        let Some(clips) = rig.model.rig.as_ref().and_then(|r| r.door.as_ref()) else { continue };
        if doors.get(rig.form_id).is_some_and(|d| d.motion.closed()) {
            pose_closed(&rig.model, &rig.nodes, clips, &mut transforms);
        } else {
            let clip = if want.0 { &clips.open } else { &clips.close };
            pose_clip(&rig.source, clip, &rig.nodes, want.1, &mut transforms);
        }
        rig.shown = Some(want);
    }
}

/// Stand the load door a crossing takes a little open [design, #8227]: while
/// [`Staged::ajar`] names it, its nodes take [`ajar_want`] of its "Open" sequence;
/// before and after, and for every other load door, the stored closed pose. The door's
/// open state, bodies and the simulation are untouched (an [`AjarRig`] is in no
/// `Doors`). Once a crossing, as the door first moves, the `seamless: door … opens a
/// little` line and its opening sound: the "Open" sequence's first sound key, if it
/// names one. Without one, the activation already played the DOOR record's open sound
/// (`nvf_play::world_sounds::objects` on `Activated`); asking again would double it.
pub fn ajar_pose(staged: Option<Res<Staged>>, time: Res<Time<Real>>, mut rigs: Query<&mut AjarRig>, mut transforms: Query<&mut Transform>, mut sounds: MessageWriter<DoorSound>) {
    let ajar = staged.as_deref().and_then(|s| s.ajar(time.elapsed_secs()));
    for mut rig in &mut rigs {
        let here = ajar.filter(|a| a.door == rig.form_id);
        if here.is_none() {
            rig.announced = false;
        }
        let want = ajar_want(ajar, rig.form_id, rig.open_end);
        if here.is_some_and(|a| a.progress > 0.0) && !rig.announced {
            rig.announced = true;
            info!("seamless: door 0x{:08X} opens a little", rig.form_id);
            if let Some(key) = &rig.open_sound {
                sounds.write(DoorSound { door: rig.form_id, opening: true, key: Some(key.clone()) });
            }
        }
        if rig.shown == Some(want) {
            continue;
        }
        let Some(clips) = rig.model.rig.as_ref().and_then(|r| r.door.as_ref()) else { continue };
        if want > 0.0 {
            pose_clip(&rig.source, &clips.open, &rig.nodes, want, &mut transforms);
        } else {
            pose_closed(&rig.model, &rig.nodes, clips, &mut transforms);
        }
        rig.shown = Some(want);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use nvf_assets::model::Rig;
    use nvf_play::seamless::DoorTransition;

    fn clip(name: &str) -> Clip {
        Clip {
            name: name.into(),
            start: 0.0,
            stop: 2.0,
            frequency: 1.0,
            cycle_type: 2,
            tracks: vec![],
            priorities: vec![],
            skipped: 0,
            accum_root: None,
            text_keys: vec![(0.0, "sound: DRDoorOpen".into()), (2.0, "end".into())],
            visibility: vec![],
            emitters: vec![],
            materials: vec![],
            free: vec![],
            free_visibility: vec![],
            lights: vec![],
        }
    }

    fn door_model() -> Arc<PreparedModel> {
        Arc::new(PreparedModel {
            rig: Some(Rig { nodes: vec![], shapes: vec![], idle: None, door: Some(DoorClips { open: clip("Open"), close: clip("Close") }), groups: vec![], effect: None }),
            ..default()
        })
    }

    #[test]
    fn ajar_seconds_is_the_ajar_fraction_of_open_clamped() {
        assert_eq!(ajar_seconds(0.0, 2.0), 0.0);
        assert_eq!(ajar_seconds(0.5, 2.0), AJAR_FRACTION);
        assert_eq!(ajar_seconds(1.0, 2.0), 2.0 * AJAR_FRACTION);
        assert_eq!(ajar_seconds(3.0, 2.0), 2.0 * AJAR_FRACTION);
        assert_eq!(ajar_seconds(-1.0, 2.0), 0.0);
        assert_eq!(ajar_seconds(f32::NAN, 2.0), 0.0);
        assert_eq!(ajar_seconds(0.5, 0.0), 0.0);
        assert_eq!(ajar_seconds(0.5, f32::NAN), 0.0);
    }

    #[test]
    fn ajar_want_is_closed_without_this_doors_crossing() {
        assert_eq!(ajar_want(None, 7, 2.0), 0.0);
        assert_eq!(ajar_want(Some(Ajar { door: 8, progress: 1.0 }), 7, 2.0), 0.0);
        assert_eq!(ajar_want(Some(Ajar { door: 7, progress: 0.0 }), 7, 2.0), 0.0);
        assert_eq!(ajar_want(Some(Ajar { door: 7, progress: 1.0 }), 7, 2.0), 2.0 * AJAR_FRACTION);
    }

    #[test]
    fn ajar_drawn_needs_the_row_on_and_fade_ajar() {
        let settings = |on: bool, transition: DoorTransition| SeamlessSettings { on, transition };
        assert!(!ajar_drawn(None));
        assert!(!ajar_drawn(Some(&settings(false, DoorTransition::FadeAjar))));
        assert!(!ajar_drawn(Some(&settings(true, DoorTransition::Cut))));
        assert!(!ajar_drawn(Some(&settings(true, DoorTransition::Fade))));
        assert!(ajar_drawn(Some(&settings(true, DoorTransition::FadeAjar))));
    }

    #[test]
    fn ajar_rig_reads_its_open_end_and_first_sound() {
        let rig = AjarRig::new(7, door_model(), "door.nif", HashMap::new());
        assert_eq!(rig.open_end, 2.0);
        assert_eq!(rig.open_sound.as_deref(), Some("DRDoorOpen"));
    }

    #[test]
    fn an_ajar_rig_is_not_registered_in_doors() {
        let mut world = World::new();
        world.init_resource::<Doors>();
        world.spawn(AjarRig::new(0x1234, door_model(), "door.nif", HashMap::new()));
        world.spawn(DoorRig::new(0x5678, door_model(), "door.nif", HashMap::new(), false));
        world.run_system_once(register).expect("register runs");
        let doors = world.resource::<Doors>();
        assert!(doors.get(0x1234).is_none(), "an ajar load door must not enter Doors");
        assert!(doors.get(0x5678).is_some(), "control: a door that opens in place does");
    }
}
