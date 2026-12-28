import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::{view, globals},
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    view_transformations::position_world_to_clip,
};

// Linear RGBA silhouette tint (alpha controls base silhouette opacity).
@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> silhouette_color: vec4<f32>;

// x: Fresnel rim boost, y: shimmer amplitude, z: shimmer speed (rad/s), w: unused
@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var<uniform> silhouette_params: vec4<f32>;

@vertex
fn vertex(vertex_no_morph: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_no_morph, vertex_no_morph.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_no_morph.instance_index);

@if(VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(
        vertex.normal,
        vertex_no_morph.instance_index,
    );

@if(VERTEX_POSITIONS) {
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    out.position = position_world_to_clip(out.world_position.xyz);
}

    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let v = normalize(view.world_position.xyz - in.world_position.xyz);
    let n = normalize(in.world_normal);
    let ndotv = clamp(abs(dot(n, v)), 0.0, 1.0);
    let rim = pow(1.0 - ndotv, 2.0);
    let shimmer = 1.0 + silhouette_params.y * sin(globals.time * silhouette_params.z);
    let brightness = (0.55 + 0.75 * rim * silhouette_params.x) * shimmer;
    let alpha = clamp(silhouette_color.a * (0.38 + 0.62 * rim), 0.0, 0.95);
    return vec4<f32>(silhouette_color.rgb * brightness, alpha);
}
