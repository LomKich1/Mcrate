// Liquid Glass fragment shader. One instance = one rounded rect drawn as a
// full-viewport triangle; egui-wgpu sets the viewport to the callback rect.
// All coordinates are physical pixels (framebuffer space).

struct Uniforms {
    rect_min: vec2<f32>,
    rect_max: vec2<f32>,
    bd_min: vec2<f32>,     // where the full backdrop image is mapped on screen
    bd_max: vec2<f32>,
    tint: vec4<f32>,       // straight alpha
    radius: f32,
    blur: f32,             // blur radius in px
    refraction: f32,       // max edge displacement in px
    edge_width: f32,       // width of the lens zone in px
    chroma: f32,
    brightness: f32,
    saturation: f32,
    edge_light: f32,       // strength of the light caught by the bevel
    edge_clarity: f32,     // how much the blur is reduced towards the outline
    shadow: f32,
    shadow_radius: f32,
    srgb_out: f32,
    light_dir: vec2<f32>,
    max_lod: f32,
    backdrop_scale: f32,
    corner_a: vec4<f32>,   // p, a, b, c   (smoothed corner, px, see renderer::corner_params)
    corner_b: vec4<f32>,   // d, r, theta3
    fill: vec4<f32>,       // colour shown where a sample falls outside the backdrop rect
    shadow_geo: vec4<f32>, // offset (down), spread, painter opacity, pixels_per_point
    interaction: vec4<f32>, // cursor in pixels, reflection strength, signed contrast
    track: vec4<f32>,
    track_left: vec4<f32>,
    track_right: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var bd_tex: texture_2d<f32>;
@group(0) @binding(2) var bd_samp: sampler;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // Full-viewport triangle.
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

const CORNER_SEGMENTS: i32 = 18;

fn bezier(p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>, p3: vec2<f32>, t: f32) -> vec2<f32> {
    let u = 1.0 - t;
    return u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3;
}

// Point `i` (0..=18) of the smoothed corner polyline in the corner's local
// frame: x along the edge away from the corner, y inward from the edge.
fn corner_point(i: i32) -> vec2<f32> {
    let p = u.corner_a.x;
    let a = u.corner_a.y;
    let b = u.corner_a.z;
    let c = u.corner_a.w;
    let d = u.corner_b.x;
    let r = u.corner_b.y;
    let theta3 = u.corner_b.z;
    let p3 = vec2<f32>(p - a - b - c, d);
    if (i <= 6) {
        return bezier(vec2<f32>(p, 0.0), vec2<f32>(p - a, 0.0), vec2<f32>(p - a - b, 0.0), p3, f32(i) / 6.0);
    } else if (i <= 12) {
        // Arc around (r, r) from theta3 to its mirror across the diagonal, clockwise.
        let theta = theta3 - (4.71238898 + 2.0 * theta3) * f32(i - 6) / 6.0;
        return vec2<f32>(r, r) + r * vec2<f32>(cos(theta), sin(theta));
    }
    return bezier(p3.yx, vec2<f32>(0.0, p - a - b), vec2<f32>(0.0, p - a), vec2<f32>(0.0, p), f32(i - 12) / 6.0);
}

fn seg_dist(q: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = q - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

// Signed distance to a box with smoothed (continuous) corners, negative inside.
// Folded into one quadrant; the boundary there is: top edge, corner curve,
// right edge, walked clockwise so the inside is on the right of each segment.
// Segments of (almost) zero length are skipped: their cross product is pure
// float noise, and a neighbouring segment's endpoint yields the same distance.
struct Nearest { dist: f32, cross: f32 }

fn consider(q: vec2<f32>, a: vec2<f32>, b: vec2<f32>, n: Nearest) -> Nearest {
    let ba = b - a;
    if (dot(ba, ba) < 1e-4) {
        return n;
    }
    let d = seg_dist(q, a, b);
    if (d < n.dist) {
        return Nearest(d, ba.x * (q - a).y - ba.y * (q - a).x);
    }
    return n;
}

fn sd_smooth_box(pos: vec2<f32>, half: vec2<f32>) -> f32 {
    let q = abs(pos);
    let p = u.corner_a.x;
    var n = Nearest(1e9, 0.0);
    var a = vec2<f32>(0.0, half.y);
    var b = vec2<f32>(half.x - p, half.y);
    n = consider(q, a, b, n);
    a = b;
    for (var i = 1; i <= CORNER_SEGMENTS; i++) {
        let l = corner_point(i);
        b = vec2<f32>(half.x - l.x, half.y - l.y);
        n = consider(q, a, b, n);
        a = b;
    }
    n = consider(q, a, vec2<f32>(half.x, 0.0), n);
    return select(n.dist, -n.dist, n.cross < 0.0);
}

// Smooth outward normal of a rounded box whose corner radius matches the smoothed
// corner span. Used for the lens direction and lighting: the polyline SDF's finite
// difference normal is piecewise constant and would show as spokes in the refraction.
fn rounded_normal(pos: vec2<f32>, half: vec2<f32>, r: f32) -> vec2<f32> {
    let q = abs(pos) - (half - vec2<f32>(r));
    var n: vec2<f32>;
    if (q.x > 0.0 && q.y > 0.0) {
        n = normalize(q + vec2<f32>(1e-5, 0.0));
    } else if (q.x > q.y) {
        n = vec2<f32>(1.0, 0.0);
    } else {
        n = vec2<f32>(0.0, 1.0);
    }
    let sgn = select(vec2<f32>(-1.0), vec2<f32>(1.0), pos >= vec2<f32>(0.0));
    return n * sgn;
}

// One backdrop tap at a screen position (px). Beyond the image it fades to the
// fill colour over the blur radius, so a blurred image edge stays smooth. A
// transparent fill means "nothing is outside" (the backdrop is the whole
// screen): clamp to the edge instead of fading.
fn tap(p: vec2<f32>, lod: f32) -> vec3<f32> {
    let uv = (p - u.bd_min) / (u.bd_max - u.bd_min);
    let edge = min(min(p.x - u.bd_min.x, u.bd_max.x - p.x), min(p.y - u.bd_min.y, u.bd_max.y - p.y));
    let r = max(u.blur * 0.5, 0.5);
    let inside = select(smoothstep(-r, r, edge), 1.0, u.fill.a < 0.001);
    return mix(u.fill.rgb, textureSampleLevel(bd_tex, bd_samp, uv, lod).rgb, inside);
}

fn blur_lod(blur: f32) -> f32 {
    return clamp(log2(max(blur * u.backdrop_scale * 0.5, 1.0)), 0.0, u.max_lod);
}

// Mcrate: the blur radius is an argument because the new edge sharpens towards the rim.
fn sample_backdrop(p: vec2<f32>, blur: f32) -> vec3<f32> {
    // Centre tap plus an 8-tap ring at half the blur radius on top of the
    // (already smooth) pyramid level: reads as a Gaussian without banding.
    let lod = blur_lod(blur);
    let s = max(blur, 0.0) * 0.5;
    var sum = tap(p, lod) * 2.0;
    for (var i = 0; i < 8; i++) {
        let a = f32(i) * 0.7853982 + 0.3927;
        sum += tap(p + s * vec2<f32>(cos(a), sin(a)), lod);
    }
    return sum / 10.0;
}

// Backdrop seen through the glass at `p`, displaced by `disp`; `chroma` splits the channels.
fn refracted(p: vec2<f32>, disp: vec2<f32>, blur: f32) -> vec3<f32> {
    // In the flat middle nothing is displaced: one sample instead of three.
    if (u.chroma <= 0.001 || dot(disp, disp) < 0.25) {
        return sample_backdrop(p + disp, blur);
    }
    let k = u.chroma * 0.5;
    return vec3<f32>(
        sample_backdrop(p + disp * (1.0 + k), blur).r,
        sample_backdrop(p + disp, blur).g,
        sample_backdrop(p + disp * (1.0 - k), blur).b,
    );
}

// Mcrate: surfaces smaller than the mini player get the same material scaled down,
// otherwise a button would be all bevel and sit in a shadow far bigger than itself.
const BEVEL_MAX_PART: f32 = 0.55;   // bevel width at most this part of the half height
const SHADOW_FULL_HALF: f32 = 40.0; // half height (points) from which the shadow is full size
const SHADOW_MIN_SCALE: f32 = 0.45;
// Farther than this from the outline (points) the highlight is too faint to see.
const HIGHLIGHT_REACH: f32 = 30.0;

fn bevel_scale(half: vec2<f32>) -> f32 {
    return min(1.0, min(half.x, half.y) * BEVEL_MAX_PART / max(u.edge_width, 1.0));
}

fn shadow_scale(half: vec2<f32>) -> f32 {
    return clamp(min(half.x, half.y) / (SHADOW_FULL_HALF * max(u.shadow_geo.w, 0.5)), SHADOW_MIN_SCALE, 1.0);
}

// A flat plate with a rounded bevel `width` wide: 0 in the flat part, 1 at the outline.
fn bevel_t(d: f32, width: f32) -> f32 {
    return clamp(1.0 + d / max(width, 1.0), 0.0, 1.0);
}

// How far along the full displacement a point of the bevel is: slope of a rounded
// profile, cut short of vertical (0.96) so neighbouring pixels do not tear apart.
fn bevel_bend(t: f32) -> f32 {
    return (1.0 - sqrt(1.0 - 0.96 * t * t)) / 0.8;
}

// Light caught by the bevel. Its colour comes from the backdrop under the edge, so a
// dark page gives a faint rim and a colourful one a coloured rim. Two lobes: one on
// the side facing the light, a weaker one opposite; each fades along the edge, so the
// outline is never evenly bright.
fn edge_highlight(col: vec3<f32>, p: vec2<f32>, d: f32, n: vec2<f32>, width: f32) -> vec3<f32> {
    let center = (u.rect_min + u.rect_max) * 0.5;
    let half = max((u.rect_max - u.rect_min) * 0.5, vec2<f32>(1.0));
    let ppp = max(u.shadow_geo.w, 0.5);
    let inside = max(-d, 0.0) / ppp;
    if (inside > HIGHLIGHT_REACH) {
        return col;
    }
    let under = sample_backdrop(p - n * width * 0.6, u.blur * 0.6) * u.brightness;
    let lum = dot(under, vec3<f32>(0.2126, 0.7152, 0.0722));
    let vivid = clamp(mix(vec3<f32>(lum), under, 1.7), vec3<f32>(0.0), vec3<f32>(1.0));
    let light = mix(vivid, vec3<f32>(1.0), 0.42);

    // -1..1 across the plate towards the light's horizontal side.
    let towards = clamp((p.x - center.x) / half.x, -1.0, 1.0) * sign(u.light_dir.x);
    let ndl = dot(n, u.light_dir);
    let lit = pow(max(ndl, 0.0), 1.6) * mix(0.35, 1.0, 0.5 + 0.5 * towards);
    let back = 0.7 * pow(max(-ndl, 0.0), 2.0) * mix(0.3, 1.0, 0.5 - 0.5 * towards);

    // A narrow bright part and a wide soft tail, no hard line.
    let profile = 0.8 * exp(-inside * inside / 3.0) + 0.2 * exp(-inside / 7.0);
    let proximity = 1.0 - smoothstep(0.0, 96.0 * ppp, distance(p, u.interaction.xy));
    let glint = u.interaction.z * proximity * proximity;
    let k = u.edge_light * (0.05 + lit + back + glint) * profile * mix(0.55, 1.0, lum);
    // Screen blend: brightens without clipping to flat white.
    return col + (vec3<f32>(1.0) - col) * clamp(light * k, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn edge_strength(p: vec2<f32>) -> f32 {
    let local = (p - u.rect_min) / (u.rect_max - u.rect_min);
    let t = select(local.y, local.x, abs(u.corner_b.w) > 1.5);
    return smoothstep(0.0, 1.0, select(t, 1.0 - t, u.corner_b.w > 0.0));
}

@fragment
fn fs_fade(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, edge_strength(frag.xy) * u.shadow_geo.z);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let p = frag.xy;
    // Page edges use the live mip chain without lens displacement, tint or shadow.
    let direction = u.corner_b.w;
    if (direction != 0.0) {
        let strength = edge_strength(p);
        var rgb = sample_backdrop(p, u.blur * strength);
        if (u.srgb_out > 0.5) {
            rgb = srgb_to_linear(rgb);
        }
        // Fade out even the base mip, which may be downscaled at lower quality.
        return vec4<f32>(rgb, 1.0) * (smoothstep(0.0, 0.5, strength) * u.shadow_geo.z);
    }
    let center = (u.rect_min + u.rect_max) * 0.5;
    let half = (u.rect_max - u.rect_min) * 0.5;
    let d = sd_smooth_box(p - center, half);
    let mask = 1.0 - smoothstep(-0.5, 0.5, d);

    // Shadow (outside the shape only): the shape pushed down and grown by the spread.
    let sk = shadow_scale(half);
    let sh_off = vec2<f32>(0.0, u.shadow_geo.x * sk);
    let ds = sd_smooth_box(p - center - sh_off, half) - u.shadow_geo.y;
    let sh_r = u.shadow_radius * sk;
    let sh_t = 1.0 - smoothstep(-sh_r * 0.25, sh_r, ds);
    let shadow = u.shadow * sh_t * sh_t * (1.0 - mask); // quadratic tail: soft, mostly near the edge

    if (mask <= 0.0 && shadow <= 0.0) {
        discard;
    }

    // Outside the shape there is only shadow: no need to sample the backdrop.
    if (mask <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, shadow) * u.shadow_geo.z;
    }

    // Outward normal: analytic and smooth (see rounded_normal).
    let n = rounded_normal(p - center, half, min(u.corner_a.x, min(half.x, half.y)));

    // The edge bends the backdrop inwards, strongest at the outline, and sharpens there.
    let k = bevel_scale(half);
    let width = u.edge_width * k;
    let bt = bevel_t(d, width);
    let disp = -n * u.refraction * k * bevel_bend(bt);
    let blur = u.blur * (1.0 - u.edge_clarity * smoothstep(0.0, 1.0, bt));
    var col = refracted(p, disp, blur);

    // Vibrancy: saturation + brightness, then tint.
    let lum = dot(col, vec3<f32>(0.2126, 0.7152, 0.0722));
    col = mix(vec3<f32>(lum), col, u.saturation) * u.brightness;
    col = mix(col, u.tint.rgb, u.tint.a);

    // Recover contrast only over conflicting artwork. Keep the rim clear so the lens stays visible.
    let level = dot(col, vec3<f32>(0.2126, 0.7152, 0.0722));
    let light_surface = u.interaction.w > 0.0;
    let conflict = select(level, 1.0 - level, light_surface);
    let excess = max(conflict - 0.36, 0.0);
    let correction = excess * abs(u.interaction.w) * (1.0 - smoothstep(0.55, 1.0, bt));
    col = mix(col, vec3<f32>(select(0.0, 1.0, light_surface)), correction / max(conflict, 0.001));

    // A slider is drawn after the backdrop. Reconstruct its capsule at refracted coordinates
    // instead of sampling an unrelated part of the page through the thumb.
    if (u.track.w > u.track.y) {
        let r = 0.5 * (u.track.w - u.track.y);
        let axis = 0.5 * (u.track.y + u.track.w);
        let q = p + disp - (p - center) * min(0.16, u.refraction * k / max(half.y, 1.0));
        let nearest = vec2<f32>(clamp(q.x, u.track.x + r, max(u.track.x + r, u.track.z - r)), axis);
        let coverage = 1.0 - smoothstep(r - 0.9, r + 0.9, distance(q, nearest));
        // The filled part ends in a round cap under the lens, not a vertical colour seam.
        let end = min(center.x, u.track.z);
        let cap = min(r, max(0.0, (end - u.track.x) * 0.5));
        let line = vec2<f32>(clamp(q.x, u.track.x + cap, max(u.track.x + cap, end - cap)), axis);
        let filled = (1.0 - smoothstep(cap - 0.9, cap + 0.9, distance(q, line))) * min(cap, 1.0);
        let track_color = mix(u.track_right, u.track_left, filled);
        col = mix(col, track_color.rgb, coverage * track_color.a * 0.89);
    }
    col = edge_highlight(col, p, d, n, width);

    col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
    if (u.srgb_out > 0.5) {
        col = srgb_to_linear(col);
    }

    // Premultiplied output: glass over shadow, faded like the rest of a disabled or translucent UI.
    let alpha = mask + shadow;
    return vec4<f32>(col * mask, alpha) * u.shadow_geo.z;
}
