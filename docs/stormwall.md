# Storm Wall

A second, simpler game on the BreakIt engine: build sea walls to keep a
low-poly coastal town safe from storms. The sea is the `breakit-water`
solver at full scale; everything else is new.

| Crate | What |
| --- | --- |
| `stormwall-sim` (engine-free) | coast terrain, the shore (water + walls), wall kinds and how waves break them, storms, the build clock and materials, the town, parts and assemblies, rigid bodies (rapier) for everything breakable |
| `stormwall` (Bevy) | the game: camera, terrain, sea and horizon, modular walls, build tools, bodies, HUD, capture |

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

Debris and other bodies also push on tiles: `Shore::hit(cell, force, dt)`
takes the horizontal contact force of whatever leans on or strikes a tile
against what the tile holds (`WallSpec::impact_capacity`: base friction on
its weight, or its posts), and takes health away past it.

## Bodies (`stormwall-sim/src/bodies/`)

Everything breakable is rigid bodies in `rapier3d` (f32). An `Assembly`
(`parts.rs`) is a list of parts; every part is a collider (a box, or the
convex hull of a wedge or hexagonal prism) with the mass its
`Stuff::density` gives. The parts still held together form a **cluster**,
one rigid body: fixed for a standing building, pier or prop, kinematic for
a dry vehicle, dynamic for boats and anything broken off.

- **Bonds.** Parts whose boxes touch (within 6 cm) are bonded over the
  shared face with the weaker part's `Stuff::bond` per m²; parts standing
  on the ground are bonded to it over their footprint. Each step the loads
  on a cluster's parts (weight, the water on every part, contact forces of
  what hits or lies on it; a free cluster only what differs from its rigid
  motion) are solved through a rigid-block spring network (6 dof per part,
  face springs with the area and second moments of the face; envelope
  Cholesky in reverse Cuthill-McKee order, kept until a bond breaks). A
  bond breaks on tension plus bending at its edge, shear (raised by
  friction where pressed), or crushing at 25× its strength. Parts no
  longer held to the ground (or to the rest of a free cluster) become a
  cluster of their own. Bending is what breaks a wall panel pushed by the
  flow at its foot, so walls should be built of panels about 2.5–3 m wide.
  Bonds that an assembly's own weight loads past 60 % are raised to that
  when it is built.
- **Water.** Every part has a few sample points over its volume; at each,
  from the solver interpolated between wet cells: buoyancy, the push of
  the surface slope, quadratic drag (C_d 1.2) against the flow, and linear
  damping for moving bodies. Standing parts feed drag back into the water
  per cell (`shore.obstacles`), big floating bodies as moving drag
  (`shore.drifting`). Bodies hitting the water faster than 2 m/s splash.
- **Ground and walls.** The ground is a heightfield of the cell corners
  (the terrain mesh's), each standing wall tile a fixed box, refreshed as
  tiles are built and breached.
- **Boats** hang on a mooring rope to the bed (springy, snaps at three
  times the boat's weight). **Vehicles** follow
  `Bodies::set_kinematic_pose` while dry and turn dynamic once the water
  at them is over 0.4 m deep.
- **Damage** of an assembly is the share of its mass broken off what held
  it (`Bodies::damage`); a building is collapsed past half
  (`Town`'s `Building::damage` is set from it).
- **Cost.** `cargo run --release -p stormwall-sim --example bodies_bench`
  fills the town to ~130 buildings (4500 parts), 24 vehicles and 10 boats
  and floods it without walls: about 1 ms per 1/30 s step dry, 2–3 ms mean
  while it comes apart (water forces ~1, rapier ~1, bonds ~0.7 on four
  cores). Fixed and sleeping bodies cost nothing in rapier; a sleeping
  float wakes when the water at it moves.

Until the town builds its own assemblies, `bodies::standin` makes them:
box houses in wall panels with windows, door, a two-part gable roof and a
chimney; cars and trucks parked on the roads; moored boats; trees; a
timber pier. The Bevy side (`stormwall/src/bodies.rs`) draws every
cluster as one mesh in its assembly frame moved by its body, and small
loose pieces in one debris mesh rebuilt each frame.
