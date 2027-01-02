//! Sunlight in the air. `LightingPlugin` puts this in the place of Bevy 0.20's
//! `volumetric_fog.wesl`, which goes through the air once for every light: also for those that don't
//! show in it, and once more for lamps, of which it looks at all that are near at every step. That
//! takes several times as long. This only does what `LightShafts` needs: even fog, and only the sun.

import package::render::mesh_view_bindings::{lights, view};
import package::render::shadow_sampling::sample_shadow_map_hardware;
import package::render::shadows::{get_cascade_index, world_to_directional_light_local};
import package::render::utils::interleaved_gradient_noise;
import package::render::view_transformations::{
    direction_view_to_world,
    frag_coord_to_ndc,
    position_ndc_to_view,
    position_view_to_world
};

/// The same as Bevy's, which fills it in.
struct VolumetricFog {
    clip_from_local: mat4x4<f32>,
    uvw_from_world: mat4x4<f32>,
    far_planes: array<vec4<f32>, 6>,
    fog_color: vec3<f32>,
    light_tint: vec3<f32>,
    ambient_color: vec3<f32>,
    ambient_intensity: f32,
    step_count: u32,
    bounding_radius: f32,
    absorption: f32,
    scattering: f32,
    density_factor: f32,
    density_texture_offset: vec3<f32>,
    scattering_asymmetry: f32,
    light_intensity: f32,
    jitter_strength: f32,
}

@group(1) @binding(0) var<uniform> fog: VolumetricFog;

@if(MULTISAMPLED)
@group(1) @binding(1) var depth_texture: texture_depth_multisampled_2d;
@else
@group(1) @binding(1) var depth_texture: texture_depth_2d;

/// 1 / (4π)
const FRAC_4_PI: f32 = 0.07957747154594767;

@vertex
fn vertex(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return fog.clip_from_local * vec4(position, 1.0);
}

/// Which share of the light goes on towards the camera (Henyey-Greenstein).
fn towards_camera(along: f32) -> f32 {
    let g = fog.scattering_asymmetry;
    let denom = 1.0 + g * g - 2.0 * g * along;
    return FRAC_4_PI * (1.0 - g * g) / (denom * sqrt(denom));
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    // From the camera to whatever is behind the air.
    let behind = textureLoad(depth_texture, vec2<i32>(position.xy), 0);
    let behind_view = position_ndc_to_view(frag_coord_to_ndc(vec4(position.xy, behind, 1.0)));
    let ndc = frag_coord_to_ndc(position).xy;
    let from_view = position_ndc_to_view(vec3(ndc, 1.0));
    let way_view = normalize(position_ndc_to_view(vec3(ndc, 0.5)) - from_view);

    // Only the part of it that's in the box of air.
    var near = 0.0;
    var far = (behind_view.z - from_view.z) / way_view.z;
    for (var i = 0; i < 6; i += 1) {
        let side = fog.far_planes[i];
        let inside = dot(side.xyz, from_view) + side.w;
        let towards = dot(side.xyz, way_view);
        if (abs(towards) < 1e-9) {
            if (inside < 0.0) {
                return vec4(0.0);
            }
        } else if (towards > 0.0) {
            near = max(near, -inside / towards);
        } else {
            far = min(far, -inside / towards);
        }
    }
    if (far <= near) {
        return vec4(0.0);
    }

    // The sun is the only light with shadow maps.
    var sun = 0u;
    while (sun < lights.n_directional_lights && lights.directional_lights[sun].num_cascades == 0u) {
        sun += 1u;
    }

    let thickness = fog.density_factor * (fog.absorption + fog.scattering);
    let long = (far - near) / f32(fog.step_count);
    let kept = exp(-thickness * long);
    var clear = 1.0;
    var lit = 0.0;
    if (sun < lights.n_directional_lights && fog.light_intensity > 0.0) {
        let light = &lights.directional_lights[sun];
        let from_world = position_view_to_world(from_view) +
            (*light).shadow_depth_bias * (*light).direction_to_light;
        let way_world = direction_view_to_world(way_view);
        // Each pixel looks at other places than the ones next to it, or there would be stripes.
        let first = near + long * interleaved_gradient_noise(position.xy, 0u);
        for (var i = 0u; i < fog.step_count; i += 1u) {
            let at = first + long * f32(i);
            clear *= kept;
            let cascade = get_cascade_index(sun, from_view.z + way_view.z * at);
            let place =
                world_to_directional_light_local(sun, cascade, vec4(from_world + way_world * at, 1.0));
            if (place.w != 0.0) {
                let map = i32((*light).depth_texture_base_index + cascade);
                lit += clear * sample_shadow_map_hardware(place.xy, place.z, map);
            }
        }
        let along = dot((*light).direction_to_light, way_world);
        lit *= towards_camera(along) * exp(-thickness * fog.bounding_radius) *
            fog.scattering * fog.density_factor * long * fog.light_intensity * view.exposure;
        let color = (*light).color.rgb * fog.fog_color * fog.light_tint * lit;
        return vec4(color, 1.0 - clear);
    }
    return vec4(0.0, 0.0, 0.0, 1.0 - exp(-thickness * (far - near)));
}
