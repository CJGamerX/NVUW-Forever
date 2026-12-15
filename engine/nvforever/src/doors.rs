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
//!
//! A load door whose model has no "Open"/"Close" sequences is drawn with its node
//! hierarchy the same way while `FadeAjar` is on ([`AjarLeaf`]), and
//! [`ajar_leaf_pose`] swings its root a little about one edge of the crossing's
//! frame while a crossing takes it [design, #8227]: no sequence poses it, the
//! swing is procedural, from the crossing's frame at pose time.

use bevy::prelude::*;
use fnv_collide::anim::{sequence_end, AnimSequence};
use fnv_world::doorway::DoorFrame;
use nvf_assets::anim_play::{Clip, Playing};
use nvf_assets::model::{DoorClips, PreparedModel};
use nvf_play::doors::{initial_open, DoorSound, DoorTiming, Doors};
use nvf_play::seamless::{Ajar, SeamlessSettings, Staged};
use nvf_play::sim::SimState;
use std::collections::HashMap;
use std::sync::Arc;

/// How far into its "Open" sequence an ajar load door stands at progress 1: a crack, 15%
/// [design, #8227; the owner, 2026-12-15: 25% was hard to see and 35% opened far too far].
pub const AJAR_FRACTION: f32 = 0.08;

/// How far a load door without "Open"/"Close" sequences swings at progress 1,
/// about its hinge edge ([`AjarLeaf`]): ~7.5 degrees, matching [`AJAR_FRACTION`]
/// of a typical ~90-degree "Open" [design, #8227].
pub const LEAF_ANGLE: f32 = 0.13;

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

/// The swing angle at `progress` (0 closed, 1 as far as it goes): [`LEAF_ANGLE`]
/// times the progress clamped to 0..=1, a non-finite progress standing closed,
/// as [`ajar_seconds`] clamps.
fn leaf_angle(progress: f32) -> f32 {
    let p = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
    p * LEAF_ANGLE
}

/// A crossing frame's hinge and free edges in Bevy space, at the opening's
/// bottom: the hinge is the `+u()` edge. Which edge carries a door's hinges
/// is a guess — nothing at spawn names it, and at pose time only the frame
/// is known; if a door's real hinge is the other edge the crack opens at the
/// hinge side instead, still a crack [design, #8227].
fn leaf_hinge_free(frame: &DoorFrame) -> (Vec3, Vec3) {
    let u = frame.u();
    let o = frame.origin;
    let hw = frame.half_width;
    let hinge = nvf_play::space::to_bevy([o[0] + u[0] * hw, o[1] + u[1] * hw, o[2]]);
    let free = nvf_play::space::to_bevy([o[0] - u[0] * hw, o[1] - u[1] * hw, o[2]]);
    (hinge, free)
}

/// The approach direction in Bevy space: against the frame's front normal
/// `n` (the side arrivals stand on), as a difference of converted points.
fn leaf_approach(frame: &DoorFrame) -> Vec3 {
    let o = frame.origin;
    -(nvf_play::space::to_bevy([o[0] + frame.n[0], o[1] + frame.n[1], o[2]]) - nvf_play::space::to_bevy(o))
}

/// The sign of the swing about the vertical through the hinge
/// ([`leaf_hinge_free`]) that moves the free edge toward the approach side:
/// the sign for which the RotY velocity at the free edge, `Y × (free − hinge)`,
/// has a positive dot with [`leaf_approach`]. Computed from the frame, not
/// assumed, so the choice follows either orientation of it [design, #8227].
fn leaf_sign(frame: &DoorFrame) -> f32 {
    let (hinge, free) = leaf_hinge_free(frame);
    if Vec3::Y.cross(free - hinge).dot(leaf_approach(frame)) < 0.0 { -1.0 } else { 1.0 }
}

/// `rest` turned `angle` about the vertical line through `hinge` (Bevy
/// space): `H + R·(rest − H)` for the translation, `R·rest.rotation` for the
/// rotation, the scale unchanged. At angle 0, `rest` exactly.
fn leaf_transform(rest: Transform, hinge: Vec3, angle: f32) -> Transform {
    if angle == 0.0 {
        return rest;
    }
    let r = Quat::from_rotation_y(angle);
    Transform {
        translation: hinge + r * (rest.translation - hinge),
        rotation: r * rest.rotation,
        scale: rest.scale,
    }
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

/// On the root of a drawn load door whose model has no "Open"/"Close"
/// sequences, drawn with its node hierarchy only while the seamless-doors
/// `FadeAjar` transition is on (world.rs) so [`ajar_leaf_pose`] can swing the
/// whole root a little while a crossing takes it [design, #8227].
///
/// The swing is taken from the crossing's own frame at pose time
/// (`crossing.link.near`, already correct in the current place): spawn knows
/// the placement but has no front point to build a frame from, and needs
/// none. Which frame edge is the hinge is a guess (the `+u()` edge; see
/// [`leaf_hinge_free`]). Cosmetic only: the root transform moves while a
/// crossing takes the door and is put back after, its collision and the
/// simulation are untouched, and it is never in `nvf_play::doors::Doors`. A
/// leaf door already drawn static when the player picks FadeAjar keeps the
/// static mesh until its cell streams in again, as an [`AjarRig`] does (the
/// flag is read at spawn).
#[derive(Component)]
pub struct AjarLeaf {
    pub form_id: u32,
    /// The root's transform as spawned, restored whenever no crossing of
    /// this door is under way.
    rest: Transform,
    /// The signed angle last applied (`None`: not posed yet).
    shown: Option<f32>,
    /// This crossing's log line has gone out.
    announced: bool,
}

impl AjarLeaf {
    pub fn new(form_id: u32, rest: Transform) -> AjarLeaf {
        AjarLeaf { form_id, rest, shown: None, announced: false }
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

/// Swing the load door a crossing takes a little open, when its model has no
/// "Open"/"Close" sequences to pose [design, #8227]: its root turns about the
/// vertical through its frame's hinge edge ([`leaf_hinge_free`]) by
/// its signed [`leaf_angle`] ([`leaf_sign`]), the frame taken from the
/// crossing itself (`link.near`, already correct in the place left; spawn
/// has no front point to build one from, and needs none — [`AjarLeaf`]).
/// Before and after, and for every other load door, the root is at its rest
/// transform exactly. The door's open state, bodies and the simulation are
/// untouched (an [`AjarLeaf`] is in no `Doors`); a sibling of [`ajar_pose`]
/// rather than part of it, as the two pose different entities' transforms.
/// Once a crossing, as the door first moves, the `seamless: door … opens a
/// little` line, as [`ajar_pose`] logs; no `DoorSound` — there is no sequence
/// sound key to name, and the activation already played the DOOR record's
/// open sound (see [`ajar_pose`]).
pub fn ajar_leaf_pose(staged: Option<Res<Staged>>, time: Res<Time<Real>>, mut leaves: Query<(&mut AjarLeaf, &mut Transform)>) {
    let now = time.elapsed_secs();
    let staged = staged.as_deref();
    let ajar = staged.and_then(|s| s.ajar(now));
    let swing = match (ajar, staged.and_then(|s| s.crossing.as_ref())) {
        (Some(a), Some(c)) if c.link.door == a.door => Some((leaf_hinge_free(&c.link.near).0, leaf_sign(&c.link.near))),
        _ => None,
    };
    for (mut leaf, mut transform) in &mut leaves {
        let here = ajar.filter(|a| a.door == leaf.form_id);
        if here.is_none() {
            leaf.announced = false;
        }
        if here.is_some_and(|a| a.progress > 0.0) && !leaf.announced {
            leaf.announced = true;
            info!("seamless: door 0x{:08X} opens a little", leaf.form_id);
        }
        let want = match (here, swing) {
            (Some(a), Some((_, sign))) => sign * leaf_angle(a.progress),
            _ => 0.0,
        };
        if leaf.shown == Some(want) {
            continue;
        }
        *transform = match (swing, want) {
            (Some((hinge, _)), angle) if angle != 0.0 => leaf_transform(leaf.rest, hinge, angle),
            _ => leaf.rest,
        };
        leaf.shown = Some(want);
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

    fn leaf_frame(n: [f32; 2]) -> DoorFrame {
        DoorFrame { origin: [100.0, 200.0, 10.0], n, half_width: 40.0, height: 90.0 }
    }

    #[test]
    fn leaf_angle_is_leaf_angle_of_the_progress_clamped() {
        assert_eq!(leaf_angle(0.0), 0.0);
        assert_eq!(leaf_angle(0.5), LEAF_ANGLE * 0.5);
        assert_eq!(leaf_angle(1.0), LEAF_ANGLE);
        assert_eq!(leaf_angle(3.0), LEAF_ANGLE);
        assert_eq!(leaf_angle(-1.0), 0.0);
        assert_eq!(leaf_angle(f32::NAN), 0.0);
    }

    #[test]
    fn leaf_swing_moves_the_free_edge_toward_the_approach_side() {
        for n in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
            let frame = leaf_frame(n);
            let (hinge, free) = leaf_hinge_free(&frame);
            let angle = leaf_sign(&frame) * leaf_angle(1.0);
            assert_eq!(angle.abs(), LEAF_ANGLE, "{n:?}");
            // The hinge edge itself does not move.
            let at_hinge = leaf_transform(Transform::from_translation(hinge), hinge, angle);
            assert_eq!(at_hinge.translation, hinge, "{n:?}");
            // The free edge moves toward the approach side, by the chord's
            // approach component: 2·half_width·sin(|angle|).
            let moved = leaf_transform(Transform::from_translation(free), hinge, angle);
            let along = (moved.translation - free).dot(leaf_approach(&frame).normalize());
            let want = 2.0 * frame.half_width * angle.abs().sin();
            assert!(along > 0.0, "{n:?}: free edge moves {along} along the approach");
            assert!((along - want).abs() < 1e-3, "{n:?}: {along} vs {want}");
        }
    }

    #[test]
    fn leaf_transform_at_rest_is_the_rest_transform() {
        let rest = Transform { translation: Vec3::new(1.0, 2.0, 3.0), rotation: Quat::from_rotation_y(0.7), scale: Vec3::new(1.0, 2.0, 1.0) };
        let hinge = Vec3::new(9.0, 0.0, 9.0);
        let got = leaf_transform(rest, hinge, 0.0);
        assert_eq!(got.translation, rest.translation);
        assert_eq!(got.rotation, rest.rotation);
        assert_eq!(got.scale, rest.scale);
        let swung = leaf_transform(rest, hinge, 0.13);
        assert_eq!(swung.scale, rest.scale);
        let want = Quat::from_rotation_y(0.13) * rest.rotation;
        assert!(swung.rotation.dot(want).abs() > 1.0 - 1e-6);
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
