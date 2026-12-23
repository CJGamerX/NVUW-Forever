//! Another Kick in the Head's hold (`fnv_game::kick_in_the_head`, NVU-F local change 52): a
//! hit that would kill the player leaves 1 Health while the mod is ready, until its
//! watching quest's next pass knocks the player out, puts the knockout off, or says no.
//! Own records under the mod's Editor IDs, with scripts of our own that stand in for its.
use crate::common::*;
use fnv_esm::{LoadOrder, Plugin, Schema, raw::Subrecord};
use fnv_game::combat::HitInfo;
use fnv_game::game::{Game, GameConfig, RunCtx};
use fnv_game::GameData;
use fnv_script::compile::{Env, FormInfo, compile};
use fnv_script::unit::{RefSlot, VarDecl, VarType};
use fnv_script::{FunctionTable, vm::XVal};
use fnv_sim::{FormId, FormStore, RefTable, SimConfig, World};

const CELL: u32 = 0x820;
const SHOOTER: u32 = 0x821;
const SHOOTER_REF: u32 = 0x822;
const MAIN: u32 = 0x830;
const MAIN_SCRIPT: u32 = 0x831;
const WATCHER: u32 = 0x832;
const WATCHER_SCRIPT: u32 = 0x833;
const KNOCKOUT_SCRIPT: u32 = 0x834;
const KNOCKOUT_EFFECT: u32 = 0x835;
const KNOCKOUT: u32 = 0x836;
const SEEN: u32 = 0x837;
const RESETS: u32 = 0x838;

struct ScriptEnv;

impl Env for ScriptEnv {
    fn form(&self, name: &str) -> Option<FormInfo> {
        let (form, sig) = match name.to_ascii_lowercase().as_str() {
            "playerref" => (FormId::PLAYER_REF.0, *b"ACHR"),
            "robarseffonhit" => (KNOCKOUT, *b"SPEL"),
            "ownhealthatknockout" => (SEEN, *b"GLOB"),
            "ownknockoutresets" => (RESETS, *b"GLOB"),
            _ => return None,
        };
        Some(FormInfo { form, sig })
    }
    fn info(&self, form: u32) -> Option<FormInfo> {
        ["PlayerRef", "RobARSEFFOnHit", "OwnHealthAtKnockout", "OwnKnockoutResets"].iter().filter_map(|n| self.form(n)).find(|i| i.form == form)
    }
    fn editor_id(&self, _: u32) -> Option<String> { None }
    fn local_form(&self, form: u32) -> Option<u32> { Some(form) }
    fn script_vars(&self, _: u32) -> Option<Vec<VarDecl>> { None }
}

fn named(sig: &[u8; 4], id: u32, name: &str, fields: &[Subrecord]) -> Vec<u8> {
    record(sig, 0, id, &[&[sub(b"EDID", z(name))], fields].concat())
}

fn scpt(table: &FunctionTable, id: u32, kind: u16, name: &str, source: &str) -> Vec<u8> {
    let compiled = compile(source, table, &ScriptEnv, None);
    assert!(compiled.errors().next().is_none(), "{:?}", compiled.diags);
    let refs: Vec<u32> = compiled.refs.iter().map(|r| match r {
        RefSlot::Form(id) => *id,
        other => panic!("unexpected reference {other:?}"),
    }).collect();
    let vars: Vec<(u32, &str, u8)> = compiled.variables.iter().map(|v| (v.index, v.name.as_str(), u8::from(matches!(v.ty, VarType::Int)))).collect();
    named(b"SCPT", id, name, &unit(kind, &compiled.bytes, &vars, &refs))
}

fn plugin(table: &FunctionTable) -> Vec<u8> {
    let main = scpt(table, MAIN_SCRIPT, 1, "OwnMainScript", "scn OwnMainScript\nint iHeroValue\nBegin GameMode\nEnd");
    // Our stand-in for the mod's watching script: a knockout when the Health is low and
    // the chance allows it, none while one is put off.
    let watcher = scpt(table, WATCHER_SCRIPT, 1, "OwnWatcherScript",
        "scn OwnWatcherScript\nint iActivate\nint iChance\nBegin GameMode\nif iActivate == 0 && iChance && PlayerRef.GetHealthPercentage < 0.06\nPlayerRef.CastImmediateOnSelf RobARSEFFOnHit\nendif\nEnd");
    let knockout = scpt(table, KNOCKOUT_SCRIPT, 0x100, "OwnKnockoutScript",
        "scn OwnKnockoutScript\nBegin ScriptEffectStart\nset OwnHealthAtKnockout to PlayerRef.GetHealthPercentage\nif OwnKnockoutResets\nPlayerRef.ResetHealth\nendif\nEnd");
    let mut magic = vec![0; 72];
    magic[8..12].copy_from_slice(&KNOCKOUT_SCRIPT.to_le_bytes());
    magic[64..68].copy_from_slice(&(fnv_game::data::ARCHETYPE_SCRIPT as u32).to_le_bytes());
    let spell = named(b"SPEL", KNOCKOUT, "RobARSEFFOnHit", &[
        sub(b"SPIT", u32s(&[0, 0, 0, 0])),
        sub(b"EFID", u32s(&[KNOCKOUT_EFFECT])),
        sub(b"EFIT", u32s(&[0, 0, 0, 0, u32::MAX])),
    ]);
    let npcs = [named(b"NPC_", 0x7, "Player", &[]), named(b"NPC_", SHOOTER, "OwnShooter", &[])].concat();
    let shooter = named(b"ACHR", SHOOTER_REF, "OwnShooterRef", &[sub(b"NAME", u32s(&[SHOOTER])), sub(b"DATA", vec![0; 24])]);
    let cell = named(b"CELL", CELL, "OwnCell", &[sub(b"DATA", vec![1])]);
    let children = group(CELL.to_le_bytes(), 6, &group(CELL.to_le_bytes(), 9, &shooter));
    [
        tes4(),
        top(b"GLOB", &[
            named(b"GLOB", SEEN, "OwnHealthAtKnockout", &[sub(b"FNAM", vec![b'f']), sub(b"FLTV", (-1f32).to_le_bytes().to_vec())]),
            named(b"GLOB", RESETS, "OwnKnockoutResets", &[sub(b"FNAM", vec![b's']), sub(b"FLTV", 1f32.to_le_bytes().to_vec())]),
        ].concat()),
        top(b"NPC_", &npcs),
        top(b"QUST", &[
            named(b"QUST", MAIN, "RobARQuest", &[sub(b"SCRI", u32s(&[MAIN_SCRIPT]))]),
            named(b"QUST", WATCHER, "RobARFastDamageQuest", &[sub(b"SCRI", u32s(&[WATCHER_SCRIPT]))]),
        ].concat()),
        top(b"SCPT", &[main, watcher, knockout].concat()),
        top(b"MGEF", &named(b"MGEF", KNOCKOUT_EFFECT, "OwnKnockoutEffect", &[sub(b"DATA", magic)])),
        top(b"SPEL", &spell),
        top(b"CELL", &group(0i32.to_le_bytes(), 2, &group(0i32.to_le_bytes(), 3, &[cell, children].concat()))),
    ]
    .concat()
}

struct Fixture {
    data: GameData,
    forms: FormStore,
    refs: RefTable,
}

fn fixture() -> Fixture {
    let schemas = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let schema = Schema::load_dir(schemas.join("fnv")).unwrap();
    let functions = schemas.join("script/functions.json");
    let catalogue = serde_json::from_slice(&std::fs::read(&functions).unwrap()).unwrap();
    let plugins = [Plugin::parse(&plugin(&FunctionTable::load(&functions).unwrap()), "OwnKickInTheHead.esm".into()).unwrap()];
    let order = LoadOrder::new(&plugins).unwrap();
    let forms = FormStore::build(&order, &schema);
    let refs = RefTable::build(&order, &schema);
    let data = GameData::build(&order, &schema, FunctionTable::load(&functions).unwrap(), &catalogue, &refs);
    Fixture { data, forms, refs }
}

/// The mod ready: its watching quest running at every tick, the player at 100 Health,
/// the knockout chance `chance` (1 knocks out, 0 says no).
fn game(f: &Fixture, chance: u8) -> Game<'_> {
    let mut g = Game::new(&f.data, World::new(&f.forms, &f.refs, SimConfig::default()), GameConfig { strict: true, ..Default::default() });
    g.player_entered(Some(FormId(CELL)));
    g.quest(FormId(WATCHER)).running = true;
    g.quest(FormId(WATCHER)).delay = Some(0.001);
    q(&mut g, &format!("player.SetActorValue Health 100\nset RobARFastDamageQuest.iChance to {chance}"));
    g
}

fn q(g: &mut Game, body: &str) -> XVal {
    g.run_query(&format!("Begin Function {{ }}\n{body}\nEnd\n"), RunCtx::default()).unwrap_or_else(|e| panic!("{body}: {e}"))
}

fn n(g: &mut Game, expr: &str) -> f64 {
    match q(g, &format!("SetFunctionValue ({expr})")) {
        XVal::Num(x) => x,
        XVal::Ref(r) => f64::from(r),
        v => panic!("{expr}: {v:?}"),
    }
}

fn health(g: &mut Game) -> f64 {
    n(g, "player.GetActorValue Health")
}

/// A head hit on the player by the shooter.
fn shot(g: &mut Game, damage: f64) -> fnv_game::combat::HitResult {
    g.hit(FormId::PLAYER_REF, damage, HitInfo { attacker: Some(FormId(SHOOTER_REF)), location: 1, ..HitInfo::default() })
}

#[test]
fn a_hit_that_would_kill_the_player_waits_for_the_mods_knockout() {
    let f = fixture();
    let mut g = game(&f, 1);
    let r = shot(&mut g, 500.0);
    assert!(!r.died && !g.is_dead(FormId::PLAYER_REF), "the hit is held");
    assert_eq!((health(&mut g), g.kick_holding()), (1.0, true));
    shot(&mut g, 50.0);
    assert_eq!(health(&mut g), 1.0, "no hit takes the player lower while held");
    q(&mut g, "player.DamageAV Health 50");
    assert!(!g.is_dead(FormId::PLAYER_REF), "nor a script's damage");
    assert_eq!(health(&mut g), 1.0);
    g.tick();
    assert!(!g.kick_holding(), "the knockout ends the hold");
    assert!((n(&mut g, "OwnHealthAtKnockout") - 0.01).abs() < 1e-6, "the knockout's start ran on the player held at 1 Health");
    assert_eq!(health(&mut g), 100.0, "the knockout set the Health itself");
    assert!(!g.is_dead(FormId::PLAYER_REF));
}

/// The hold ends as the knockout is cast, before its start runs: a knockout that leaves
/// the Health as it is does not end in the death of the hit held.
#[test]
fn the_knockout_ends_the_hold_whatever_it_does_with_the_health() {
    let f = fixture();
    let mut g = game(&f, 1);
    q(&mut g, "set OwnKnockoutResets to 0");
    shot(&mut g, 500.0);
    g.tick();
    assert!(!g.kick_holding() && !g.is_dead(FormId::PLAYER_REF), "the knockout, not a death");
    assert_eq!(health(&mut g), 1.0);
}

#[test]
fn when_the_mod_says_no_the_hit_held_kills() {
    let f = fixture();
    let mut g = game(&f, 0);
    shot(&mut g, 500.0);
    assert!(!g.is_dead(FormId::PLAYER_REF));
    g.tick();
    assert!(g.is_dead(FormId::PLAYER_REF), "the watching quest's pass cast nothing");
    assert!(!g.kick_holding());
    assert!(health(&mut g) <= 0.0);
    assert_eq!(n(&mut g, "player.GetKiller"), f64::from(SHOOTER_REF), "the hit's attacker is the killer");
}

#[test]
fn a_knockout_put_off_keeps_the_hold() {
    let f = fixture();
    let mut g = game(&f, 1);
    q(&mut g, "set RobARFastDamageQuest.iActivate to 1");
    shot(&mut g, 500.0);
    g.tick();
    assert!(g.kick_holding() && !g.is_dead(FormId::PLAYER_REF), "the mod waits for the player's controls");
    assert_eq!(health(&mut g), 1.0);
    q(&mut g, "set RobARFastDamageQuest.iActivate to 0");
    g.tick();
    assert!(!g.kick_holding() && !g.is_dead(FormId::PLAYER_REF));
    assert_eq!(health(&mut g), 100.0);
}

/// When the mod says no, the hit held lands: all the Health the hold kept off is taken, so
/// a heal meanwhile saves the player only if it was more than that.
#[test]
fn when_the_mod_says_no_the_hit_held_lands_on_the_health_healed_meanwhile() {
    let f = fixture();
    let mut g = game(&f, 0);
    shot(&mut g, 110.0);
    assert_eq!(health(&mut g), 1.0, "held, 11 kept off");
    q(&mut g, "player.RestoreAV Health 30");
    g.tick();
    assert!(!g.kick_holding() && !g.is_dead(FormId::PLAYER_REF), "healed by more than the hold kept off");
    assert_eq!(health(&mut g), 20.0, "100 - 110 + 30");

    let mut g = game(&f, 0);
    shot(&mut g, 500.0);
    q(&mut g, "player.RestoreAV Health 0.5");
    g.tick();
    assert!(g.is_dead(FormId::PLAYER_REF) && !g.kick_holding(), "a regeneration's bit of Health does not outweigh the hit");
    assert_eq!(n(&mut g, "player.GetKiller"), f64::from(SHOOTER_REF));
}

#[test]
fn while_the_mod_cools_down_or_without_its_watching_quest_a_hit_kills() {
    let f = fixture();
    let mut g = game(&f, 1);
    q(&mut g, "set RobARQuest.iHeroValue to 5");
    assert!(shot(&mut g, 500.0).died, "cooling down");
    assert!(!g.kick_holding());

    let mut g = game(&f, 1);
    g.quest(FormId(WATCHER)).running = false;
    assert!(shot(&mut g, 500.0).died, "the watching quest stopped");

    let mut g = game(&f, 1);
    assert!(!shot(&mut g, 60.0).died && !g.kick_holding(), "a hit the player lives through holds nothing");
    assert_eq!(health(&mut g), 40.0);
}

#[test]
fn the_watching_quest_stopping_during_the_hold_ends_it_in_death() {
    let f = fixture();
    let mut g = game(&f, 0);
    shot(&mut g, 500.0);
    q(&mut g, "StopQuest RobARFastDamageQuest");
    assert!(g.is_dead(FormId::PLAYER_REF) && !g.kick_holding());
}
