# Storm Wall

A second, simpler game on the BreakIt engine: build sea walls to keep a
low-poly coastal town safe from storms. The sea is the `breakit-water`
solver at full scale; everything else is new.

| Crate | What |
| --- | --- |
| `stormwall-sim` (engine-free) | coast terrain, the shore (water + walls), wall kinds and how waves break them, storms, the build clock and materials, the town, parts and assemblies |
| `stormwall` (Bevy) | the game: camera, terrain, sea and horizon, weather and sky, modular walls, build tools, HUD, capture |

`cargo run --release -p stormwall`. Headless stills: `STORMWALL_CAPTURE=<dir> STORMWALL_SIZE=1280x720 xvfb-run -a -s "-screen 0 1280x720x24" target/release/stormwall` (about 5 minutes on llvmpipe). Headless numbers: `cargo run --release -p stormwall-sim --example storm_run -- <storm> <none|sandbags|palisade|rock|concrete>`.

## Direction (Sam)

- Limits are **time** (a countdown to each storm) and **materials** (sand, timber, stone, concrete). Each wall kind costs its own of both.
- Low-poly, colourful coastal town (concept sheets in the project files, `stormwall/concepts/`), isometric-range perspective camera.
- Water with a horizon and real wave physics that loads and breaks walls; rain, storms, lightning.
- Everything breakable (houses, piers, boats, cars, trucks, props), and the damage is physics-based; things float by buoyancy and collide.
- Walls are modular and fit to their neighbours.

## The sea

The coast is 400 m alongshore (x) by 330 m cross-shore (z), sea at low z,
water cells 2.5 m (21 k cells, about 3 ms per 1/30 s step on one core).
The offshore edge is a piston wavemaker with active absorption
(`u = u_target − √(g/d)(η − η_target)`), driving the sum of a calm swell
and the storm's irregular waves (six components around the peak period,
sized to the storm's significant wave height). The surge is fed in through
the deep-sea bed. Beyond the grid the open sea carries the same waves
analytically out to the horizon.

## Walls

A tile is one water cell whose bed is lifted to the wall's crest times how
far it is built. Per tile and per metre of wall, from the water around it:
hydrostatic push (`½ρgh²`, truncated when overtopped) plus momentum flux
`ρ h v²` of water running at it (raised by breaking), uplift under the
base, overtopping speed, toe speed and a running toe wave height capped
at the breaking limit `0.78 h`. Against that:

| Kind | Holds by | Fails by |
| --- | --- | --- |
| Sandbags | weight | sliding, overturning, washing out when overtopped |
| Timber palisade | posts driven 2.5 m | bending of the posts or the soil holding them |
| Rock revetment | weight of armour | armour stones plucked (Hudson), rate ∝ (H/H_design)⁵ |
| Concrete seawall | weight, keyed footing | sliding, overturning, undermining on sand |

Utilisation over 1 takes health away fast, 0.65 to 1 wears slowly;
capacity falls with health and scour; at zero the cell drops to rubble
height and the water goes through.

## Weather

`crates/stormwall/src/weather.rs` owns the sun, ambient light, haze,
clear colour and everything in the sky; it follows the run and nothing
else sets those.

- **Mood.** Three looks (clear day, solid grey, storm night) blended by
  two numbers: `gloom` rises over the last minute of the countdown and
  `dark` follows the storm's envelope. `Darkness(f32)` (0 day, 1 storm
  night) is the resource for anything that should light up at night;
  `Weather` also carries rain, wind and the lightning flash.
- **Sky.** A vertex-coloured dome that follows the camera; its horizon is
  the haze colour, so the open sea runs into it without a seam. Low-poly
  clouds drift downwind high over the map and swell into a low dark deck
  in a storm; a ring of far ones stands on the horizon. The game camera
  looks down too steeply to see the sky; it is there for flatter views.
- **Rain and spray.** One mesh of 9000 quads whose vertices are random
  points in a unit cube; `weather.wesl` moves them, wraps them into a box
  sized by the camera distance and draws streaks facing the eye. The CPU
  writes six vectors a frame. The spray is the same mesh in a thin box
  over the sea, blown level. Splash flecks are a small mesh rebuilt each
  frame at the water or ground level.
- **Lightning.** Strikes come every few seconds while the envelope is
  over 0.55, land on the sea or a headland in view if there is one, and
  draw a jagged bolt with branches up to the cloud base. The light is a
  second directional light plus ambient: stroke, two re-strikes, a fading
  glow (0.75 s). Each strike writes a `Lightning` message (where, how
  far); `CallLightning` asks for one.

All of it costs about 0.06 ms a frame on the CPU.
