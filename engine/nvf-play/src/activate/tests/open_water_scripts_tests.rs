//! Scripts are told of open water under the crosshair (Bottle the Water at a lake): on cell
//! water GetCrosshairWater gives its water type and GetCrosshairRef none, OnCrosshairOn and
//! OnCrosshairOff run with an invalid reference as the crosshair moves onto it and off it,
//! and ShowOff:OnPreActivate runs before the drink, a handler's 0 stopping it.
use super::open_water_tests::{over_water, WATER};
use super::*;
use crate::script::ScriptState;
use fnv_script::vm::XVal;

fn query(a: &mut App, body: &str) -> XVal {
    let mut script = a.world_mut().resource_mut::<ScriptState>();
    let g = &mut script.rt.as_mut().unwrap().game;
    let source = format!("Begin Function {{}}\n{body}\nEnd\n");
    let compiled = fnv_script::compile::compile_runtime(&source, &g.data.table, &fnv_game::game::GameEnv { g: &*g });
    assert!(compiled.errors().next().is_none(), "{body}: {:?}", compiled.diags);
    g.run_query(&source, Default::default()).unwrap_or_else(|e| panic!("{body}: {e}"))
}

fn local(a: &mut App, key: &str) -> XVal {
    query(a, &format!("SetFunctionValue (GetModLocalData \"{key}\")"))
}

/// Our own handlers, written the way a bottling mod's are: a reference it can ask its type
/// is an activator or a placed water; one it cannot is cell water, asked of
/// GetCrosshairWater.
const CROSSHAIR_HANDLERS: &str = r#"SetEventHandler "OnCrosshairOn" (Begin Function {ref looked}
SetModLocalData "w.on" ((GetModLocalData "w.on") + 1)
if TestExpr (looked.GetType)
SetModLocalData "w.typed" 1
else
SetModLocalData "w.water" GetCrosshairWater
endif
End)
SetEventHandler "OnCrosshairOff" (Begin Function {ref left}
SetModLocalData "w.off" ((GetModLocalData "w.off") + 1)
SetModLocalData "w.left" left
End)"#;

#[test]
fn on_cell_water_scripts_get_its_water_and_the_crosshair_events_an_invalid_reference() {
    let mut a = over_water(WATER);
    query(&mut a, CROSSHAIR_HANDLERS);
    a.update();
    assert_eq!(target(&a), Some((WATER, Source::Water)), "the cell water is the target");
    assert_eq!(query(&mut a, "SetFunctionValue GetCrosshairWater"), XVal::Ref(WATER));
    assert_eq!(query(&mut a, "SetFunctionValue GetCrosshairRef"), XVal::Ref(0), "cell water has no reference");
    assert_eq!(local(&mut a, "w.on"), XVal::Num(1.0), "OnCrosshairOn ran once");
    assert_eq!(local(&mut a, "w.water"), XVal::Ref(WATER), "its handler could not ask the reference, and asked the water");
    assert_eq!(local(&mut a, "w.typed"), XVal::Num(0.0), "the reference is not a valid one");
    a.update();
    assert_eq!(local(&mut a, "w.on"), XVal::Num(1.0), "a steady look runs nothing again");
    assert_eq!(local(&mut a, "w.off"), XVal::Num(0.0));
    // Looking up from the water.
    a.world_mut().resource_mut::<Player>().pitch = 0.3;
    a.update();
    assert_eq!(target(&a), None);
    assert_eq!(query(&mut a, "SetFunctionValue GetCrosshairWater"), XVal::Ref(0), "off the water");
    assert_eq!(local(&mut a, "w.off"), XVal::Num(1.0), "OnCrosshairOff ran as the crosshair left the water");
    assert_eq!(local(&mut a, "w.left"), XVal::Ref(0));
}

#[test]
fn a_pre_activate_handler_returning_0_keeps_the_player_from_drinking_open_water() {
    for (stops, drinks) in [(true, false), (false, true)] {
        let mut a = over_water(WATER);
        let value = if stops { "SetFunctionValue 0" } else { "" };
        query(
            &mut a,
            &format!(
                r#"SetEventHandlerAlt "ShowOff:OnPreActivate" (Begin Function {{ref who, int allowed}}
SetModLocalData "w.who" who
SetModLocalData "w.allowed" allowed
{value}
End)"#
            ),
        );
        a.update();
        press_e(&mut a);
        assert_eq!(local(&mut a, "w.who"), XVal::Ref(FormId::PLAYER_REF.0), "the handler ran, told the player");
        assert_eq!(local(&mut a, "w.allowed"), XVal::Num(1.0));
        let script = a.world().resource::<ScriptState>();
        let drank = script.rt.as_ref().unwrap().game.activating(FormId::PLAYER_REF) == Some(FormId(WATER));
        assert_eq!(drank, drinks, "a handler returning 0 stops the drink: {stops}");
    }
}
