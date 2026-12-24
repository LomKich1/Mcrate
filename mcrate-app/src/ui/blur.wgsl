// Размытие фона за окном настроек: разделимый Гаусс и вывод на экран. Соседние тексели берутся по два за выборку
// (линейный фильтр). В проходах размытия `fade` несёт сигму в текселях.
struct Params { step: vec2<f32>, fade: f32, srgb: f32 }

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> params: Params;

struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VOut {
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    var out: VOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

@fragment
fn fs_blur(in: VOut) -> @location(0) vec4<f32> {
    let sigma = max(params.fade, 0.5);
    let radius = i32(ceil(sigma * 2.5));
    var color = textureSampleLevel(src, samp, in.uv, 0.0).rgb;
    var total = 1.0;
    for (var i = 1; i <= radius; i += 2) {
        let a = f32(i);
        let b = a + 1.0;
        let wa = exp(-a * a / (2.0 * sigma * sigma));
        let wb = exp(-b * b / (2.0 * sigma * sigma));
        let weight = wa + wb;
        let offset = params.step * ((a * wa + b * wb) / weight);
        color += (textureSampleLevel(src, samp, in.uv + offset, 0.0).rgb + textureSampleLevel(src, samp, in.uv - offset, 0.0).rgb) * weight;
        total += 2.0 * weight;
    }
    return vec4<f32>(color / total, 1.0);
}

@fragment
fn fs_show(in: VOut) -> @location(0) vec4<f32> {
    var color = textureSample(src, samp, in.uv).rgb;
    // Текстуры хранят гамма-значения; sRGB-цель сама кодирует, поэтому ей отдаём линейные.
    if (params.srgb > 0.5) {
        color = pow(color, vec3<f32>(2.2));
    }
    return vec4<f32>(color * params.fade, params.fade);
}
