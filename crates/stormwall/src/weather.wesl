// Storm Wall rain and spray streaks.
//
// The mesh is a fixed set of quads whose "position" is a random point in the
// unit cube. The vertex stage moves each point by the travel so far, wraps
// it into a box around the view, and draws a thin streak along the travel
// direction, turned to face the camera. Nothing is animated on the CPU but
// the few numbers in `Streaks` (see `weather.rs`).

import bevy_pbr::render::{
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Streaks {
    // xyz: centre of the box, m; w: share of the streaks drawn, 0 to 1.
    centre: vec4<f32>,
    // xyz: size of the box, m; w: streak length, m.
    size: vec4<f32>,
    // xyz: travel so far, in box sizes (each streak scales it by its own
    // speed); w: half width of a streak, m.
    travel: vec4<f32>,
    // xyz: how far the box has moved, in box sizes, so the streaks stay
    // put in the world when the view pans; w: world z past which the
    // streaks fade out (spray stays over the sea).
    slip: vec4<f32>,
    // xyz: unit direction of travel; w: distance from the eye at which a
    // streak has its nominal width, m.
    dir: vec4<f32>,
    // Linear colour and opacity.
    colour: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> streaks: Streaks;

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    // Per-streak random numbers ride in the vertex colour.
    let rnd = vertex.color;
    let speed = 0.75 + 0.5 * rnd.y;
    let cell = fract(vertex.position + streaks.travel.xyz * speed + streaks.slip.xyz);
    let head = streaks.centre.xyz + (cell - vec3<f32>(0.5)) * streaks.size.xyz;
    let reach = streaks.size.w * (0.6 + 0.8 * rnd.z);
    var p = head - streaks.dir.xyz * reach * (1.0 - vertex.uv.y);
    let to_eye = view.world_position - p;
    let side = normalize(cross(streaks.dir.xyz, to_eye));
    // About as wide on screen near and far, so the near ones are not fat.
    let width = streaks.travel.w * clamp(length(to_eye) / streaks.dir.w, 0.25, 1.6);
    p += side * width * (vertex.uv.x * 2.0 - 1.0);

    out.world_position = vec4<f32>(p, 1.0);
    out.world_normal = vec3<f32>(0.0, 1.0, 0.0);
    out.position = position_world_to_clip(p);
    // Thin out towards the edges of the box so streaks do not pop where
    // they wrap, and past the fade line.
    let edge = min(cell, vec3<f32>(1.0) - cell);
    let wrap = smoothstep(0.0, 0.06, min(edge.x, min(edge.y, edge.z)));
    let over_sea = 1.0 - smoothstep(streaks.slip.w, streaks.slip.w + 25.0, head.z);
    let alpha = streaks.colour.a * (0.45 + 0.55 * rnd.w) * wrap * over_sea;
    if rnd.x > streaks.centre.w || alpha <= 0.0 {
        // Outside the clip volume: the streak is culled.
        out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    out.uv = vertex.uv;
    out.color = vec4<f32>(streaks.colour.rgb, alpha);
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = 0;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    // Soft across the width, pointed at the tail, bright at the head.
    let across = 1.0 - abs(in.uv.x * 2.0 - 1.0);
    let along = smoothstep(0.0, 0.7, in.uv.y) * smoothstep(1.0, 0.92, in.uv.y);
    return vec4<f32>(in.color.rgb, in.color.a * across * along);
}
