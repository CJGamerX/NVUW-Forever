//! Scoped regression tests verifying `GetPipBoyMode` reports transition phases
//! (`0` closed, `2` raising, `3` up, `4` lowering) across the full Pip-Boy open/close
//! animation lifecycle so scripts do not hide `pipboyscreen:0` during dismissal, while
//! resting phases defer to live `Game::menu_open(menus::PIPBOY)` for same-frame toggles.

use super::*;
use bevy::ecs::system::RunSystemOnce;
use fnv_game::game::RunCtx;
use fnv_script::vm::XVal;

fn query_mode(world: &mut World) -> f64 {
    let mut state = world.resource_mut::<crate::script::ScriptState>();
    let rt = state.rt.as_mut().unwrap();
    match rt
        .game
        .run_query(
            "Begin Function {}\nSetFunctionValue (GetPipBoyMode)\nEnd",
            RunCtx::default(),
        )
        .unwrap()
    {
        XVal::Num(n) => n,
        other => panic!("GetPipBoyMode must return a number, got {other:?}"),
    }
}

#[test]
fn get_pipboy_mode_reports_raising_up_lowering_and_down_transitions() {
    let mut world = World::new();
    world.insert_resource(crate::script::ScriptState::over_no_plugins());
    world.insert_resource(PipBoy::default());

    // Initial state: closed (0).
    world.run_system_once(sync_pipboy_mode).unwrap();
    assert_eq!(query_mode(&mut world), 0.0);

    // Tab opens Pip-Boy: arm begins raising -> mode 2.
    world.resource_mut::<crate::script::ScriptState>().rt.as_mut().unwrap().game.open_menu(menus::INVENTORY);
    world.resource_mut::<PipBoy>().raise();
    assert_eq!(world.resource::<PipBoy>().phase, Phase::Raising);
    world.run_system_once(sync_pipboy_mode).unwrap();
    assert_eq!(query_mode(&mut world), 2.0);

    // Raise finishes at HOLD_SECONDS -> Phase::Up -> mode 3 (via live menu_open).
    world.resource_mut::<PipBoy>().advance(HOLD_SECONDS + 0.01);
    assert_eq!(world.resource::<PipBoy>().phase, Phase::Up);
    world.run_system_once(sync_pipboy_mode).unwrap();
    assert_eq!(query_mode(&mut world), 3.0);

    // Tab closes Pip-Boy: menu closes immediately while arm plays lowering clip -> mode 4
    // (must NOT drop straight to 0 while lowering!).
    world.resource_mut::<crate::script::ScriptState>().rt.as_mut().unwrap().game.close_menu();
    world.resource_mut::<PipBoy>().lower();
    assert_eq!(world.resource::<PipBoy>().phase, Phase::Lowering);
    world.run_system_once(sync_pipboy_mode).unwrap();
    assert_eq!(query_mode(&mut world), 4.0);

    // Mid-lowering frame still reports 4.
    world.resource_mut::<PipBoy>().advance(0.15);
    assert_eq!(world.resource::<PipBoy>().phase, Phase::Lowering);
    world.run_system_once(sync_pipboy_mode).unwrap();
    assert_eq!(query_mode(&mut world), 4.0);

    // Lowering clip completes -> Phase::Down -> mode 0.
    world.resource_mut::<PipBoy>().advance(CLIP_SECONDS);
    assert_eq!(world.resource::<PipBoy>().phase, Phase::Down);
    world.run_system_once(sync_pipboy_mode).unwrap();
    assert_eq!(query_mode(&mut world), 0.0);
}

#[test]
fn hidden_startup_warming_still_reports_closed_mode_zero() {
    let mut world = World::new();
    world.insert_resource(crate::script::ScriptState::over_no_plugins());
    world.insert_resource(PipBoy {
        phase: Phase::Raising,
        warming: Some(Warming {
            since: std::time::Instant::now(),
            frames: 0,
            asked_at: 0,
            covered: true,
            device: true,
            saved_frame: Frame::Device,
            saved_page: None,
            drawn: false,
        }),
        ..default()
    });
    world.run_system_once(sync_pipboy_mode).unwrap();
    assert_eq!(query_mode(&mut world), 0.0);
}

#[test]
fn same_frame_toggle_pipboy_updates_get_pipboy_mode_immediately_in_resting_phase() {
    let mut world = World::new();
    world.insert_resource(crate::script::ScriptState::over_no_plugins());
    world.insert_resource(PipBoy::default());

    // Sync in resting Phase::Down leaves `ui.pipboy_mode == None` so live script menu
    // toggles are reflected immediately on the same frame before the next sync runs.
    world.run_system_once(sync_pipboy_mode).unwrap();
    assert_eq!(query_mode(&mut world), 0.0);

    let mode_after_toggle = {
        let mut state = world.resource_mut::<crate::script::ScriptState>();
        let rt = state.rt.as_mut().unwrap();
        match rt
            .game
            .run_query(
                "Begin Function {}\nTogglePipBoy 1003\nSetFunctionValue (GetPipBoyMode)\nEnd",
                RunCtx::default(),
            )
            .unwrap()
        {
            XVal::Num(n) => n,
            other => panic!("GetPipBoyMode must return a number, got {other:?}"),
        }
    };
    assert_eq!(mode_after_toggle, 3.0);
}

#[test]
fn menu_close_before_follow_menu_publishes_lowering_mode_four_for_device_pipboy() {
    let mut world = World::new();
    world.insert_resource(crate::script::ScriptState::over_no_plugins());
    world.insert_resource(ActiveMenu::default());
    world.insert_resource(PipBoy { frame: Frame::Device, phase: Phase::Up, ..default() });

    // `OnExit(PlayState::Menu)` cleared `ActiveMenu` and `run_scripts` closed menu 1002,
    // while `follow_menu` has not yet run in `PlaySet::Ui` to transition `Phase::Up` -> `Lowering`.
    // Pre-script sync must report mode 4 (lowering) instead of a 1-frame 0 dip.
    world.run_system_once(sync_pipboy_lowering_before_scripts).unwrap();
    assert_eq!(query_mode(&mut world), 4.0);

    // Screen-mode Pip-Boy has no lowering animation: it drops straight to 0.
    world.resource_mut::<PipBoy>().frame = Frame::Screen;
    world.resource_mut::<crate::script::ScriptState>().rt.as_mut().unwrap().game.ui.pipboy_mode = None;
    world.run_system_once(sync_pipboy_lowering_before_scripts).unwrap();
    assert_eq!(query_mode(&mut world), 0.0);
}

/// A player wearing a Pip-Boy (0x107, an apparel item in its slot), as the glance's tests
/// build one.
fn wearing_sim() -> crate::sim::SimState {
    use fnv_sim::forms::{ActorBase, BaseData, BaseForm, Item, ItemKind};
    use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World as SimWorld};
    let mut forms = FormStore::default();
    let data = BaseData::Item(Item { kind: ItemKind::Armor, value: Some(1), money: None, auto_worth: None, weight: Some(0.5), slots: Some(1 << 6), projectile: None, health: None, non_playable: false, cant_drop: false, armor_class: Default::default(), power_armor: false, armor_dr: None, armor_dt: None, weapon_damage: None, weight_mods: [0.0; 3], drawable: false, not_for_npcs: false, thrown: false, quest_item: false, icon: None, placed_count: None, teaches: None, cant_be_taken: false, modulates_voice: false, weapon_traits: None });
    forms.bases.insert(FormId(0x107), BaseForm { id: FormId(0x107), sig: *b"ARMO", edid: None, name: Some("Wrist device".into()), script: None, prompt: None, voice_filter: false, data });
    forms.bases.insert(FormId::PLAYER_BASE, BaseForm { id: FormId::PLAYER_BASE, sig: *b"NPC_", edid: None, name: Some("Courier".into()), script: None, prompt: None, voice_filter: false, data: BaseData::Actor(ActorBase { entries: Vec::new(), attributes: None }) });
    forms.sigs.insert(FormId::PLAYER_BASE, *b"NPC_");
    let forms: &'static FormStore = Box::leak(Box::new(forms));
    let refs: &'static RefTable = Box::leak(Box::new(RefTable::default()));
    let mut world = SimWorld::new(forms, refs, SimConfig::default());
    world.add_item(FormId::PLAYER_REF, FormId(0x107), 1).unwrap();
    world.equip(FormId::PLAYER_REF, FormId(0x107)).unwrap();
    crate::sim::SimState { forms, refs, world }
}

/// What the Pip-Boy's menu-close handler read into the aux var `name` (`*_m` its
/// `GetPipBoyMode`, `*_e` whether the player wears `TestWrist`).
fn handler_read(world: &mut World, name: &str) -> f64 {
    let mut state = world.resource_mut::<crate::script::ScriptState>();
    match state.rt.as_mut().unwrap().game.run_query(&format!("Begin Function {{}}\nSetFunctionValue (PlayerRef.AuxVarGetFlt \"{name}\")\nEnd"), RunCtx::default()).unwrap() {
        XVal::Num(n) => n,
        other => panic!("AuxVarGetFlt must return a number, got {other:?}"),
    }
}

fn close_mode(world: &mut World) -> f64 {
    handler_read(world, "*_m")
}

/// NVU-F local change 50: a Pip-Boy menu-close handler reads 4 (closing) when the Pip-Boy goes
/// away, in both frames, and the screen menu's scripts read 0 after it. A page left
/// inside the Pip-Boy is no close: its handler reads 3. Mods for the original act on a
/// Pip-Boy close only above 3, and on a page change not at all (Pipboy Holo Panel, Titans of the
/// New West). The handler runs in the played world: it finds the Pip-Boy the player wears
/// there, where the runtime's stand-in world between frames has none.
#[test]
fn the_pipboy_menu_close_event_reads_closing_mode_four_in_both_frames() {
    for frame in [Frame::Device, Frame::Screen] {
        let mut world = World::new();
        let mut sim = wearing_sim();
        let model = crate::menu::model::MenuModel::open_inventory(&mut sim.world).unwrap();
        world.insert_resource(sim);
        world.insert_resource(crate::script::ScriptState::over_plugins(&[wrist_plugin()]));
        {
            let mut state = world.resource_mut::<crate::script::ScriptState>();
            let game = &mut state.rt.as_mut().unwrap().game;
            game.run_query("Begin Function {}\nSetOnMenuCloseEventHandler (Begin Function {int iMenu}\nPlayerRef.AuxVarSetFlt \"*_m\" (GetPipBoyMode)\nPlayerRef.AuxVarSetFlt \"*_e\" (Player.GetEquipped TestWrist)\nEnd) 1 1002\nEnd", RunCtx::default()).unwrap();
            game.open_menu(menus::INVENTORY);
            // To STATS: ITEMS, the page left, closes; the Pip-Boy stays up.
            assert!(game.set_pipboy_menu(1003));
        }
        assert_eq!(close_mode(&mut world), 3.0, "{frame:?}: a page left reads up");
        {
            let mut state = world.resource_mut::<crate::script::ScriptState>();
            let game = &mut state.rt.as_mut().unwrap().game;
            assert!(game.set_pipboy_menu(menus::INVENTORY));
            game.run_query("Begin Function {}\nPlayerRef.AuxVarSetFlt \"*_m\" -1\nEnd", RunCtx::default()).unwrap();
        }
        world.insert_resource(ActiveMenu(Some(model)));
        world.insert_resource(PipBoy { frame, phase: Phase::Up, ..default() });
        world.run_system_once(crate::menu::close_menu).unwrap();
        assert_eq!(close_mode(&mut world), 4.0, "{frame:?}: the close reads closing");
        assert_eq!(handler_read(&mut world, "*_e"), 1.0, "{frame:?}: the handler sees the played world");
        let after = if frame == Frame::Screen { 0.0 } else { 4.0 };
        assert_eq!(query_mode(&mut world), after, "{frame:?}: the arm goes down, the screen menu is gone");
    }
}

/// NVU-F local change 50 [design: owner, 2026-12-22]: a worn Pip-Boy whose slot mask a
/// script cleared, or that a script gave another model, gets the screen menu. Swapped
/// while the menus are up (Pipboy Holo Panel, power armour put on in ITEMS > Apparel),
/// the frame follows.
#[test]
fn a_pipboy_a_script_cleared_or_gave_another_model_takes_the_screen_menu() {
    let mut sim = wearing_sim();
    let pip = fnv_sim::FormId(0x107);
    assert_eq!(device_pipboy(&sim, None), Ok(()));
    sim.world.mutate_item_override(pip, |o| o.slots = Some(0));
    assert_eq!(device_pipboy(&sim, None), Err(NoDevice::NoSlots));
    sim.world.mutate_item_override(pip, |o| o.slots = None);
    assert_eq!(device_pipboy(&sim, None), Ok(()));

    let mut world = World::new();
    world.insert_resource(sim);
    world.insert_resource(crate::script::ScriptState::over_plugins(&[wrist_plugin()]));
    world.insert_resource(UsePipBoy::default());
    world.insert_resource(PlayerControl::default());
    world.insert_resource(PipBoy { frame: Frame::Device, phase: Phase::Up, warmed: true, ..default() });
    world.run_system_once(follow_frame).unwrap();
    assert_eq!(world.resource::<PipBoy>().frame, Frame::Device);
    {
        let mut state = world.resource_mut::<crate::script::ScriptState>();
        let game = &mut state.rt.as_mut().unwrap().game;
        game.run_query("Begin Function {}\nSetBipedModelPathAlt TestWrist 0 \"panels\\panel.nif\"\nEnd", RunCtx::default()).unwrap();
        assert!(game.biped_model_swapped(pip));
    }
    world.run_system_once(follow_frame).unwrap();
    assert_eq!(world.resource::<PipBoy>().frame, Frame::Screen);
    {
        let mut state = world.resource_mut::<crate::script::ScriptState>();
        let game = &mut state.rt.as_mut().unwrap().game;
        game.run_query("Begin Function {}\nSetBipedModelPathAlt TestWrist 0 \"\"\nEnd", RunCtx::default()).unwrap();
    }
    world.run_system_once(follow_frame).unwrap();
    assert_eq!(world.resource::<PipBoy>().frame, Frame::Device, "the model given back, the arm again");
}

/// A plugin with the wrist device's record (0x107, `TestWrist`, its own worn model), so a
/// script can name it.
fn wrist_plugin() -> fnv_esm::Plugin {
    use fnv_esm::raw::{write_subrecords, Subrecord};
    let sub = |sig: &[u8; 4], data: Vec<u8>| Subrecord { sig: *sig, data, extended: false };
    let z = |s: &str| [s.as_bytes(), &[0]].concat();
    let record = |sig: &[u8; 4], flags: u32, fid: u32, subs: &[Subrecord]| -> Vec<u8> {
        let payload = write_subrecords(subs);
        [&sig[..], &(payload.len() as u32).to_le_bytes(), &flags.to_le_bytes(), &fid.to_le_bytes(), &[0; 4], &15u16.to_le_bytes(), &[0; 2], &payload].concat()
    };
    let hedr = [1.34f32.to_le_bytes(), 1i32.to_le_bytes(), 0x800u32.to_le_bytes()].concat();
    let armo = record(b"ARMO", 0, 0x107, &[sub(b"EDID", z("TestWrist")), sub(b"MODL", z(r"Armor\Wrist\Device.nif"))]);
    let group = [&b"GRUP"[..], &((24 + armo.len()) as u32).to_le_bytes(), b"ARMO", &0i32.to_le_bytes(), &[0; 8], &armo].concat();
    let bytes = [record(b"TES4", 1, 0, &[sub(b"HEDR", hedr)]), group].concat();
    fnv_esm::Plugin::parse(&bytes, "Wrist.esm".into()).unwrap()
}
