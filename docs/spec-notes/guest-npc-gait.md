# Guest NPC gait

[observed] In a 0.10.1 guest session on 2026-12-21, a person left furniture
and played armed Idle, moved at 76 units/s two frames later on Idle, then
played Forward about 0.17 s later. The same reference later logged 61 on Idle.

[documented] `coop.rs` (`NpcTrack::pose`) interpolates feet even on the
interval ending in a stop. `residents.rs` (`catch_up`) can also advance the
drawn feet after that stop. `locomotion.rs` (`Locomotion::step`) normally
lets a person's change of stance finish fading before starting a walk.

[hypothesis] A stance fade explains the short slide. A guest should animate
the horizontal distance actually drawn even when the host has already stopped.
Use 15 units/s as a buffer above 5–10 units/s corrections and below 30 units/s
walking. Keep placement jumps and furniture separate. Let a followed NPC
start a gait during a stance fade. Script animation reports follow playback.
