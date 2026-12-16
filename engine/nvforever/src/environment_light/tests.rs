use super::*;

const LIGHTINGS: [Lighting; 2] = [Lighting::Display, Lighting::Physical];
const VIEWS: [ViewKind; 6] = [ViewKind::World, ViewKind::Scope, ViewKind::WaterMirror, ViewKind::SceneCapture, ViewKind::RoomProbe, ViewKind::OwnCube];

/// Every key: 2 lightings x 6 views x 2^3 rows x 2 (a reflecting set or not).
fn all_keys() -> Vec<Key> {
    let mut keys = Vec::new();
    for lighting in LIGHTINGS {
        for view in VIEWS {
            for bits in 0..16u8 {
                let rows = Rows { reflections: bits & 1 != 0, authored: bits & 2 != 0, scene: bits & 4 != 0 };
                keys.push(Key { lighting, view, rows, reflecting_sets: bits & 8 != 0 });
            }
        }
    }
    keys
}

/// The table as the slice's plan writes it down (graphics-enhanced.md §3.29), row by row: the
/// lighting (none: both), the views, the condition on (`on`, `scene`) and the pairs.
type Row = (Option<Lighting>, &'static [ViewKind], fn(bool, bool) -> bool, &'static [Pair]);

fn written_rows() -> [Row; 11] {
    use Diffuse::{Black, Sky};
    use Lighting::{Display, Physical};
    use ViewKind::*;
    [
        (Some(Display), &[World], |on, _| !on, &[]),
        (Some(Display), &[World], |on, scene| on && !scene, &[(Black, Specular::Analytic)]),
        (Some(Display), &[World], |on, scene| on && scene, &[(Black, Specular::Captured), (Black, Specular::Analytic)]),
        (Some(Display), &[Scope, WaterMirror, SceneCapture], |_, _| true, &[]),
        (Some(Display), &[RoomProbe], |on, _| on, &[(Black, Specular::Analytic)]),
        (Some(Display), &[RoomProbe], |on, _| !on, &[]),
        (Some(Physical), &[World], |on, _| on, &[(Sky, Specular::Analytic), (Sky, Specular::Sky), (Black, Specular::Analytic)]),
        (Some(Physical), &[World], |on, _| !on, &[(Sky, Specular::Sky)]),
        (Some(Physical), &[Scope, WaterMirror], |_, _| true, &[(Sky, Specular::Sky)]),
        (Some(Physical), &[SceneCapture, RoomProbe], |_, _| true, &[]),
        (None, &[OwnCube], |_, _| true, &[(Black, Specular::Analytic)]),
    ]
}

/// Every key falls under exactly one written row, and the table gives that row's pairs.
#[test]
fn the_table_is_the_written_rows_over_every_key() {
    let rows = written_rows();
    let keys = all_keys();
    assert_eq!(keys.len(), 2 * 6 * 8 * 2);
    for key in keys {
        let on = key.rows.reflections && key.rows.authored && key.reflecting_sets;
        assert_eq!(key.on(), on, "{key:?}");
        let matching: Vec<&Row> = rows
            .iter()
            .filter(|(lighting, views, condition, _)| lighting.is_none_or(|l| l == key.lighting) && views.contains(&key.view) && condition(on, key.rows.scene))
            .collect();
        assert_eq!(matching.len(), 1, "one written row for {key:?}");
        assert_eq!(table(key), matching[0].3, "{key:?}");
    }
}

/// Reflections off (a row off or no reflecting set in the mount), the world camera never holds
/// a cube's specular, in either lighting: what main did with no cube made (reflection_sky.rs
/// `decide`).
#[test]
fn no_cube_on_the_world_camera_without_reflections_on() {
    for key in all_keys().into_iter().filter(|k| k.view == ViewKind::World && !k.on()) {
        assert!(table(key).iter().all(|(_, s)| *s == Specular::Sky), "{key:?}: {:?}", table(key));
    }
}

/// Under Physical lighting the world camera's black pair comes only after the sky's own pair,
/// which needs nothing but the sky's cubes: the synthetic pair never takes the place of the
/// sky's diffuse light while the sky has published it.
#[test]
fn the_physical_world_camera_never_prefers_black_to_the_sky() {
    for key in all_keys().into_iter().filter(|k| k.lighting == Lighting::Physical && k.view == ViewKind::World) {
        let pairs = table(key);
        let sky = pairs.iter().position(|p| *p == (Diffuse::Sky, Specular::Sky)).expect("the sky's pair");
        for (i, (diffuse, _)) in pairs.iter().enumerate() {
            if *diffuse == Diffuse::Black {
                assert!(i > sky, "{key:?}: {pairs:?}");
            }
        }
    }
}

/// Only the sky's own pair takes the preset's scale; every pair holding a cube's specular keeps
/// the unit, exactly.
#[test]
fn every_pair_but_the_skys_own_keeps_the_unit() {
    let unit = light_unit();
    for scale in [0.0, 0.6, 1.0, 2.0] {
        for pair in [(Diffuse::Sky, Specular::Analytic), (Diffuse::Black, Specular::Analytic), (Diffuse::Black, Specular::Captured)] {
            assert_eq!(intensity(pair, scale), (unit, true), "{pair:?} {scale}");
        }
    }
    assert_eq!(intensity((Diffuse::Sky, Specular::Sky), 0.6), (unit * 0.6, false));
    assert_eq!(intensity((Diffuse::Sky, Specular::Sky), 2.0), (unit, true));
}

/// Review of #6124: a view whose reflection cube is paired keeps the cube's unit intensity
/// under any visual preset; an unpaired view takes the preset's scale where it dims, and
/// is held at the unit where it would brighten ([`UNPAIRED_IBL_SCALE_MAX`]: no view is lit
/// brighter by the sky without a pack than with one). With the default preset (scale 1)
/// both are the unit, exactly.
#[test]
fn a_paired_view_keeps_the_unit_intensity_and_an_unpaired_one_takes_a_dimming_preset_scale() {
    let unit = light_unit();
    assert_eq!(view_ibl_intensity(1.0, false), (unit, true));
    assert_eq!(view_ibl_intensity(1.0, true), (unit, true));
    assert_eq!(view_ibl_intensity(1.5, true), (unit, true));
    assert_eq!(view_ibl_intensity(0.0, true), (unit, true));
    assert_eq!(view_ibl_intensity(0.6, false), (unit * 0.6, false));
    assert_eq!(view_ibl_intensity(0.0, false), (0.0, false));
    // A brightening preset (sky × ambient up to 4, physical_ibl.rs `ibl_preset_scale`) without
    // a paired cube: held at the paired view's unit, exactly.
    for scale in [1.0001, 1.5, 4.0] {
        assert_eq!(view_ibl_intensity(scale, false), (unit, true), "{scale}");
        assert!(view_ibl_intensity(scale, false).0 <= view_ibl_intensity(scale, true).0);
    }
}

/// A visual preset's blend moves the intensity a little each step: written only past a
/// thousandth of it, while Default (no scale) always lands on the unscaled value exactly.
#[test]
fn ibl_intensity_writes_on_a_relative_step_and_lands_exactly_on_default() {
    let unit = light_unit();
    assert!(unit > 100.0, "{unit}");
    // Default: any difference is written, none is not.
    assert!(!ibl_intensity_needs_write(unit, unit, true));
    assert!(ibl_intensity_needs_write(unit * 1.0001, unit, true));
    assert!(ibl_intensity_needs_write(unit * 0.5, unit, true));
    // Scaled: a creep of a ten-thousandth (≈0.1 at ~1,000, over the old absolute 1e-3) is not
    // written; a step past a thousandth is, up or down.
    let scaled = unit * 0.8;
    assert!(!ibl_intensity_needs_write(scaled, scaled * 1.0001, false));
    assert!(!ibl_intensity_needs_write(scaled, scaled * 0.9999, false));
    assert!(ibl_intensity_needs_write(scaled, scaled * 1.002, false));
    assert!(ibl_intensity_needs_write(scaled, scaled * 0.998, false));
    // To and from zero (a preset's 0) is a change; zero to zero is not.
    assert!(ibl_intensity_needs_write(scaled, 0.0, false));
    assert!(ibl_intensity_needs_write(0.0, scaled, false));
    assert!(!ibl_intensity_needs_write(0.0, 0.0, false));
    // A value that is not finite is always replaced.
    assert!(ibl_intensity_needs_write(f32::NAN, scaled, false));
    assert!(ibl_intensity_needs_write(f32::NAN, unit, true));
}

