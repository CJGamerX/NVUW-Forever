# Carved ground shadows under the archetype clouds

A follow-up to #7861 (the cloud rework) and #8079 (weather fades under the volumetric clouds).
Physical lighting with Volumetric clouds on only; both are off by default, and nothing here runs
otherwise. The description of the ground map this builds on is in
[graphics-enhanced.md](graphics-enhanced.md) (*Ground shadows*, under the archetype clouds).

## The problem

[observed in code, 2026-12-15] The archetype march (cloud_archetype_march.wesl
`arch_density_cells`) cuts the fair and broken cumulus out of the 2D percentile maps and then
carves them with the 3D shape volume (cloud_noise.rs, Worley cells of 8,192, 4,096 and 2,048 units
over a 32,768-unit repeat): `c_s = carve.x * carve_k * n_s` against the height profile `d_prof`.
The ground map (cloud_archetypes.rs `compose_shadow_map_lab`) is built from the 2D maps alone: an
optical depth `cov * (0.35 + 0.65 top)` per texel of a 512x512 map over the maps' 280,000-unit
repeat (547 units a texel), `T = exp(-tau opt)`, `tau = 3.55 - 0.90 overcast`. So it is the
low-pass envelope of the drawn clouds: it shades the gaps between the heaps the noise leaves, and a
drawn cumulus has no compact patch of its own. [observed, by the lead in stills: a 3 km vista's
ground 8 % darker in the median at strength 0.6, 14 % at 1.0, no patches.]

[design, the project's user's decision] Each drawn cloud drops its own soft-edged patch: the
ground map takes the same 3D carving the march uses.

## The column the ground sees

[design] For a ground point the sun's ray crosses the cloud slab. The map stores, for each point
`q` of the receivers' plane (the published `plane_height`, the slab's floor), the transmittance of
the ray from `q` toward the light through the slab, sampled at `N` heights above the floor:
`pos(a) = (q + L.xz / L.y * (a + floor - plane), floor + a)`, `a_i = (i + 0.5) H / N`,
`tau_c = sum sigma(pos(a_i)) * H / (N L.y)` (midpoint rule), with `H` the slab's height
(`domain.y`) and `L.y` held to at least 0.10 as the shadow field holds it (receivers fade the cloud
shadow out under a sine of 0.10 anyway: sun_visibility.rs `CLOUD_FADE_TO`). Sampled along the
light, not straight up, so a tall or leaning heap casts where its body is, displaced down-sun by
its height; the receivers' own projection to the plane carries the rest.

`sigma` is the march's own density function in the form its far and light taps use
(`detailed = false`), mirrored on the CPU line for line (cloud_ground_carve.rs `cell_sigma`) and
read from **the march's own uniform** (`CloudArchetypeUniform`, the frame before), so every term
the march has the ground map has, with the same values:

| March term | Mirrored | Note |
|---|---|---|
| the shell's bend (`arch_above`) | yes | 580 units at 70,000 from the camera [estimate] |
| the lean of the tops, the bulge (curl map level 2, `bend`) | yes | the curl map's level 2 kept on the CPU (16 KiB) |
| P, V and the regime (maps' R, G, B, bilinear, level 0) | yes | the regime channel B kept on the CPU (0.5 MiB); the march reads level 0 within 220,000 units of the camera |
| varsize, tufts, varflat (`arch_cloud_form`) | yes | |
| fragments (`arch_frag_cap`) | level 0 instead of the march's level 1 | [approximation: the ring is small and thin] |
| varheight (`arch_cloud_raise`), `top_c` | yes | |
| the height LUT rows 4..7 (the profile's narrowing, softness, wisp) | yes | the 128x8 LUT kept on the CPU, read as the clamp sampler reads it |
| shape noise, its boil (`sun_color.w`), `yshape`, shapewarp, shapemix (second read), carvevar, varcarve | yes | the shape volume kept on the CPU (2.3 MiB with its levels), level 0 (the march's level within about 80,000 units) |
| the carve, the ramp floor, vapour | yes | |
| detail noise, curl on the detail, fringe | no: the detail at its measured mean, as the march's far and light taps take it | the detail's features (4,096 units and less, wisps) are near or under the map's texel; their mean is what a 273-unit texel sees |
| edge ramp (`edge`, `edgetop`/`edgebot`), feather, toe, `core_mod`, the base's ramp, vardens, thinfade | yes | |
| the deck's share: `(1 - w_deck)`, `cell_base_blend` | yes | |
| the overcast and storm deck's density | no: the deck keeps the envelope's own part (below) | |

Tests pin the mirror: hand-worked values on synthetic inputs, the shader's lines read from its
source (the project's pattern, as for `cell_extinction_share`), and the steps 3 to 5 against
`cell_extinction_share` itself.

### The land's brightness: the column's own transmittance, the mean reported

[design, round 2] The carved column enters the envelope's law as its own transmittance:
`opt = opt_deck + depth x tau_c / tau`, `T = clamp(exp(-tau clamp(opt, 0, 1.25)) inv_ref, 0, 1)`, so
with no deck and no overcast lift `T = exp(-depth tau_c)`, at `depth` 1 exactly what the drawn
column lets through, held at the envelope's floor `exp(-tau 1.25)` (0.012 in fair weather). The
deck's part, `tau` and the lift are the envelope's. The region's mean is reported, not held.

Why not held [observed, round 2, the lead's runs at Primm, noon, NVWastelandClear (amount 0.29)]:
the first cut solved a gain on `tau_c` to hold the envelope's mean; it ran to its cap (1,000) and
still fell short, `mean transmittance 0.820 against the envelope's 0.758` (in play 0.745 against
0.734). At that gain every column with any carved depth is at the floor, so the region's mean is
`1 - 0.988 x` the carved footprint: the footprint was about 0.18 of the ground (0.26 in play),
while the envelope's deficit, 0.242, needs at least 0.245 even when black. The march's clouds
cover less ground than the envelope shades: the noise takes more of the cut than `K_LOSS` assumes
(it records 18 to 62 % for that removal; the cut is made with 1.18 for the fair layer)
[hypothesis that this is the whole cause; the footprint is inferred from the logged mean at the cap]. No gain can hold that
mean; one that ran to the cap made every wisp black. So the ground takes the physics:

- One column by hand, shipped fair look, noon (sine 0.95), slab 26,000, 8 samples 3,250 units
  apart (path 3,420 each) [estimate]: the density scale is in the march's `ground_bounce.w`
  (0.0019 a unit at `dens` 1, the march's own); a cumulus whose top is 0.6 of the slab has five
  samples under its top; through its middle `s3` about 0.6 on average, `2^(-4.8 x 0.4)` = 0.26,
  `sigma` about 5e-4 a unit, `tau_c` about 5 x 5e-4 x 3,420 = 8.6: `T` at the floor (0.012). At
  its rim one or two samples at `s3` about 0.2: `tau_c` 0.5 to 1, `T` 0.37 to 0.6. So a heap's
  shadow is a dark core with a soft rim as wide as its translucent margin, `depth` 1 the scale that
  means "what the cloud lets through" (the units: extinction a world unit times world units of
  path; checked against the hand-worked synthetic column in the tests).
- The land's mean brightness rises where the clouds' footprint is under the envelope's shaded
  area: in the logged fair sky the region's mean transmittance from about 0.76 to about 0.82 or a
  little more (the rims are lighter than the floor), so the land's mean `K` at strength 0.6 from
  0.855 to about 0.89 to 0.90: about 4 to 6 % brighter on average, with the gaps fully lit and the
  patches as dark as before or darker [estimate from the logged means]. In play (0.745 against
  0.734) about 1 %. Each composition's log line gives both means; the light in the air's
  reference (`texel_mean`) follows the image's mean as it always has.
- The aid `NVF_PLAY_DEBUG_CLOUD_GROUND_DEPTH` (0.25 to 4, dev-aids builds) scales `tau_c` for a
  ladder (thicker patches with harder rims, or thinner); the shipped value is 1.

### Worked numbers of the first cut, fair weather at amount 0.25 [estimate by hand, kept for the record; superseded by the section above: the mean is no longer held]

- The cut: `t = 1 - 0.25 x 1.18 = 0.705`, window 0.30; the envelope covers 0.295 of the map, its
  `cov` about evenly 0..0.98 over it, its top factor `0.35 + 0.65 top` about 0.71 on average.
- Envelope: the darkest texel `opt = 0.983 x (0.35 + 0.65 x 0.92) = 0.932`, `T = exp(-3.55 x 0.932)
  = 0.037`, so `K = 1 - 0.6 (1 - T) = 0.42` at the flat layers' strength 0.6 (0.04 at 1.0); mean
  `T` over the map about 0.83, so the land's mean `K` about 0.90 (10 % darker; the lead measured
  8 % in the median).
- Carved: the same mean deficit (0.17) on about 0.25 of the map: a patch's mean `1 - T` about
  0.68 (`T` 0.32, `K` 0.59 at 0.6), its core at the clamp, `T = exp(-3.55 x 1.25) = 0.012`,
  `K = 0.41` at 0.6 (0.21 at the aid's 0.8, 0.01 at 1.0), and the ground between the patches at
  `K = 1` where the envelope had it grey. So at 0.6 a core is no darker than the envelope's
  darkest point (the strength caps it at 0.4); much more of each patch reaches it, and the gaps
  open. Whether 0.6 reads strongly enough is the user's call: the strength aid below makes the
  ladder.

## The map

[design] One image, the same mapping every reader already has: `uv = hit.xz / 280,000 + drift`,
repeating (`uv_scale`, `uv_offset`, `plane_height` exactly as the envelope's). So no reader
changes: the surfaces (sun_visibility.wesl `nvf_cloud_weather`, which the water, the grass and
every lit surface import), the light in the air (medium_air_grid.wesl `air_cloud_weather`,
medium_air_local.wesl `sample_cloud_haze`, and the grid's mean `texel_mean`) all read the image
they are given. The cloud IBL and the shadow field read the archetype maps, not this image.

- 1024 x 1024 R8 over the maps' repeat: 273 units a texel, half the envelope's 547 [design: the
  smallest lobe, 2,048 units, is 7.5 texels; 2048 texels a side would be 4 MiB an upload].
- A camera-centred region of 512 x 512 texels (140,000 units) is carved; the rest of the image is
  the envelope (the 512 map, bilinearly to 1024), so far land keeps exactly today's shadows; a band
  of 32 texels (8,750 units) at the region's edge blends from carved to envelope. Both have the
  same mean over the region, so the band shows no brightness step, only the pattern turning soft.
- Recentred, in whole texels of the map's own lattice, when the camera's map position is more than
  64 texels (17,500 units) from the region's centre: the carve is fully there at least 160 texels
  (43,750 units) from the camera in every direction, about 61,000 typically. The texels sit on the
  clouds' own lattice (map coordinates), so moving the region resamples nothing: nothing swims.
- Glued under the clouds between compositions by the drift alone (`uv_offset`, as before): the
  2D maps move by exactly it; the noise moves with `wind`, which differs from the maps' drift only
  by `daylayout`'s own 13,500 units a game day (about 4.7 units a second at timescale 30).
- Beyond the region the envelope (not a constant). [known limit, hypothesis that it is not
  readable] The image repeats every 280,000 units, so the carved region's copy lies one repeat
  away, under clouds of the same map but other noise.
- Under a deck alone (the fair and broken weights at or under 0.005, where the march skips the
  cells) the carved map is not made and the envelope image is published exactly as before.

## Cost and cadence

[estimate, not measured] A column takes `N` samples, 8 at a high sun and up to 16 at a low one
(`N = clamp(ceil(H cot(e) / 4,096), 8, 16)`: at most 4,096 units between samples along the ground,
half the largest lobe, so a heap's shadow is not cut into copies); clear-sky samples stop after the
2D maps' read (about 40 ns), cloud samples read the LUT, the lattices and the shape volume once or
twice (about 0.3 to 0.5 us). At amount 0.25 to 0.5, about 2 us a column: 262,144 columns, about
0.5 s of one thread, on 4 worker threads (half the machine's, at most 4) about 0.13 s, plus 10 ms
for the 1M-texel upsample.

- Off the main thread always: the carved map is a second job on the compute pool, one at a time.
  The first map after a load or a snap is the envelope, composed at once as before; the carved one
  follows as soon as its job lands (about 0.15 s later).
- Under a frozen scroll clock (`NVF_PLAY_DEBUG_CLOUD_PHASE`, the still scripts) the atmosphere
  snaps on every frame (`CloudAtmosphereState::step`); a snap drops the carved map (it is for the
  clouds gone by), so in round 1 no carved map ever landed (`carved 0 composed`). A snap drops it
  only with the clock running now; under the frozen clock the clouds stand still, a change of the
  envelope is followed by its generation, and the carved map composes and stays as in play
  [observed bug, round 2; fixed in code, not yet run].
- After a load the first carved composition starts on the first frame the envelope, the march's
  uniform and the camera are all there and lands one composition later (about 0.13 s); the lead
  saw it about 2 s after the envelope, which the load's own snaps explain if each dropped the job
  in flight [hypothesis].
- Composed again every 2.0 s (`CARVE_SECS`) [design: the march's carve changes in the clouds' own
  frame by the boil (`0.72` units a second of the cloud clock plus the weather's drift x 7,560),
  the bulge field sliding through the clouds at 0.67 x the wind (about 140 units a second: the
  shapewarp moves a heap's lobes by up to 6,000 units as it passes) and the sun (at 30 degrees the
  in-slab offsets move by about 110 units a second at timescale 30); 2 s keeps each within about a
  texel], at most 1.0 s after a new envelope lands (a weight or the cover moved 1/64), and never
  sooner than `GROUND_RECOMPOSE_SECS` after the last start. The carved shape lags the march by at
  most 2 s plus a composition. Upload: 1 MiB every 2 s (the envelope's 256 KiB as before).
- Memory: 2.8 MiB of CPU copies (the shape volume, the regime, the LUT and the curl map's level),
  the 1 MiB image on both sides, about 3 MiB of job buffers while one runs.
- Logged: the first envelope and the first carved composition of a run with their times
  (`cloud shadows: first ground map composed in <ms> ms (the envelope, 512x512)`, `cloud shadows:
  first carved ground map composed in <ms> ms on <w> workers (1024x1024, region 512x512, <n> samples a column,
  depth scale <d>, mean transmittance <m> against the envelope's <e>)`), the switch of the published map
  (`cloud shadows: the ground map carved by the clouds' shape noise near the camera ...` and back,
  `... is the envelope of the archetype maps alone`), and at exit one line counting both kinds:
  count, mean and worst, and the carved maps' rate a minute of the run's real time (`cloud shadows:
  ground map summary: envelope <n> composed, mean <ms> ms, worst <ms> ms; carved <n> composed (<r> a
  minute over <s> s), ...`; cloud_ground_carve.rs `report_ground_compose`, in `Last`) [the
  maintainer's review of #7861 asked for the compose time].

## Aids (dev-aids builds only, through `crate::dev_aids::var`)

- `NVF_PLAY_DEBUG_CLOUD_GROUND=envelope`: the old map, never the carved one (before/after
  stills). Any other value, or none: carved.
- `NVF_PLAY_DEBUG_CLOUD_GROUND_DEPTH=<0.25..4>`: the scale on the carved columns' optical depth
  (1: the march's own), for a ladder of patch thickness.
- `NVF_PLAY_DEBUG_CLOUD_GROUND_STRENGTH=<0..1>`: the archetype ground map's strength (both maps),
  in place of the flat layers' 0.6 (`STRENGTH`, which stays theirs); for a ladder. The shipped
  value is unchanged.

## Readers

| Reader | Gets |
|---|---|
| Surfaces (sun_visibility.wesl `nvf_cloud_weather`; water, grass and lit surfaces through it) | the carved image, same mapping, unchanged code |
| Light in the air, grid (medium_air_grid.wesl `air_cloud_weather`) | the same image and mapping |
| Light in the air, local lights (medium_air_local.wesl `sample_cloud_haze`) | the same image (`AirState::cloud_view`) |
| The air's reference mean (medium_air_grid.rs `texel_mean`, `cloud_mode.y`) | the image's mean (the region's a few percent above the envelope's in fair weather; logged) |
| Shadow field, cloud IBL, sky mirror | not this image (the archetype maps), unchanged |
| Flat layers' ground map (no archetype march) | unchanged, never carved |

## Tests and smoke

- cloud_ground_carve.rs: `the_cell_density_matches_a_column_worked_by_hand` (every step of the
  density on flat synthetic inputs, worked in its comment, and steps 3 to 5 against
  `cell_extinction_share`), `a_column_integrates_along_the_light`,
  `the_mirror_follows_the_marchs_lines` (the march's lines read from its source),
  `a_texel_takes_the_columns_own_transmittance`, `the_region_recentres_with_hysteresis`,
  `the_carved_schedule_follows_its_cadence`, `the_aids_parse`, and
  `the_carved_map_has_harder_patches_and_the_envelope_beyond` (the baked maps and noise, fair
  weather at 0.25, a 192-texel region: a larger spread than the envelope's over the same texels,
  the envelope outside).
- Smoke `cloud-ground-carved` (Goodsprings at noon, NVWastelandClear, `physical-pbr,
  volumetric-clouds,cloud-shadows`): the envelope's first composition, then the carved one, the
  switch, the exit summary; `cloud-ground-carved-frozen`, the same under a frozen scroll clock.
- Stills [to take]: fair weather from a height with the sky and the ground in one frame, the
  envelope (`NVF_PLAY_DEBUG_CLOUD_GROUND=envelope`) against the carved map at the same view and
  clock (`NVF_PLAY_DEBUG_CLOUD_PHASE`), and a strength ladder
  (`NVF_PLAY_DEBUG_CLOUD_GROUND_STRENGTH` 0.6, 0.8, 1.0).
