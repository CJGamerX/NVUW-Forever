//! Test aid `NVF_PLAY_TEST_START_FOS=<save.fos>`: the run starts where an original game's
//! save stands (#1024): its worldspace or interior cell, the player's position and
//! heading (`fnv_save::fos`, docs/spec-notes/save-files.md §6.4). The save is only read,
//! and only its place is used: the rest of a new run is NVForever's own start. Not the
//! pitch: the place's x rotation reads 0 in nvfairport [observed], where the original's
//! probes read the player's GetAngle X as 22.7 [observed: projectile proj.aim], so the
//! camera's pitch is kept elsewhere [hypothesis]; the run keeps `--pitch`. The
//! extender lab's engine sets start from the owner's save the original's probes ran in
//! (`nvfairport`), as `fnvtool ext queries --save` does headless.

use std::path::Path;

/// Where the save stands, in this run's load order.
#[derive(Debug, Clone, PartialEq)]
pub struct FosStart {
    /// The worldspace (outdoors) or interior cell: its plugin's load position in this run
    /// and its object ID there ([`FosStart::place`] makes its FormID).
    pub at: (usize, u32),
    /// The player's feet.
    pub feet: [f32; 3],
    /// Degrees, as `--heading` takes them (the rotation's z, clockwise from north).
    pub heading_deg: f32,
}

impl FosStart {
    /// The place's FormID in this run: through its plugin's FormID slot, since past 255
    /// plugins the later ones share one and its top byte is not their position (NVU-F
    /// local changes 1 and 53).
    pub fn place(&self, slots: &fnv_esm::slots::SlotPlan) -> u32 {
        slots.global(self.at.0, self.at.1)
    }
}

/// The save's place, its FormID moved from the save's plugin list to `plugins` (this
/// run's load order, by name, ignoring case).
pub fn read(path: &Path, plugins: &[String]) -> Result<FosStart, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let fos = fnv_save::fos::Fos::parse(&bytes).map_err(|e| e.0)?;
    let player = fos.player().map_err(|e| e.0)?;
    let (at, pos, rot) = player.place.ok_or("the save's player record has no place")?;
    let at = remap(at, &fos.plugins, plugins)?;
    Ok(FosStart { at, feet: pos, heading_deg: rot[2].to_degrees().rem_euclid(360.0) })
}

/// A FormID of the save's load order (`saved`) as `run`'s load position of the same
/// plugin (by name) and the object ID.
fn remap(id: u32, saved: &[String], run: &[String]) -> Result<(usize, u32), String> {
    let index = (id >> 24) as usize;
    if index == 0xFF {
        return Err(format!("{id:08X}: a form the save created"));
    }
    let name = saved.get(index).ok_or_else(|| format!("{id:08X}: plugin {index} is not in the save's list"))?;
    let to = run.iter().position(|p| p.eq_ignore_ascii_case(name)).ok_or_else(|| format!("{id:08X}: {name} is not loaded"))?;
    Ok((to, id & 0x00FF_FFFF))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_move_to_this_runs_load_order_by_name() {
        let saved = ["FalloutNV.esm", "DeadMoney.esm", "Mod.esp"].map(String::from);
        let run = ["FalloutNV.esm", "mod.esp"].map(String::from);
        assert_eq!(remap(0x000D_A726, &saved, &run), Ok((0, 0x000D_A726)));
        assert_eq!(remap(0x0200_1234, &saved, &run), Ok((1, 0x1234)));
        assert!(remap(0x0100_1234, &saved, &run).is_err(), "DeadMoney is not loaded");
        assert!(remap(0xFF00_0001, &saved, &run).is_err());
        assert!(remap(0x0500_0001, &saved, &run).is_err());
    }

    #[test]
    fn a_place_of_a_plugin_past_the_255th_is_its_own_record() {
        // 300 plugins in this run: from the 254th on they share FormID slot 0xFD (NVU-F
        // local change 1); the 300th's object 0x800 is 0xFD000800 in play.
        let saved = ["FalloutNV.esm", "Tail.esp"].map(String::from);
        let mut run: Vec<String> = (0..299).map(|i| format!("Pad{i:03}.esp")).collect();
        run.push("TAIL.ESP".into());
        let slots = fnv_esm::slots::SlotPlan::new(300, |pi| if pi == 299 { vec![0x800] } else { Vec::new() }).unwrap();
        let start = FosStart { at: remap(0x0100_0800, &saved, &run).unwrap(), feet: [0.0; 3], heading_deg: 0.0 };
        assert_eq!(start.at, (299, 0x800));
        assert_eq!(start.place(&slots), 0xFD00_0800);
        // Up to 255 plugins the slot is the position.
        let start = FosStart { at: remap(0x0100_0800, &saved, &saved).unwrap(), ..start };
        assert_eq!(start.place(&fnv_esm::slots::SlotPlan::identity(2)), 0x0100_0800);
    }
}
