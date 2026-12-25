//! JIP's ReadArrayFromFile on a file written the way its page shows and Food Scraps'
//! config files do (#2275): tabs between values, `$` strings, `@File:XXXXXX` forms, `;`
//! comments. A synthetic plugin and a made-up file (no game data).

mod common;

use common::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::game::{Game, GameConfig};
use fnv_game::GameData;
use fnv_script::vm::XVal;
use fnv_script::FunctionTable;
use fnv_sim::{FormStore, RefTable, SimConfig, World};
use serde_json::Value as Json;

/// The file readers' roots are process-wide: one test at a time sets them.
static ROOTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn read_array_from_file_takes_strings_forms_and_skips_comments() {
    use fnv_game::mod_files::{set_roots, Roots};
    let _roots = ROOTS.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nvf-array-file-{}", std::process::id()));
    let root = dir.join("w").join("GameRoot");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(
        root.join("scraps.txt"),
        "; [form]\t[item]\t[chance]\t\t; Item Name\r\n\r\n; ====\r\n; @AF.esm:000801\t\t$milk\t\t40\r\n@AF.esm:000800\t$tincan\t\t; Can\r\n@af.esm:000801\t\t@AF.esm:000800\t50\t; Other\r\n@NotLoaded.esp:000123\t$soda\t7\r\n",
    )
    .unwrap();
    set_roots(Roots { read: vec![dir.join("data")], write: Some(dir.join("w")), ..Roots::default() });

    let glob = |fid: u32, edid: &str| record(b"GLOB", 0, fid, &[sub(b"EDID", z(edid)), sub(b"FNAM", vec![b'f']), sub(b"FLTV", 0f32.to_le_bytes().to_vec())]);
    let bytes = [tes4(), top(b"GLOB", &[glob(0x800, "AFOne"), glob(0x801, "AFTwo")].concat())].concat();
    let plugins = vec![Plugin::parse(&bytes, "AF.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let schema = Schema::load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/fnv")).unwrap();
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/script/functions.json");
    let j: Json = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let (forms, refs) = (FormStore::build(&lo, &schema), RefTable::build(&lo, &schema));
    let data = GameData::build(&lo, &schema, FunctionTable::load(&p).unwrap(), &j, &refs);
    let mut g = Game::new(&data, World::new(&forms, &refs, SimConfig::default()), GameConfig::default());
    let ask = |g: &mut Game, expr: &str| {
        g.run_query(&format!("array_var a\nBegin Function {{ }}\nlet a := ReadArrayFromFile \"scraps.txt\"\nSetFunctionValue ({expr})\nEnd\n"), Default::default()).unwrap()
    };
    // Two rows; columns first: form, item, chance.
    assert_eq!(ask(&mut g, "Ar_Size a[0]"), XVal::Num(3.0));
    assert_eq!(ask(&mut g, "a[0][0]"), XVal::Ref(0x800));
    assert_eq!(ask(&mut g, "a[0][1]"), XVal::Ref(0x801));
    assert_eq!(ask(&mut g, "a[1][0]"), XVal::Str("tincan".into()));
    assert_eq!(ask(&mut g, "a[1][1]"), XVal::Ref(0x800));
    assert_eq!(ask(&mut g, "a[2][0]"), XVal::Num(50.0));
    // A form of a file not loaded keeps its column, as the empty form.
    assert_eq!(ask(&mut g, "a[0][2]"), XVal::Ref(0));
    assert_eq!(ask(&mut g, "a[1][2]"), XVal::Str("soda".into()));
}

/// NVU-F local change 53: `@File:XXXXXX` names that plugin's own record past 255 plugins
/// too. From the 254th on they share FormID slot FD (local change 1); the load position
/// shifted into the top byte named another plugin's record (position 299 gave 0x2B,
/// `Pad043.esp`'s helmet here) or none, so a mod's row for the plugin did nothing.
#[test]
fn read_array_from_file_names_the_own_form_of_a_plugin_past_the_255th() {
    use fnv_game::mod_files::{set_roots, Roots};
    let _roots = ROOTS.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nvf-array-file-tail-{}", std::process::id()));
    let root = dir.join("w").join("GameRoot");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(
        root.join("helmets.txt"),
        "; [helmet]\t\t[texture]\r\n@Tail.esp:000800\t$tail.dds\r\n@TAIL.ESP:01000801\t$tail.dds\r\n@Near.esp:000800\t$near.dds\r\n@Pad043.esp:000800\t$pad.dds\r\n@Tail.esp:000999\t$none.dds\r\n",
    )
    .unwrap();
    set_roots(Roots { read: vec![dir.join("data")], write: Some(dir.join("w")), ..Roots::default() });

    // 300 plugins: the 254th (Near.esp, position 253) and the last (Tail.esp, 299) are of
    // the shared slot; Pad043.esp's helmet has the object ID Tail.esp's has.
    let helmet = |fid: u32, edid: &str| record(b"ARMO", 0, fid, &[sub(b"EDID", z(edid))]);
    let plugin = |name: String, records: &[(u32, &str)]| {
        let body: Vec<u8> = records.iter().flat_map(|&(fid, edid)| helmet(fid, edid)).collect();
        let bytes = if records.is_empty() { tes4() } else { [tes4(), top(b"ARMO", &body)].concat() };
        Plugin::parse(&bytes, name).unwrap()
    };
    let plugins: Vec<Plugin> = (0..300)
        .map(|i| match i {
            43 => plugin("Pad043.esp".into(), &[(0x800, "PadHelmet")]),
            253 => plugin("Near.esp".into(), &[(0x800, "NearHelmet")]),
            299 => plugin("Tail.esp".into(), &[(0x800, "TailHelmet"), (0x801, "TailVisor")]),
            _ => plugin(format!("Pad{i:03}.esp"), &[]),
        })
        .collect();
    let lo = LoadOrder::new(&plugins).unwrap();
    let schema = Schema::load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/fnv")).unwrap();
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/script/functions.json");
    let j: Json = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let (forms, refs) = (FormStore::build(&lo, &schema), RefTable::build(&lo, &schema));
    let data = GameData::build(&lo, &schema, FunctionTable::load(&p).unwrap(), &j, &refs);
    let form = |edid: &str| data.by_edid(edid).unwrap_or_else(|| panic!("{edid} is loaded")).0;
    let (tail, visor, near, pad) = (form("TailHelmet"), form("TailVisor"), form("NearHelmet"), form("PadHelmet"));
    assert_eq!((tail >> 24, visor >> 24, near >> 24), (0xFD, 0xFD, 0xFD), "they share slot FD: {tail:08X} {visor:08X} {near:08X}");
    assert_eq!(pad, 0x2B00_0800);
    let mut g = Game::new(&data, World::new(&forms, &refs, SimConfig::default()), GameConfig::default());
    let ask = |g: &mut Game, expr: &str| {
        g.run_query(&format!("array_var a\nBegin Function {{ }}\nlet a := ReadArrayFromFile \"helmets.txt\"\nSetFunctionValue ({expr})\nEnd\n"), Default::default()).unwrap()
    };
    assert_eq!(ask(&mut g, "Ar_Size a[0]"), XVal::Num(5.0));
    // Each row names its own plugin's helmet, by object ID (any case, a top byte left
    // out); an object ID the plugin has no record for is the empty form.
    assert_eq!(ask(&mut g, "a[0][0]"), XVal::Ref(tail));
    assert_eq!(ask(&mut g, "a[0][1]"), XVal::Ref(visor));
    assert_eq!(ask(&mut g, "a[0][2]"), XVal::Ref(near));
    assert_eq!(ask(&mut g, "a[0][3]"), XVal::Ref(pad));
    assert_eq!(ask(&mut g, "IsFormValid a[0][0]"), XVal::Num(1.0));
    assert_eq!(ask(&mut g, "GetEditorID a[0][0]"), XVal::Str("TailHelmet".into()));
    assert_eq!(ask(&mut g, "IsFormValid a[0][4]"), XVal::Num(0.0));
}
