# Performance on real hardware

How to time the game on a real GPU, and what one laptop measured.

## Scripted perf run

`BREAKIT_PERF_RUN=<csv>` (`crates/breakit-game/src/perfrun.rs`) turns vsync off, opens a sheet, builds the capture structure, times 4 s of the build screen and the test from 1 s to 9 s of sim time, appends one CSV row per phase and exits. GPU time comes from Bevy's `RenderDiagnosticsPlugin` (timestamp queries, top-level render passes only, added only in this mode); the water's compute passes are outside the render graph and show only in the frame time.

| Variable | Does |
| --- | --- |
| `BREAKIT_SHEET=F-01` | sheet (B-01 by default, with the kit road bridge the capture places); F-01 builds the capture jetty |
| `BREAKIT_TRUSS=weak` | a bare plank that breaks: a collapse with debris |
| `BREAKIT_QUALITY=low\|medium\|high\|ultra` | lab preset |
| `BREAKIT_WATER=gpu` | water on the GPU |
| `BREAKIT_PERF_SIZE=1920x1080` | window, physical pixels |
| `BREAKIT_PERF_LABEL=<text>` | first CSV column |
| `WGPU_POWER_PREF=low` | the integrated GPU on a laptop with two |

`pwsh tools/perf_sweep.ps1 -Out perf.csv -Repeat 2` runs bridge, collapse and flume (CPU and GPU water) on every preset. It waits while `rustc` or `link` runs: other builds on the machine moved single runs by up to 4x.

Columns: frame ms (avg, p50, p95, p99, max), physics CPU ms, member visuals CPU ms, physics steps per frame, the water's CPU ms, GPU ms (avg, p95) and the six most expensive render passes.

## One laptop, 2026-11-28

NVIDIA RTX A3000 12 GB Laptop (driver 621.14, Vulkan), i9-12900H, 32 GB, on mains power, 1920 x 1080, vsync off, at commit db130e5 (B-01 was still the 6 m bridge with a hand-built Warren truss; the 30 m kit bridge that replaced it is not timed yet). Test phase, frame ms average / p95:

| Preset | Bridge (trucks) | Collapse (plank) | Flume, CPU water | Flume, GPU water |
| --- | --- | --- | --- | --- |
| low | 14.4 / 16.6 | 15.5 / 17.1 | 16.0 / 17.9 | 17.0 / 21.1 |
| medium | 16.5 / 18.1 | 18.7 / 27.6 | 19.3 / 25.8 | 21.7 / 32.6 |
| high (default) | 24.4 / 28.3 | 24.2 / 26.8 | 27.1 / 32.0 | 29.8 / 33.6 |
| ultra | 42.6 / 48.5 | 41.4 / 43.7 | 44.4 / 101.6 | 52.5 / 61.3 |

The integrated Intel Iris Xe of the same laptop, on high: bridge 44 ms, collapse 49 ms, flume 68 ms (CPU water) and 71 ms (GPU water).

- **The frame is the GPU's.** On high at 1080p, render passes take 19 to 22 ms of the 24 to 27 ms. On high, frame time goes with resolution: 14 ms at 960 x 540, 24 ms at 1080p, 37 ms at 1440p. The heaviest passes on high are the main opaque pass (5 ms), shadow views (`auxiliary_views`, 4 ms), transmission (3 to 4 ms, the water), SSAO (2 ms), the bokeh depth of field (1.6 ms) and SMAA (1.3 ms).
- **Ultra's shadows** take 13 to 14 ms (`auxiliary_views`: 4096 px maps, 4 cascades, 8 shadowed lamps) against 4 ms on high. That is most of the gap from high to ultra.
- **The structure solver is cheap here:** 0.1 to 0.3 ms per frame on the bridge and the collapse on every preset. In the solver bench the 1 272-member tower costs 3 ms per 60 Hz frame and the 2 172-member bridge 4 to 5 ms (default config, two runs).
- **The water was the physics cost.** On the flume it was all of it. See `docs/water.md` for CPU against GPU water, and the dispatch fix that took the GPU water from 5 ms to 0.85 ms of CPU per step.
- **Catch-up.** The physics used to catch up with up to 8 steps per frame, so a slow frame made the next one slower still. With the CPU water on ultra that reached 2.7 steps and 17 ms of physics per frame, and at 10 cm cells 6 steps and 170 ms. Now a frame catches up only while its physics has taken under 10 ms (`CATCH_UP_BUDGET_S` in `analysis.rs`). Past that the test plays slower than real time: flume ultra went from 2.7 to 2.0 steps and from 17 to 12 ms of physics.

## Where the GPU time goes

The table above is before the preset changes below. The scene itself is cheap. On the 30 m kit bridge on high, the opaque pass draws about 370 000 triangles at one fragment per pixel, because the depth prepass removes overdraw. With every effect off, the GPU takes 4.9 ms per frame and a frame takes 6.6 ms. The other 15 ms of the high preset is lighting and post-processing. `BREAKIT_LOOK=<knob>=off,...` in a perf run turns single knobs off (see `override_look` in `perfrun.rs`). GPU ms saved on the bridge on high, test phase, each knob on its own:

| Knob off | GPU ms saved |
| --- | --- |
| all 20 hall lamps (lighting and shadows) | 6.0 |
| the 4 shadowed lamps' shadows | 4.2 |
| SSAO (high) | 3.0 |
| bloom | 0.9 (the pass) |
| SMAA | 1.5 |
| bokeh depth of field | 1.4 |
| reflections (environment map) | 0.75 |
| contact shadows, vignette | 0.5 each |
| lamp count 20 to 6, sun cascades 3 to 1, shadow maps 2048 to 1024, surface detail | within noise |

Each shadowed lamp is a spot light high in the roof with a wide cone. Its shadow view redraws the whole hall and the structure, about 1.2 ms each at 2048 px and 1.6 ms at 4096 px. Ultra had 8 of them, which made up most of its 13 ms `auxiliary_views`. Lamp shadows land on the hall around the table. The sun's cascades cast the structure's own shadow on the table.

**Changed (2026-11-28):**

- High keeps 1 shadowed lamp instead of 4 (the one over the table), and SSAO goes from high to medium.
- Ultra keeps 2 shadowed lamps instead of 8.
- Lamp shadow maps stop at 2048 px.

In before-and-after screenshots of the lab, the differences are hard to find. Test phase, frame ms average / p95, at 1080p on the RTX A3000:

| Preset | Bridge (30 m kit) before | after | Flume, CPU water before | after |
| --- | --- | --- | --- | --- |
| high | 26.0 / 31.5 | 21.3 / 25.3 | 27.1 / 32.0 | 23.7 / 32.0 |
| ultra | 45.1 / 54.6 | 31.2 / 39.2 | 44.4 / 101.6 | 33.3 / 38.5 |

What is left on high (bridge, GPU ms): opaque 4.8, depth of field 1.8, the one lamp shadow 1.4, SSAO 1.4, SMAA 1.4, bloom 1.0, prepass 0.8. Tonemapping, the grade with the vignette, and upscaling are three full-screen passes that add up to about 1.5. The flume adds 3.5 ms of transmission for the water surface. The frame is still 4 to 5 ms longer than the GPU spans add up to: presenting, GPU preprocessing and the water compute are not inside a span.

## Open

- The water surface's transmission pass costs 3.5 ms on the flume, as much as all other opaque geometry. Bevy's screen-space transmission copies the frame and renders transmissive meshes on top. A cheaper refraction (one copy of the opaque colour, sampled in the water shader) is worth trying.
- The default preset (high) now runs at about 47 fps at 1080p on this laptop GPU; medium runs at about 60. Consider medium as the default, or pick the preset from the adapter.
- The UI shades about 1.76 million fragments a frame at 1080p, 85 % of the screen. That is most likely the theme's edge scrims, drawn even when they are transparent. It costs 0.2 to 0.4 ms.
- On this hybrid CPU (6 performance and 8 efficiency cores) the hot-path gate fails one check. Gusty wind on the 60-panel bridge is threaded by default but costs 2.18 ms on 4 threads against 1.43 ms on one (`cargo run --release --no-default-features -p breakit-core --example gate`). Every other kernel passes its speed-up.
