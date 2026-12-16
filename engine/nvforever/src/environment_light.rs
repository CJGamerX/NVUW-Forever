//! The views' environment light (#6467 slice 1; docs/design/graphics-enhanced.md §3.29)
//! [design]: which (diffuse, specular) pair of cubes Bevy's `EnvironmentMapLight` holds on each
//! view and light probe, and at what intensity. NVForever's own rendering: the original draws
//! no image-based light and no ambient reflection (docs/design/layer3.md); nothing here
//! describes it.
//!
//! - **The table** ([`table`]): for a view, by the run's lighting, the view's kind, the run's
//!   rows and whether the mount has a reflecting set ([`Key`]), the pairs it may hold in order
//!   of preference; the first one available in the frame is the one given, and an empty row
//!   means no light. The rows are what the writers of the light did between them before this
//!   module (physical_ibl.rs `update_physical_ibl`, nvf_assets reflection_cube.rs
//!   `attach_lights`, reflection_sky.rs's removal of an inherited light, scene_cube.rs's binds
//!   and fall-backs), written down as data, so slice 1 changes no picture:
//!   - with the display-value lighting the world camera holds the synthetic cube (black
//!     diffuse, the cube's specular) where reflections are on ([`Key::on`]), the scene capture
//!     in its place where the scene cube is installed, and nothing otherwise; a room probe
//!     holds its own cube; the water mirror, a scope's lens and the capture camera hold none;
//!   - under Physical lighting the world camera, the water mirror and a scope's lens hold the
//!     sky's diffuse and specular cubes (physical_ibl.rs); with reflections on the world
//!     camera's synthetic specular is paired beside the sky's diffuse once some fill of it is
//!     on the GPU (#5367, #6124, #6954); no room probe and no capture exist there;
//!   - a view with a cube of its own and no other part (the reflection field's camera A,
//!     nvf_assets pbr_field/reflect.rs) holds that cube in either lighting.
//! - **Intensity** ([`intensity`]): `light_unit()`, the synthetic cube's unit (nvf_assets
//!   `ReflectionCube`, "Units"), on every pair holding a cube's specular; the sky's own pair
//!   takes the visual preset's scale, bounded at 1 ([`view_ibl_intensity`]). A view's intensity
//!   is written only past a thousandth of it, or whenever it differs where the target is
//!   `light_unit()` itself ([`ibl_intensity_needs_write`]).
#![cfg_attr(not(test), allow(dead_code))]

use crate::sky::light_unit;

/// The run's lighting (graphics-enhanced.md §3.25), fixed at the start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Lighting {
    /// The display-value lighting, the default.
    Display,
    /// The Physical lighting row.
    Physical,
}

/// What a view is to the table (module notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ViewKind {
    /// The world camera (`FlyCam`).
    World,
    /// A 3D scope's lens camera (scope_view.rs `LensCamera`).
    Scope,
    /// The water mirror's camera (reflection.rs `ReflectionCamera`).
    WaterMirror,
    /// The scene cube's capture camera (scene_cube.rs `SceneCubeCamera`).
    SceneCapture,
    /// A room's light probe (reflection_sky/room_probes.rs `RoomProbe`).
    RoomProbe,
    /// Any other entity with a reflection cube of its own (the reflection field's camera A).
    OwnCube,
}

/// The run's rows the table reads, fixed at the start (main.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Rows {
    /// Reflections on authored materials not Off.
    pub reflections: bool,
    /// Authored materials on.
    pub authored: bool,
    /// The scene cube installed (scene_cube.rs `run_mode` some: the row's Scene or the
    /// developer aid).
    pub scene: bool,
}

/// One row's key (module notes, "The table").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub lighting: Lighting,
    pub view: ViewKind,
    pub rows: Rows,
    /// The mount has an authored set with an `_orm` (nvf_assets
    /// `authored::mount_has_reflecting_sets`), fixed at the start.
    pub reflecting_sets: bool,
}

impl Key {
    /// Reflections on: both rows and a reflecting set in the mount, the case in which the world
    /// camera gets a synthetic cube in either lighting (reflection_sky.rs `run_switch` and
    /// `decide`).
    pub(crate) fn on(&self) -> bool {
        self.rows.reflections && self.rows.authored && self.reflecting_sets
    }
}

/// A light's diffuse cube.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Diffuse {
    /// The synthetic pair's black 1x1 cube (nvf_assets `ReflectionCube::diffuse`): the ambient
    /// stays the game's flat colour.
    Black,
    /// The sky's diffuse cube (physical_ibl.rs).
    Sky,
}

/// A light's specular cube.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Specular {
    /// The sky's specular cube (physical_ibl.rs).
    Sky,
    /// The view's own synthetic cube (nvf_assets `ReflectionCube::specular`; reflection_sky.rs
    /// fills the world camera's and the room probes').
    Analytic,
    /// The scene capture's shown cube (scene_cube.rs).
    Captured,
}

/// A (diffuse, specular) pair.
pub(crate) type Pair = (Diffuse, Specular);

/// The pairs a view may hold, in order of preference (module notes, "The table"); empty: no
/// light.
pub(crate) fn table(key: Key) -> &'static [Pair] {
    use Diffuse::{Black, Sky};
    use Lighting::{Display, Physical};
    use ViewKind::*;
    let on = key.on();
    match (key.lighting, key.view) {
        (_, OwnCube) => &[(Black, Specular::Analytic)],
        (Display, World) if !on => &[],
        (Display, World) if key.rows.scene => &[(Black, Specular::Captured), (Black, Specular::Analytic)],
        (Display, World) => &[(Black, Specular::Analytic)],
        (Display, RoomProbe) if on => &[(Black, Specular::Analytic)],
        (Display, RoomProbe | Scope | WaterMirror | SceneCapture) => &[],
        // The last pair holds only before the sky's first rebuild, which the first frame makes.
        (Physical, World) if on => &[(Sky, Specular::Analytic), (Sky, Specular::Sky), (Black, Specular::Analytic)],
        (Physical, World | Scope | WaterMirror) => &[(Sky, Specular::Sky)],
        // Neither exists under Physical lighting (reflection_sky.rs `produce`, scene_cube.rs
        // `run_mode`).
        (Physical, SceneCapture | RoomProbe) => &[],
    }
}

/// The intensity of `pair` and whether it is exact ([`view_ibl_intensity`]): the sky's own pair
/// takes the visual preset's `scale`, every pair holding a cube's specular `light_unit()`.
pub(crate) fn intensity(pair: Pair, scale: f32) -> (f32, bool) {
    view_ibl_intensity(scale, pair != (Diffuse::Sky, Specular::Sky))
}

/// The intensity of a view's environment map light, and whether it is exact (the
/// unscaled `light_unit()`, for [`ibl_intensity_needs_write`]). A view whose reflection cube is
/// paired keeps `light_unit()`, the cube's own unit (nvf_assets `ReflectionCube`, "Units"): the
/// visual preset's `sky`/`ambient` scale is not applied to it, so the cube's reflections keep
/// their calibration (review of #6124). Bevy's `EnvironmentMapLight` has one intensity for its
/// diffuse and specular maps, so on that view the sky's diffuse cube stays unscaled too. Every
/// other view takes the preset's scale, but no more than [`UNPAIRED_IBL_SCALE_MAX`]: a preset
/// may dim the sky's light there, never raise it past what a paired view holds [design].
pub(crate) fn view_ibl_intensity(scale: f32, paired: bool) -> (f32, bool) {
    let scale = if paired { 1.0 } else { scale.min(UNPAIRED_IBL_SCALE_MAX) };
    if scale == 1.0 {
        (light_unit(), true)
    } else {
        (light_unit() * scale, false)
    }
}

/// The most a visual preset's `sky × ambient` scale (physical_ibl.rs `ibl_preset_scale`, up to
/// 4) raises the sky's image-based light on a view without a paired reflection cube: 1, the
/// unit a paired view keeps under every preset ([`view_ibl_intensity`]). Without a material
/// pack (or without one with `_orm` sets) no cube pairs, and under Physical lighting this light
/// is the whole fill on every surface, with no pack occlusion map to hold it back: a scale
/// of 2 to 4 there flattens the sun's shading under a bright fill, the likely amplifier of
/// the blow-out in #7711's picture taken under a visual preset [hypothesis]. Holding it at
/// the paired unit means no view is lit brighter by the sky's light without a pack than with
/// one; a preset's darker fill still applies [design].
///
/// The bound holds on every unpaired view, not only in runs without a pack [design]. Only the
/// world camera (`FlyCam`) is ever given a cube (reflection_sky.rs `decide`), and it pairs
/// only with Reflections on authored materials and Authored materials both on, an authored
/// (`_orm`) set in the mount, the reflection pairing installed, and the cube's first fill on
/// the GPU ([`table`]). So the bound also applies to a player with a pack who turns
/// either row off, or whose pack has no `_orm` sets (the world camera then unpaired), and
/// always to the water reflection camera (reflection.rs `ReflectionCamera`) and a 3D scope's
/// lens camera (scope_view.rs `LensCamera`), which never carry a cube. Before the bound those
/// views took a brightening preset's scale up to 4; for the reflection and lens cameras beside
/// a paired world camera that lit them brighter than the main view they sit in, a mismatch
/// the bound removes.
pub(crate) const UNPAIRED_IBL_SCALE_MAX: f32 = 1.0;

/// Relative change of the environment map's intensity below which it is not written again
/// (a write marks the view's `EnvironmentMapLight` changed): a thousandth, far below what
/// shows. The intensity is about `light_unit()` (~1,000), so the absolute 1e-3 it had was a
/// write on nearly every frame a visual preset's lighting blend moved [design].
pub(crate) const IBL_INTENSITY_STEP: f32 = 1e-3;

/// Whether the view's environment map intensity `current` is to be set to `target`: when
/// `exact` (no visual preset scale: the target is `light_unit()` itself) whenever the two
/// differ, so Default always lands on the unscaled value bit for bit; otherwise when they
/// differ by more than [`IBL_INTENSITY_STEP`] of the larger.
pub(crate) fn ibl_intensity_needs_write(current: f32, target: f32, exact: bool) -> bool {
    if exact || !current.is_finite() || !target.is_finite() {
        return current != target;
    }
    (current - target).abs() > IBL_INTENSITY_STEP * current.abs().max(target.abs())
}

#[cfg(test)]
mod tests;
