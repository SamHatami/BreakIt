# Storm Wall

A second, simpler game on the BreakIt engine: build sea walls to keep a
low-poly coastal town safe from storms. The sea is the `breakit-water`
solver at full scale; everything else is new.

| Crate | What |
| --- | --- |
| `stormwall-sim` (engine-free) | coast terrain and harbour, the shore (water + walls), wall kinds and how waves break them, storms, the build clock and materials, the town and its traffic, parts, the kit that builds assemblies, rigid bodies (rapier) for everything breakable |
| `stormwall` (Bevy) | the game: camera, terrain, sea and horizon, weather and sky, modular walls, the town, build tools, bodies, HUD, capture |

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

## The coast

`Coast` (`coast.rs`): beach, dunes and land behind a gentle bay between
two rocky headlands. Behind the first streets the land climbs (about
+3 m at the shore road, +6 m at the back street), so the back of the town
is safe. One low spot (`low_spot_x`) lets the sea in first. In the other
half of the bay lies the harbour (`Coast::harbour`): a quay at +2.0 m
built out over the beach, a basin dredged to -2.6 m in front of it and an
L-shaped rock mole around the basin, open towards the nearer headland.
The quay and mole are `Ground::Rock`.

## The town

`Town::generate(coast, seed)` (`town.rs`) lays out, from the sea inland:

- the beach: umbrellas, a row of huts, a 54 m wooden pier with a boat;
- a strip along the top of the beach left free for walls (`WALL_STRIP`,
  26 to 40 m inland of the shoreline; nothing of the town but roads and
  the quay crosses it);
- the shore road with a promenade (benches, lamps, parking bays on the sea
  side), the main street (bays both sides) and the back street, joined by
  five cross streets, and a lane down to the quay;
- the square beside the middle cross street (fountain, benches, trees,
  café tables) with the town hall across the main street; the church on
  the back street; a lighthouse on the headland away from the harbour;
- on the quay two warehouses and two boat sheds, two piers and five
  fishing boats; these stand seaward of the wall strip;
- about 130 buildings in all: cottages with gardens and hedges,
  townhouses in terraces, shops and cafés with awnings (more of them near
  the square). Buildings are placed along the street fronts and rejected
  if their lot leaves the dry grass, touches a road, the wall strip or
  another lot, so the tests can hold every seed to that;
- trees, bushes and pines wherever there is room, pines on the headlands.

Roads are a graph: `Road` (a centre line sampled every 2.5 m with the
road surface level, two 3 m lanes, optional parking bays and sidewalks)
between `Junction`s. `Town::drive(dt)` moves the traffic: each driving
vehicle keeps to the right-hand lane, slows for whatever is on its path
ahead, waits while another vehicle is in the junction and turns there
along a Bézier onto a road picked by a hash (back the way it came at the
quay). `Vehicle::pos` and `yaw` are the pose to follow; `parked` and
`adrift` vehicles are left alone.

### Parts

`kit.rs` turns every building, pier, vehicle, boat and prop into a
`parts::Assembly`: local +z is the front (a vehicle's nose, the way a pier
runs), the origin is on the ground under the middle (a building's floor
level with its foundation below, a boat's waterline, a pier's landward end
at deck level), and `yaw` turns it about +y (right-handed, as
`Quat::from_rotation_y`). A building is a foundation, one wall panel per
bay, side and storey (masonry or timber), window panes (glass, `glow`,
with white frames on the front), a door and step, two roof wedges, two
gable wedges, a chimney, and a porch, awning stripes or parapet: 19 to 47
parts. Cars have a body, cabin, roof, four wheels and two headlights;
boats a timber hull with a hexagon for the bow, deck, wheelhouse, mast;
piers 3 m deck sections on cross beams on pairs of piles that reach below
the bed.

Conventions the renderer and the physics share: a `Hex` has corners on
its local ±x and flat faces to ±z; a `Hex` of `Roof` or `Foliage` is drawn
as a cone on the same base (spires, parasols, pine tiers) and a `Box` of
`Foliage` as a faceted blob inside the box (crowns, hedges).

`Town::assemblies()` returns all of them in the order of
`Town::sources()` (buildings, piers, vehicles, props); the `assembly`
field of each `Building`, `Pier`, `Vehicle` and `Prop` is its index there,
and `Town::assembly(source)` rebuilds one at its pose now.

### Drawing

`townview.rs` drapes the streets on the drawn land (asphalt, bays,
sidewalks, centre lines, crossings, the square and the quay) and spawns
one entity per assembly with an `AssemblyView { index, source }`, its mesh
built by `kitmesh::add_assembly`. `kitmesh::add_part(mesh, part, at, rot)`
draws one part at any pose, for parts that have broken loose. Glowing
parts share one material; `TownLights::level` (0 day, 1 night) sets its
emissive. Until the rigid bodies take over, a collapsed building is drawn
flattened and boats ride the water surface.

Capture adds town stills before the storm (`2a-town-square`, `2b-harbour`,
`2c-seafront`, `2d-uphill`, `2e-lighthouse`); `STORMWALL_SHOTS=build`
stops after them.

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
