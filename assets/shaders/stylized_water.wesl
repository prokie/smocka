import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    deferred::functions::deferred_output,
};
@else
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

// x: elapsed time (seconds), y: wave spatial scale, z: wave speed, w: foam/highlight strength
@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> water_params: vec4<f32>;

// Deep trough tint (linear RGB, unused w)
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var<uniform> water_deep: vec4<f32>;

// Crest foam / caustic highlight tint (linear RGB, unused w)
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var<uniform> water_foam: vec4<f32>;

fn hash2(p: vec2<f32>) -> vec2<f32> {
    let q = vec2<f32>(
        dot(p, vec2<f32>(127.1, 311.7)),
        dot(p, vec2<f32>(269.5, 183.3)),
    );
    return fract(sin(q) * 43758.5453) * 2.0 - 1.0;
}

fn grad_noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);

    let a = dot(hash2(i + vec2<f32>(0.0, 0.0)), f - vec2<f32>(0.0, 0.0));
    let b = dot(hash2(i + vec2<f32>(1.0, 0.0)), f - vec2<f32>(1.0, 0.0));
    let c = dot(hash2(i + vec2<f32>(0.0, 1.0)), f - vec2<f32>(0.0, 1.0));
    let d = dot(hash2(i + vec2<f32>(1.0, 1.0)), f - vec2<f32>(1.0, 1.0));

    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let t = water_params.x * water_params.z;
    let uv = in.world_position.xz * water_params.y;

    let layer_a = grad_noise2(uv + vec2<f32>(t * 0.45, t * 0.28));
    let layer_b = grad_noise2(uv * 1.65 + vec2<f32>(-t * 0.34, t * 0.41) + vec2<f32>(7.3, 11.9));
    let swell = sin(uv.x * 0.75 + t * 0.85) * cos(uv.y * 0.65 - t * 0.60) * 0.35;
    let wave = clamp((layer_a * 0.55 + layer_b * 0.45) + swell, -1.0, 1.0);

    let base_rgb = pbr_input.material.base_color.rgb;
    let trough_blend = smoothstep(-0.65, 0.45, wave);
    var color = mix(water_deep.rgb, base_rgb, trough_blend);

    // Stylized caustic & foam wisps along wave peaks.
    let crest = smoothstep(0.32, 0.78, wave);
    let foam_mask = crest * water_params.w;
    color = mix(color, water_foam.rgb, clamp(foam_mask, 0.0, 0.85));

    // Grazing Fresnel sheen lifts brightness slightly and pairs with Surroundings IBL reflections.
    let ndotv = clamp(dot(normalize(pbr_input.N), normalize(pbr_input.V)), 0.0, 1.0);
    let fresnel = pow(1.0 - ndotv, 3.0) * 0.25 * water_params.w;
    color += water_foam.rgb * fresnel;

    let alpha = clamp(pbr_input.material.base_color.a + foam_mask * 0.14, 0.0, 1.0);
    pbr_input.material.base_color = vec4<f32>(max(color, vec3<f32>(0.0)), alpha);
    pbr_input.material.perceptual_roughness = clamp(
        pbr_input.material.perceptual_roughness + foam_mask * 0.28 - wave * 0.05,
        0.06,
        0.95,
    );

    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color,
    );

    var out: FragmentOutput;
    @if(PREPASS_PIPELINE) {
        out = deferred_output(in, pbr_input);
    } @else {
        out.color = apply_pbr_lighting(pbr_input);
        out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    }
    return out;
}
