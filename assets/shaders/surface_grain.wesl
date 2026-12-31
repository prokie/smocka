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

struct SurfaceGrainSettings {
    // x: world-space frequency, y: albedo variation strength,
    // z: roughness variation strength, w: optional micro-sparkle strength (e.g. snow)
    params: vec4<f32>,
    // x: bumps per metre, y: how steep they are (0 for a flat surface), z and w: the same where the
    // surface is green
    relief: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> grain: SurfaceGrainSettings;

fn hash33(p: vec3<f32>) -> vec3<f32> {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.xxy + q.yxx) * q.zyx) * 2.0 - 1.0;
}

// Smooth 3D gradient noise (quintic fade) to avoid value-noise grid artifacts. The noise is in x,
// and its slope along each axis in yzw.
fn grad_noise3(p: vec3<f32>) -> vec4<f32> {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);

    let g000 = hash33(i + vec3<f32>(0.0, 0.0, 0.0));
    let g100 = hash33(i + vec3<f32>(1.0, 0.0, 0.0));
    let g010 = hash33(i + vec3<f32>(0.0, 1.0, 0.0));
    let g110 = hash33(i + vec3<f32>(1.0, 1.0, 0.0));
    let g001 = hash33(i + vec3<f32>(0.0, 0.0, 1.0));
    let g101 = hash33(i + vec3<f32>(1.0, 0.0, 1.0));
    let g011 = hash33(i + vec3<f32>(0.0, 1.0, 1.0));
    let g111 = hash33(i + vec3<f32>(1.0, 1.0, 1.0));

    // Each corner's slope, and its height here.
    let n000 = vec4<f32>(dot(g000, f - vec3<f32>(0.0, 0.0, 0.0)), g000);
    let n100 = vec4<f32>(dot(g100, f - vec3<f32>(1.0, 0.0, 0.0)), g100);
    let n010 = vec4<f32>(dot(g010, f - vec3<f32>(0.0, 1.0, 0.0)), g010);
    let n110 = vec4<f32>(dot(g110, f - vec3<f32>(1.0, 1.0, 0.0)), g110);
    let n001 = vec4<f32>(dot(g001, f - vec3<f32>(0.0, 0.0, 1.0)), g001);
    let n101 = vec4<f32>(dot(g101, f - vec3<f32>(1.0, 0.0, 1.0)), g101);
    let n011 = vec4<f32>(dot(g011, f - vec3<f32>(0.0, 1.0, 1.0)), g011);
    let n111 = vec4<f32>(dot(g111, f - vec3<f32>(1.0, 1.0, 1.0)), g111);

    // Blending adds to the slope along the axis it goes along, as the blend changes too.
    let nx00 = mix(n000, n100, u.x) + vec4<f32>(0.0, du.x * (n100.x - n000.x), 0.0, 0.0);
    let nx10 = mix(n010, n110, u.x) + vec4<f32>(0.0, du.x * (n110.x - n010.x), 0.0, 0.0);
    let nx01 = mix(n001, n101, u.x) + vec4<f32>(0.0, du.x * (n101.x - n001.x), 0.0, 0.0);
    let nx11 = mix(n011, n111, u.x) + vec4<f32>(0.0, du.x * (n111.x - n011.x), 0.0, 0.0);

    let nxy0 = mix(nx00, nx10, u.y) + vec4<f32>(0.0, 0.0, du.y * (nx10.x - nx00.x), 0.0);
    let nxy1 = mix(nx01, nx11, u.y) + vec4<f32>(0.0, 0.0, du.y * (nx11.x - nx01.x), 0.0);
    return mix(nxy0, nxy1, u.z) + vec4<f32>(0.0, 0.0, 0.0, du.z * (nxy1.x - nxy0.x));
}

// The slope of a layer of bumps at `pos`, which has one of them per unit. It fades to nothing the
// more of them (`footprint`) a pixel covers, as any smaller than a pixel would only shimmer.
fn bump_slope(pos: vec3<f32>, footprint: f32) -> vec3<f32> {
    let kept = 1.0 - smoothstep(0.08, 0.6, footprint);
    if kept <= 0.0 {
        return vec3<f32>(0.0);
    }
    return grad_noise3(pos).yzw * kept;
}

// The slope of the bumps at `pos`: broad ones with finer ones on top.
fn relief_slope(pos: vec3<f32>, footprint: f32) -> vec3<f32> {
    let broad = bump_slope(pos, footprint);
    let fine = bump_slope(pos * 2.35 + vec3<f32>(5.9, 17.3, 11.1), footprint * 2.35);
    return broad * 0.6 + fine * 0.4;
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    // How much of the world this pixel covers, in metres.
    let pixel = length(fwidth(in.world_position.xyz));

    let pos = in.world_position.xyz * grain.params.x;
    let coarse = grad_noise3(pos).x;
    let fine = grad_noise3(pos * 2.35 + vec3<f32>(13.1, 7.3, 19.7)).x;
    let n = clamp(coarse * 0.65 + fine * 0.35, -1.0, 1.0);

    var color_factor = 1.0 + n * grain.params.y;
    var rough_delta = -n * grain.params.z;

    if grain.params.w > 0.0 {
        let glint_raw = grad_noise3(in.world_position.xyz * (grain.params.x * 5.2)).x;
        let glint = pow(max(glint_raw, 0.0), 6.0) * grain.params.w;
        color_factor += glint * 0.35;
        rough_delta -= glint * 0.45;
    }

    pbr_input.material.base_color = vec4<f32>(
        max(pbr_input.material.base_color.rgb * color_factor, vec3<f32>(0.0)),
        pbr_input.material.base_color.a,
    );
    pbr_input.material.perceptual_roughness = clamp(
        pbr_input.material.perceptual_roughness + rough_delta,
        0.05,
        1.0,
    );

    // Only the light sees the bumps: they tilt the normal, but the surface stays where it is.
    let color = pbr_input.material.base_color.rgb;
    let is_green = color.g > 1.5 * max(color.r, color.b);
    let relief = select(grain.relief.xy, grain.relief.zw, is_green);
    if relief.y > 0.0 {
        let slope = relief_slope(in.world_position.xyz * relief.x, pixel * relief.x);
        let along = slope - dot(slope, pbr_input.N) * pbr_input.N;
        pbr_input.N = normalize(pbr_input.N - along * relief.y);
    }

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
