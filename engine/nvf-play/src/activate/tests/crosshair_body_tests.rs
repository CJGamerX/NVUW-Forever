//! An actor the prompt is on by its box (`Source::Bounds`: no collision of its body met, as
//! a corpse lying at the edge of reach) is the crosshair reference too: GetCrosshairRef
//! names it and OnCrosshairOn runs for it, so a mod that learns from the crosshair which
//! body was looted (B42 Interact) finds it. An item picked by its box alone keeps the
//! crosshair reference the collision hit's (none here), as before.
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

/// The scene with scripts, an OnCrosshairOn handler counting what it is told.
fn watched(mut a: App) -> App {
    a.insert_resource(ScriptState::over_no_plugins());
    query(
        &mut a,
        "SetEventHandler \"OnCrosshairOn\" (Begin Function {ref looked}\nSetModLocalData \"on\" looked\nSetModLocalData \"on.n\" ((GetModLocalData \"on.n\") + 1)\nEnd)",
    );
    a
}

fn crosshair(a: &App) -> Option<FormId> {
    a.world().resource::<ScriptState>().rt.as_ref().unwrap().game.senses.crosshair_ref
}

#[test]
fn an_actor_the_prompt_is_on_by_its_box_is_the_crosshair_reference() {
    let mut a = watched(scene(&[]));
    visual(&mut a, SETTLER_REF, [60.0, 0.0, 100.0]);
    a.update();
    assert_eq!(target(&a), Some((SETTLER_REF, Source::Bounds)));
    assert_eq!(crosshair(&a), Some(FormId(SETTLER_REF)), "GetCrosshairRef is the actor the prompt is on");
    assert_eq!(query(&mut a, &format!("SetFunctionValue (GetCrosshairRef == 0x{SETTLER_REF:X})")), XVal::Num(1.0));
    assert_eq!(query(&mut a, "SetFunctionValue (GetModLocalData \"on\")"), XVal::Ref(SETTLER_REF), "OnCrosshairOn is told of it");
    // Steady: no second OnCrosshairOn while the crosshair stays on it.
    a.update();
    assert_eq!(query(&mut a, "SetFunctionValue (GetModLocalData \"on.n\")"), XVal::Num(1.0));
}

#[test]
fn an_item_by_its_box_alone_keeps_the_crosshair_reference_the_collision_hit() {
    let mut a = watched(scene(&[]));
    visual(&mut a, STIM_REF, [60.0, 0.0, 100.0]);
    a.update();
    assert_eq!(target(&a), Some((STIM_REF, Source::Bounds)));
    assert_eq!(crosshair(&a), None, "no collision met: no crosshair reference");
    assert_eq!(query(&mut a, "SetFunctionValue (GetModLocalData \"on.n\")"), XVal::Num(0.0));
}
