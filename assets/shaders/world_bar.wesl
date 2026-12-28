import bevy_pbr::render::forward_io::VertexOutput;

// x: primary fill (0..1), y: trailing damage/drain fill (0..1), z: aspect ratio (w/h), w: opacity (0..1)
@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> values: vec4<f32>;

@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var<uniform> fill_color: vec4<f32>;

@group(constants::MATERIAL_BIND_GROUP) @binding(2)
var<uniform> trail_color: vec4<f32>;

@group(constants::MATERIAL_BIND_GROUP) @binding(3)
var<uniform> bg_color: vec4<f32>;

// Signed distance to a rounded box centered at origin with half-extents `b` and corner radius `r`.
fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let aspect = max(values.z, 1.0);
    let p = vec2<f32>((in.uv.x - 0.5) * aspect, in.uv.y - 0.5);
    let half_ext = vec2<f32>(aspect * 0.5, 0.5);
    let radius = 0.32;

    let d_outer = sd_rounded_box(p, half_ext, radius);
    if d_outer > 0.0 {
        discard;
    }

    let border = 0.11;
    let d_inner = sd_rounded_box(p, half_ext - vec2<f32>(border), max(radius - border, 0.04));

    // Normalized horizontal fill coordinate inside the inner track.
    let pad_u = border / aspect;
    let track_u = clamp((in.uv.x - pad_u) / max(1.0 - 2.0 * pad_u, 1e-4), 0.0, 1.0);
    let fill = clamp(values.x, 0.0, 1.0);
    let trail = clamp(max(values.y, fill), 0.0, 1.0);

    // Dark outer rim, dark slate track, warm trailing damage bar, and crisp primary fill.
    var col = vec4<f32>(0.03, 0.04, 0.06, 0.92);
    if d_inner <= 0.0 {
        col = bg_color;
        if track_u <= trail {
            col = trail_color;
        }
        if track_u <= fill {
            // Subtle top-half sheen for crisp readability over bright arenas.
            let sheen = select(1.0, 1.18, in.uv.y < 0.48);
            col = vec4<f32>(fill_color.rgb * sheen, fill_color.a);
        }
    }

    let edge_aa = smoothstep(0.0, -0.04, d_outer);
    return vec4<f32>(col.rgb, col.a * edge_aa * clamp(values.w, 0.0, 1.0));
}
