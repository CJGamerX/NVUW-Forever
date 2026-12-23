//! Quick Loot's first take from a dead body's list (`Game::list_take_begins`) is the
//! activation the body's menu stands for: the OnActivate handlers hear the player activate
//! the target, ShowOff:OnPreActivate runs with it as the calling reference, and a
//! handler's 0 refuses the take. The function asks nothing of the target's kind, so a
//! container stands in for the body here (the simplest record). Own records and handlers.
use crate::common::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::{Game, GameConfig, GameData};
use fnv_script::{FunctionTable, vm::XVal};
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};

const CHEST_REF: u32 = 0xA21;

fn chest() -> (GameData, FormStore, RefTable) {
    let refr = record(b"REFR", 0, CHEST_REF, &[sub(b"EDID", z("OwnedListChestRef")), sub(b"NAME", 0xA20u32.to_le_bytes().to_vec()), sub(b"DATA", vec![0; 24])]);
    let cell = [record(b"CELL", 0, 0xA00, &[sub(b"DATA", vec![1])]), group(0xA00u32.to_le_bytes(), 6, &group(0xA00u32.to_le_bytes(), 9, &refr))].concat();
    let bytes = [
        tes4(),
        top(b"CONT", &record(b"CONT", 0, 0xA20, &[sub(b"EDID", z("OwnedListChest"))])),
        top(b"CELL", &group(0i32.to_le_bytes(), 2, &group(0i32.to_le_bytes(), 3, &cell))),
    ]
    .concat();
    let plugins = vec![Plugin::parse(&bytes, "OwnedListTake.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let schema = Schema::load_dir(root.join("fnv")).unwrap();
    let path = root.join("script/functions.json");
    let json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, FunctionTable::load(&path).unwrap(), &json, &refs);
    (data, forms, refs)
}

fn query(g: &mut Game, body: &str) -> XVal {
    g.run_query(&format!("Begin Function {{}}\n{body}\nEnd\n"), Default::default()).unwrap_or_else(|e| panic!("{body}: {e}"))
}

fn local(g: &mut Game, key: &str) -> XVal {
    query(g, &format!("SetFunctionValue (GetModLocalData \"{key}\")"))
}

#[test]
fn a_list_take_begins_as_the_activation_and_a_pre_activate_zero_refuses_it() {
    let (data, forms, refs) = chest();
    let mut g = Game::new(&data, World::new(&forms, &refs, SimConfig::default()), GameConfig { strict: true, ..Default::default() });
    query(
        &mut g,
        r#"SetEventHandler "OnActivate" (Begin Function {ref what, ref by}
SetModLocalData "heard" what
SetModLocalData "heard.by" by
SetModLocalData "heard.n" ((GetModLocalData "heard.n") + 1)
End)
SetEventHandlerAlt "ShowOff:OnPreActivate" (Begin Function {ref by, int allowed}
SetModLocalData "pre" GetSelf
SetModLocalData "pre.by" by
SetModLocalData "pre.n" ((GetModLocalData "pre.n") + 1)
if GetModLocalData "veto"
SetFunctionValue 0
endif
End)"#,
    );
    let chest = FormId(CHEST_REF);
    assert!(g.list_take_begins(chest), "no handler refuses: the take goes on");
    assert_eq!(local(&mut g, "heard"), XVal::Ref(CHEST_REF), "OnActivate hears the container");
    assert_eq!(local(&mut g, "heard.by"), XVal::Ref(FormId::PLAYER_REF.0));
    assert_eq!(local(&mut g, "pre"), XVal::Ref(CHEST_REF), "the container is the pre-activate's calling reference");
    assert_eq!(local(&mut g, "pre.by"), XVal::Ref(FormId::PLAYER_REF.0));

    query(&mut g, "SetModLocalData \"veto\" 1");
    assert!(!g.list_take_begins(chest), "a handler's 0 refuses the take");
    assert_eq!(local(&mut g, "pre.n"), XVal::Num(2.0));
    assert_eq!(local(&mut g, "heard.n"), XVal::Num(2.0), "OnActivate hears a refused activation too");
}
