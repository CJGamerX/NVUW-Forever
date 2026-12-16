//! #8261's siblings: the NIF main pass takes every screen derivative of the fragment's position
//! of the camera-relative rebuild (bevy_pbr `pbr_fragment.wesl`
//! `parallax_camera_relative_position`; nif_material.wesl `camera_p` and `soft_fade`), not of the
//! absolute f32 `in.world_position`. Composed through Bevy's cache and validated with Naga
//! (support/mod.rs), against the same file with those lines put back as they were:
//!
//! - a variant that takes none of these derivatives composes exactly the text it composed before
//!   (the rebuild, its import and every fed site are behind `@if`s; nvf-assets
//!   `position_derivatives_are_camera_relative` checks the gates over every def combination);
//! - a variant that does takes the rebuild among `nif_fragment`'s own top-level statements
//!   (uniform control flow, before any discard), or twice in `soft_fade` for the soft
//!   intersections' two facings; the anti-tiled landscape's coordinate change comes from the
//!   rebuild's derivatives through terrain_pbr.wesl `terrain_footprint_from_derivatives`.
//!
//! The mesh-to-terrain blend variant (`MESH_TERRAIN_BLEND`) is composed by nvforever
//! mesh_blend_shader_tests.rs, which has the blend's own bindings; the skin curvature's
//! fallback needs a mesh without `VERTEX_UVS_B`, which this harness always gives.

mod support;
use support::{Compiled, Compiler};

const NIF: &str = "nvf_assets/nif_material.wesl";
const REBUILD: &str = "parallax_camera_relative_position";

fn nif_source() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("nvf-assets/src/nif_material.wesl");
    std::fs::read_to_string(path).expect("the NIF shader").replace("\r\n", "\n")
}

/// `source` with every derivative of the position taken of the absolute `in.world_position`
/// again, as before #8261's siblings (comments aside, which composing drops).
fn before_the_rebuild(source: &str) -> String {
    let mut out = source.to_owned();
    let mut swap = |from: &str, to: &str| {
        assert_eq!(out.matches(from).count(), 1, "{from}");
        out = out.replacen(from, to, 1);
    };
    swap("    render::view_transformations::depth_ndc_to_view_z,\n", "    render::view_transformations::{position_ndc_to_world, depth_ndc_to_view_z},\n");
    swap(
        "    return (fc - view.main_pass_viewport.xy) / view.main_pass_viewport.zw;\n}\n",
        "    return (fc - view.main_pass_viewport.xy) / view.main_pass_viewport.zw;\n}\n@if(!PREPASS_PIPELINE) fn frag_coord_to_ndc(fc: vec4<f32>) -> vec3<f32> {\n    let uv = frag_coord_to_uv(fc.xy);\n    return vec3(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), fc.z);\n}\n",
    );
    swap(
        "let scene = parallax_camera_relative_position(vec4(frag_coord.xy, max(depth, 1e-7), 1.0));",
        "let scene = position_ndc_to_world(frag_coord_to_ndc(vec4(frag_coord.xy, max(depth, 1e-7), 1.0)));",
    );
    swap("    @if(!PREPASS_PIPELINE && NVF_SOFT_FADE && DEPTH_PREPASS) let own = parallax_camera_relative_position(frag_coord);\n", "");
    swap("let own_n = cross(dpdx(own), dpdy(own));", "let own_n = cross(dpdx(world_pos), dpdy(world_pos));");
    swap("import nvf_assets::terrain_pbr::{terrain_footprint_from_derivatives, terrain_pbr_standard};", "import nvf_assets::terrain_pbr::{terrain_footprint, terrain_pbr_standard};");
    swap(
        "terrain_footprint_from_derivatives(in.world_position, dpdx(camera_p), dpdy(camera_p), nif_surface",
        "terrain_footprint(in.world_position, nif_surface",
    );
    // The import and the rebuild: whole lines.
    let mut kept: Vec<&str> = Vec::new();
    let mut cut = 0;
    for line in out.split_inclusive('\n') {
        let code = line.trim_start();
        let gated = code.starts_with("@if(");
        if gated && (code.contains("import bevy_pbr::render::pbr_fragment::parallax_camera_relative_position;") || code.contains("let camera_p = ")) {
            cut += 1;
        } else {
            kept.push(line);
        }
    }
    assert_eq!(cut, 2, "the import and the rebuild");
    let out = kept.concat().replace("camera_p)", "in.world_position.xyz)");
    for line in out.lines().filter(|l| !l.trim_start().starts_with("//")) {
        assert!(!line.contains(REBUILD) && !line.contains("camera_p"), "left in: {line}");
    }
    out
}

/// The composed WGSL's top-level items, each whole, sorted (rt_spike.rs: two shader caches can
/// compose the same source with its items in different orders).
fn items(wgsl: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut item, mut depth) = (String::new(), 0i32);
    for line in wgsl.lines() {
        if line.trim().is_empty() && depth == 0 {
            continue;
        }
        item.push_str(line);
        item.push('\n');
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        let t = line.trim_end();
        if depth == 0 && (t.ends_with(';') || t.ends_with('}')) {
            out.push(std::mem::take(&mut item));
        }
    }
    assert!(item.trim().is_empty() && depth == 0, "the composed text ends inside an item: {item}");
    out.sort();
    out
}

/// How many times `caller` calls the rebuild among its own top-level statements (not inside a
/// branch or a loop).
fn top_level_rebuilds(compiled: &Compiled, caller: &str) -> usize {
    let named = |name: Option<&String>, needle: &str| name.is_some_and(|n| n.contains(needle));
    let found: Vec<_> = compiled.module.functions.iter().filter(|(_, f)| named(f.name.as_ref(), caller)).collect();
    assert_eq!(found.len(), 1, "{caller}: one function of that name");
    let (_, function) = found[0];
    function
        .body
        .iter()
        .filter(|statement| {
            matches!(statement, naga::Statement::Call { function, .. }
                if named(compiled.module.functions[*function].name.as_ref(), REBUILD))
        })
        .count()
}

/// The main pass's view def (blended_discard.rs `VIEW`) and an alpha blend, for the soft fade.
const SOFT: [&str; 5] = ["VIEW_TRANSMISSION_TEXTURE", "BLEND_ALPHA", "NVF_SOFT_FADE", "DEPTH_PREPASS", "DISTANCE_FOG"];

/// The compilers: 0 the display-value light, 1 with the RT hooks (the RTGI volume's), 2 the
/// skin, eye, hair and outfit shading on Physical lighting (sss.rs).
fn compiler(kind: u8) -> Compiler {
    match kind {
        0 => Compiler::with_ambient_occlusion_hook(),
        1 => Compiler::with_rt_shadows_hook(),
        _ => Compiler::with_sss(true),
    }
}

/// The variants that take none of these derivatives.
const UNCHANGED: [(u8, &[&str]); 10] = [
    (0, &[]),
    (0, &["MAY_DISCARD"]),
    (0, &["FIRST_PERSON_DEPTH", "SHADE_LIGHT"]),
    (0, &["NVF_AMBIENT_OCCLUSION"]),
    (0, &["ENVIRONMENT_MAP", "NVF_PBR_REFLECT"]),
    // A soft shape without the depth prepass, and a blended one with it but no soft distance.
    (0, &["VIEW_TRANSMISSION_TEXTURE", "BLEND_ALPHA", "NVF_SOFT_FADE", "DISTANCE_FOG"]),
    (0, &["VIEW_TRANSMISSION_TEXTURE", "BLEND_ALPHA", "DEPTH_PREPASS", "DISTANCE_FOG"]),
    (1, &["NVF_RT_SHADOWS"]),
    (2, &["NVF_PHYSICAL_PBR"]),
    (2, &["NVF_PHYSICAL_PBR", "FIRST_PERSON_DEPTH", "SHADE_LIGHT"]),
];

/// The variants that take them: (compiler, defs, rebuilds at nif_fragment's top level, in
/// soft_fade's).
const CHANGED: [(u8, &[&str], usize, usize); 8] = [
    // The landscape's own NIF materials with anti-tiling (nvf-assets terrain_sampling.rs
    // `anti_tiling_defs`): the footprint from the rebuild's derivatives.
    (0, &["TERRAIN_ANTI_TILING"], 1, 0),
    (1, &["NVF_RTGI_VOLUME"], 1, 0),
    (1, &["NVF_RTGI_VOLUME", "NVF_AMBIENT_OCCLUSION", "NVF_RT_SHADOWS"], 1, 0),
    (0, &SOFT, 0, 2),
    (2, &["NVF_SKIN_SSS", "NVF_PHYSICAL_PBR"], 1, 0),
    (2, &["NVF_EYE", "STANDARD_MATERIAL_CLEARCOAT", "NVF_PHYSICAL_PBR"], 1, 0),
    (2, &["NVF_HAIR", "NVF_PHYSICAL_PBR", "VERTEX_UVS", "VERTEX_UVS_A", "STANDARD_MATERIAL_BASE_COLOR_TEXTURE"], 1, 0),
    (2, &["NVF_OUTFIT", "NVF_PHYSICAL_PBR", "VERTEX_UVS", "VERTEX_UVS_A", "STANDARD_MATERIAL_BASE_COLOR_TEXTURE", "FIRST_PERSON_DEPTH", "SHADE_LIGHT"], 1, 0),
];

fn now_and_then(kind: u8, extra: &[&'static str], before: &str) -> (std::sync::Arc<Compiled>, std::sync::Arc<Compiled>) {
    let now = compiler(kind).compile(NIF, extra);
    let mut then = compiler(kind);
    then.register(NIF, before.to_owned());
    (now, then.compile(NIF, extra))
}

#[test]
fn a_variant_without_these_derivatives_composes_the_text_it_did() {
    let before = before_the_rebuild(&nif_source());
    for (kind, extra) in UNCHANGED {
        let (now, then) = now_and_then(kind, extra, &before);
        assert_eq!(now.wgsl.len(), then.wgsl.len(), "{extra:?}: the composed text's length");
        let (now, then) = (items(&now.wgsl), items(&then.wgsl));
        assert!(now.len() > 100, "{extra:?}: {} items: the split found the declarations", now.len());
        if let Some(item) = now.iter().find(|i| !then.contains(i)) {
            panic!("{extra:?}: composed now but not before the rebuild:\n{item}");
        }
        assert!(now == then, "{extra:?}: the composed items differ");
    }
}

#[test]
fn a_variant_with_them_takes_the_rebuild_at_the_top_level() {
    let before = before_the_rebuild(&nif_source());
    for (kind, extra, in_fragment, in_soft_fade) in CHANGED {
        let (now, then) = now_and_then(kind, extra, &before);
        assert!(items(&now.wgsl) != items(&then.wgsl), "{extra:?}: the rebuild changes the composed text");
        assert_eq!(top_level_rebuilds(&now, "nif_fragment"), in_fragment, "{extra:?}: nif_fragment's rebuild");
        assert_eq!(top_level_rebuilds(&now, "soft_fade"), in_soft_fade, "{extra:?}: soft_fade's rebuilds");
        assert_eq!(top_level_rebuilds(&then, "nif_fragment"), 0, "{extra:?}: none before");
    }
}
