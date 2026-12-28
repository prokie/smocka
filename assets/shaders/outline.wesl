import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::globals,
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    view_transformations::position_world_to_clip,
};

// Linear RGBA color (supports HDR > 1.0 for subtle bloom).
@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> outline_color: vec4<f32>;

// x: extrusion width (metres), y: pulse amplitude (0..1), z: pulse speed (rad/s), w: unused
@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var<uniform> outline_params: vec4<f32>;

@vertex
fn vertex(vertex_no_morph: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_no_morph, vertex_no_morph.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_no_morph.instance_index);

    var dir = vec3<f32>(0.0, 1.0, 0.0);
@if(VERTEX_NORMALS) {
    let wn = mesh_functions::mesh_normal_local_to_world(
        vertex.normal,
        vertex_no_morph.instance_index,
    );
    let len_sq = dot(wn, wn);
    if len_sq > 1e-6 {
        dir = wn * inverseSqrt(len_sq);
    }
    out.world_normal = dir;
}

@if(VERTEX_POSITIONS) {
    let world_pos = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    let pulse = 1.0 + outline_params.y * sin(globals.time * outline_params.z);
    let extruded = world_pos.xyz + dir * (outline_params.x * pulse);
    out.world_position = vec4<f32>(extruded, 1.0);
    out.position = position_world_to_clip(extruded);
}

    return out;
}

@fragment
fn fragment(_in: VertexOutput) -> @location(0) vec4<f32> {
    let glow = 1.0 + 0.14 * outline_params.y * sin(globals.time * outline_params.z);
    return vec4<f32>(outline_color.rgb * glow, 1.0);
}
