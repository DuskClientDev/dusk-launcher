// Dusk title scene: floating island in dusk space (textured with in-game block textures).

struct Uniform {
    projection: mat4x4f,
    params: vec4f,  // x=time, y=width, z=height, w=yaw_deg
    params2: vec4f, // x=pitch_deg, y=time_of_day (0..24)
};

@group(0) @binding(0) var<uniform> u: Uniform;
@group(0) @binding(1) var block_tex: texture_2d_array<f32>;
@group(0) @binding(2) var block_sampler: sampler;

struct Out {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
};

const POSITIONS = array<vec2f, 6>(
    vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(-1.0, 1.0),
    vec2f(-1.0,  1.0), vec2f(1.0, -1.0), vec2f( 1.0, 1.0),
);

@vertex fn vs_main(@builtin(vertex_index) index: u32) -> Out {
    let pos = POSITIONS[index];
    var out: Out;
    out.position = vec4f(pos, 0.0, 1.0);
    out.uv = pos;
    return out;
}

const TEX_GRASS_TOP: i32 = 0;
const TEX_GRASS_SIDE: i32 = 1;
const TEX_DIRT: i32 = 2;
const TEX_STONE: i32 = 3;
const TEX_OAK_LOG: i32 = 4;
const TEX_OAK_LOG_TOP: i32 = 5;
const TEX_OAK_LEAVES: i32 = 6;
const TEX_GLOWSTONE: i32 = 7;

fn hash31(p: vec3f) -> f32 {
    let p3 = fract(p * 0.1031);
    let p4 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p4.x + p4.y) * p4.z);
}
fn hash21(p: vec2f) -> f32 { return fract(sin(dot(p, vec2f(127.1, 311.7))) * 43758.5453); }

fn sdBox(p: vec3f, b: vec3f) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec3f(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
}
fn sdSphere(p: vec3f, r: f32) -> f32 { return length(p) - r; }
fn sdRoundBox(p: vec3f, b: vec3f, r: f32) -> f32 { return length(max(abs(p) - b, vec3f(0.0))) - r; }

struct Hit { d: f32, mat: i32 };

fn map(p: vec3f, time: f32) -> Hit {
    var h = Hit(1000.0, 0);
    let bob = sin(time * 0.7) * 0.05;
    let q = p - vec3f(0.0, bob, 0.0);

    // Island body - layered, slightly irregular
    let top   = sdRoundBox(q - vec3f(0.0, -0.10, 0.0), vec3f(2.25, 0.18, 2.20), 0.05);
    let mid   = sdRoundBox(q - vec3f(0.1, -0.62, 0.05), vec3f(1.85, 0.28, 1.75), 0.06);
    let low   = sdRoundBox(q - vec3f(-0.05, -1.18, 0.12), vec3f(1.25, 0.30, 1.15), 0.08);
    let tip   = sdRoundBox(q - vec3f(0.0, -1.78, 0.0), vec3f(0.68, 0.30, 0.62), 0.08);
    let tip2  = sdRoundBox(q - vec3f(0.05, -2.28, -0.05), vec3f(0.30, 0.22, 0.28), 0.10);
    let tip3  = sdSphere(q - vec3f(-0.1, -2.65, 0.1), 0.18);
    let island = min(min(min(top, mid), min(low, tip)), min(tip2, tip3));
    if island < h.d { h = Hit(island, 1); }

    // Grass cap
    let grass = sdRoundBox(q - vec3f(0.0, 0.18, 0.0), vec3f(2.10, 0.07, 2.05), 0.02);
    if grass < h.d { h = Hit(grass, 2); }

    // Small pond on top
    let pond = sdBox(q - vec3f(0.95, 0.17, -0.15), vec3f(0.55, 0.06, 0.45));
    if pond < h.d { h = Hit(pond, 6); }

    // Waterfall (thin animated slab hanging off edge)
    let wf_x = 1.55 + sin(time * 1.8) * 0.01;
    let wf = sdBox(q - vec3f(wf_x, -0.55, -0.10), vec3f(0.10, 0.72, 0.22));
    if wf < h.d { h = Hit(wf, 7); }

    // Main tree
    let trunk = sdBox(q - vec3f(-1.05, 0.66, -0.62), vec3f(0.13, 0.40, 0.13));
    if trunk < h.d { h = Hit(trunk, 3); }
    let l1 = sdSphere(q - vec3f(-1.05, 1.18, -0.62), 0.58);
    let l2 = sdSphere(q - vec3f(-0.75, 1.45, -0.40), 0.38);
    let l3 = sdSphere(q - vec3f(-1.30, 1.50, -0.85), 0.34);
    let l4 = sdSphere(q - vec3f(-1.05, 1.72, -0.62), 0.26);
    let leaves = min(min(l1, l2), min(l3, l4));
    if leaves < h.d { h = Hit(leaves, 4); }

    // Small bush + flowers
    let bush = sdSphere(q - vec3f(1.35, 0.42, -1.15), 0.32);
    let bush2 = sdSphere(q - vec3f(-1.75, 0.38, 0.85), 0.26);
    if min(bush,bush2) < h.d { h = Hit(min(bush,bush2), 4); }

    let fl1 = sdBox(q - vec3f(-0.2, 0.34, 1.25), vec3f(0.08, 0.10, 0.08));
    let fl2 = sdBox(q - vec3f(-0.45, 0.33, 1.45), vec3f(0.07, 0.09, 0.07));
    let fl3 = sdBox(q - vec3f(0.15, 0.33, 1.55), vec3f(0.07, 0.09, 0.07));
    let flowers = min(fl1, min(fl2, fl3));
    if flowers < h.d { h = Hit(flowers, 8); }

    // Lantern post + lamp
    let post = sdBox(q - vec3f(1.20, 0.56, 1.05), vec3f(0.05, 0.34, 0.05));
    if post < h.d { h = Hit(post, 3); }
    let lamp = sdBox(q - vec3f(1.20, 0.98, 1.05), vec3f(0.12, 0.14, 0.12));
    if lamp < h.d { h = Hit(lamp, 5); }

    // Second hanging lantern on tree
    let post2 = sdBox(q - vec3f(-0.72, 0.95, -0.25), vec3f(0.03, 0.18, 0.03));
    let lamp2 = sdBox(q - vec3f(-0.72, 0.74, -0.25), vec3f(0.09, 0.10, 0.09));
    if post2 < h.d { h = Hit(post2, 3); }
    if lamp2 < h.d { h = Hit(lamp2, 5); }

    // Floating crystals / rocks
    let r1 = sdBox(q - vec3f(3.2, -0.4, -1.6), vec3f(0.30, 0.22, 0.26));
    let r2 = sdBox(q - vec3f(-3.4, 0.1, 1.8), vec3f(0.24, 0.18, 0.22));
    let r3 = sdBox(q - vec3f(2.0, 1.9, -2.8), vec3f(0.16, 0.14, 0.14));
    let r4 = sdBox(q - vec3f(-2.4, 1.4, -2.2), vec3f(0.12, 0.12, 0.12));
    let r5 = sdBox(q - vec3f(-0.2, -2.9, 1.8), vec3f(0.20, 0.16, 0.18));
    let rocks = min(min(min(r1, r2), min(r3, r4)), r5);
    if rocks < h.d { h = Hit(rocks, 1); }

    // Floating crystal shards
    let c1 = sdBox(q - vec3f(2.4, 0.9, 1.6), vec3f(0.06, 0.22, 0.06));
    let c2 = sdBox(q - vec3f(2.65, 1.25, 1.45), vec3f(0.05, 0.16, 0.05));
    let c3 = sdBox(q - vec3f(-2.8, -0.8, -0.8), vec3f(0.05, 0.18, 0.05));
    let crystals = min(c1, min(c2, c3));
    if crystals < h.d { h = Hit(crystals, 9); }

    return h;
}

fn normal(p: vec3f, time: f32) -> vec3f {
    let e = 0.0015;
    let n = vec3f(
        map(p + vec3f(e, 0.0, 0.0), time).d - map(p - vec3f(e, 0.0, 0.0), time).d,
        map(p + vec3f(0.0, e, 0.0), time).d - map(p - vec3f(0.0, e, 0.0), time).d,
        map(p + vec3f(0.0, 0.0, e), time).d - map(p - vec3f(0.0, 0.0, e), time).d
    );
    return normalize(n);
}

fn raymarch(ro: vec3f, rd: vec3f, time: f32) -> Hit {
    var t = 0.0;
    var h = Hit(1000.0, 0);
    for (var i = 0; i < 110; i++) {
        let p = ro + rd * t;
        h = map(p, time);
        if h.d < 0.001 || t > 45.0 { break; }
        t += h.d * 0.88;
    }
    h.d = t;
    if t > 45.0 { h.mat = 0; }
    return h;
}

fn starfield(rd: vec3f, time: f32) -> vec3f {
    let p = rd * 110.0;
    let cell = floor(p);
    let rnd = hash31(cell);
    var col = vec3f(0.0);
    if rnd > 0.985 {
        let center = vec3f(hash31(cell + 1.0), hash31(cell + 2.0), hash31(cell + 3.0));
        let d = length(fract(p) - center);
        let tw = 0.6 + 0.4 * sin(time * (1.4 + rnd * 3.0) + rnd * 6.28);
        let s = smoothstep(0.06, 0.0, d) * tw;
        let tint = mix(vec3f(1.0, 0.95, 0.85), vec3f(0.72, 0.86, 1.0), hash31(cell + 7.0));
        col += tint * s;
    }
    if rnd > 0.9972 {
        let center = vec3f(hash31(cell + 4.0), hash31(cell + 5.0), hash31(cell + 6.0));
        let d = length(fract(p) - center);
        col += vec3f(1.0, 0.95, 0.9) * smoothstep(0.11, 0.0, d) * 0.9;
    }
    return col;
}

fn nebula(rd: vec3f, time: f32) -> vec3f {
    let y = rd.y;
    let n1 = sin(rd.x * 4.0 + rd.z * 2.0 + time * 0.01) * 0.5 + 0.5;
    let n2 = sin(rd.x * 1.5 - rd.z * 3.5 + 1.2) * 0.5 + 0.5;
    let band = smoothstep(0.10, 0.50, y) * (1.0 - smoothstep(0.55, 0.95, y));
    let purple = vec3f(0.35, 0.15, 0.55) * n1;
    let blue = vec3f(0.10, 0.22, 0.60) * n2;
    let pink = vec3f(0.55, 0.20, 0.45) * (1.0 - n2);
    return (purple + blue + pink * 0.3) * band * 0.12;
}

fn sky(rd: vec3f, time: f32) -> vec3f {
    let y = clamp(rd.y * 0.5 + 0.5, 0.0, 1.0);
    let tod = u.params2.y; // local time of day 0..24

    let night_w = 1.0 - smoothstep(4.5, 6.0, tod) + smoothstep(20.5, 22.0, tod);
    let dawn_w  = smoothstep(4.5, 6.0, tod) * (1.0 - smoothstep(7.0, 8.5, tod));
    let day_w   = smoothstep(7.0, 8.5, tod) * (1.0 - smoothstep(17.0, 19.0, tod));
    let dusk_w  = smoothstep(17.0, 19.0, tod) * (1.0 - smoothstep(20.5, 22.0, tod));

    let night_top = vec3f(0.01, 0.015, 0.06);
    let night_mid = vec3f(0.05, 0.05, 0.16);
    let night_hor = vec3f(0.10, 0.08, 0.20);
    let night_warm = vec3f(0.10, 0.08, 0.25);

    let dawn_top = vec3f(0.20, 0.28, 0.55);
    let dawn_mid = vec3f(0.75, 0.45, 0.55);
    let dawn_hor = vec3f(1.00, 0.62, 0.35);
    let dawn_warm = vec3f(0.90, 0.45, 0.30);

    let day_top = vec3f(0.18, 0.42, 0.90);
    let day_mid = vec3f(0.45, 0.68, 0.95);
    let day_hor = vec3f(0.85, 0.90, 1.00);
    let day_warm = vec3f(0.95, 0.85, 0.70);

    let dusk_top = vec3f(0.05, 0.03, 0.16);
    let dusk_mid = vec3f(0.28, 0.12, 0.35);
    let dusk_hor = vec3f(0.98, 0.45, 0.24);
    let dusk_warm = vec3f(0.70, 0.25, 0.30);

    let top = night_top * night_w + dawn_top * dawn_w + day_top * day_w + dusk_top * dusk_w;
    let mid = night_mid * night_w + dawn_mid * dawn_w + day_mid * day_w + dusk_mid * dusk_w;
    let skyline = night_hor * night_w + dawn_hor * dawn_w + day_hor * day_w + dusk_hor * dusk_w;
    let warm = night_warm * night_w + dawn_warm * dawn_w + day_warm * day_w + dusk_warm * dusk_w;

    var col = mix(skyline, mid, smoothstep(0.34, 0.62, y));
    col = mix(col, top, smoothstep(0.62, 1.0, y));
    col += warm * pow(1.0 - abs(rd.y - 0.06), 10.0) * 0.22;
    col += nebula(rd, time) * (0.4 + 0.9 * night_w + 0.35 * dusk_w);
    let star_vis = clamp(night_w + dusk_w * 0.7 + dawn_w * 0.2, 0.0, 1.0);
    col += starfield(rd, time) * smoothstep(0.30, 0.82, y) * 1.35 * star_vis;

    let moon_dir = normalize(vec3f(-0.55, 0.45, -0.7));
    let md = acos(clamp(dot(rd, moon_dir), -1.0, 1.0));
    let moon_vis = clamp(night_w + dusk_w * 0.5, 0.0, 1.0);
    col += vec3f(0.98, 0.95, 0.88) * smoothstep(0.055, 0.045, md) * 1.6 * moon_vis;
    col += vec3f(0.45, 0.42, 0.78) * (0.016 / (md + 0.03)) * moon_vis;

    let sun_dir = normalize(vec3f(0.45, 0.35, -0.65));
    let sd = acos(clamp(dot(rd, sun_dir), -1.0, 1.0));
    let sun_vis = clamp(day_w + dawn_w * 0.8, 0.0, 1.0);
    col += vec3f(1.0, 0.95, 0.75) * smoothstep(0.07, 0.04, sd) * 2.0 * sun_vis;
    col += vec3f(1.0, 0.75, 0.35) * (0.02 / (sd + 0.03)) * sun_vis;

    let pdir = normalize(vec3f(0.7, 0.18, -0.6));
    let pd = acos(clamp(dot(rd, pdir), -1.0, 1.0));
    col += vec3f(0.35, 0.25, 0.70) * (0.004 / (pd + 0.04)) * (0.4 + night_w);
    return col;
}

fn sample_block(tex_index: i32, uv: vec2f) -> vec4f {
    return textureSample(block_tex, block_sampler, fract(uv), tex_index);
}

fn block_color(mat: i32, p: vec3f, n: vec3f, time: f32) -> vec4f {
    let an = abs(n);
    var uv = vec2f(0.0);
    if an.y >= an.x && an.y >= an.z { uv = p.xz; } else if an.x >= an.z { uv = p.zy; } else { uv = p.xy; }
    uv = uv - floor(uv / 1.0) * 1.0;

    if mat == 2 { // grass block
        if n.y > 0.5 {
            let t = sample_block(TEX_GRASS_TOP, uv);
            return vec4f(t.rgb * vec3f(0.72, 0.95, 0.62), t.a);
        } else if n.y < -0.5 {
            return sample_block(TEX_DIRT, uv);
        } else {
            return sample_block(TEX_GRASS_SIDE, uv);
        }
    }
    if mat == 1 { // island body
        let local_y = p.y - sin(time * 0.7) * 0.05;
        if n.y > 0.5 && local_y > -0.2 { return sample_block(TEX_DIRT, uv); }
        if local_y < -1.2 || n.y < -0.4 {
            let stone = sample_block(TEX_STONE, uv).rgb;
            let moss = stone * vec3f(0.75, 0.9, 0.72);
            let k = smoothstep(-0.8, -0.2, local_y) * (0.5 + 0.5 * n.y);
            return vec4f(mix(stone, moss, k * 0.25), 1.0);
        }
        let dirt = sample_block(TEX_DIRT, uv).rgb;
        let stone = sample_block(TEX_STONE, uv).rgb;
        let k = smoothstep(-0.1, -1.5, local_y);
        return vec4f(mix(dirt, stone, k), 1.0);
    }
    if mat == 3 { // log
        if an.y > 0.5 { return sample_block(TEX_OAK_LOG_TOP, uv); }
        return sample_block(TEX_OAK_LOG, uv);
    }
    if mat == 4 { // leaves
        let t = sample_block(TEX_OAK_LEAVES, uv);
        let a = max(t.a, 0.78);
        return vec4f(t.rgb * vec3f(0.50, 0.95, 0.46), a);
    }
    if mat == 5 { // lamp
        return sample_block(TEX_GLOWSTONE, uv);
    }
    if mat == 6 { // pond water
        let ripple = sin((p.x + time * 0.6) * 6.0) * 0.04 + sin((p.z - time * 0.4) * 5.0) * 0.04;
        let base = vec3f(0.18, 0.45, 0.78) + ripple;
        return vec4f(base, 0.9);
    }
    if mat == 7 { // waterfall
        let flow = fract(p.y * 1.8 + time * 1.6);
        let streak = smoothstep(0.0, 0.2, flow) * (1.0 - smoothstep(0.6, 1.0, flow));
        let base = mix(vec3f(0.35, 0.68, 0.95), vec3f(0.75, 0.92, 1.0), streak);
        return vec4f(base, 0.85);
    }
    if mat == 8 { // flowers (use leaves texture tinted)
        let t = sample_block(TEX_OAK_LEAVES, uv).rgb;
        let id = floor(p.x * 2.0 + p.z * 3.0);
        let tint = mix(vec3f(0.95, 0.35, 0.55), vec3f(0.95, 0.82, 0.30), fract(id * 0.37));
        return vec4f(mix(t * vec3f(0.3,0.8,0.3), tint, 0.75), 1.0);
    }
    if mat == 9 { // crystal
        let t = sample_block(TEX_GLOWSTONE, uv).rgb;
        return vec4f(mix(vec3f(0.45, 0.75, 1.0), t, 0.15), 1.0);
    }
    return vec4f(0.5, 0.4, 0.3, 1.0);
}

fn fireflies(ro: vec3f, rd: vec3f, time: f32, tmax: f32) -> vec3f {
    var glow = vec3f(0.0);
    let base = array<vec3f, 12>(
        vec3f(-1.4, 0.55, -0.2), vec3f(0.8, 0.75, 0.2), vec3f(-0.2, 0.95, 1.1),
        vec3f(1.5, 0.50, -0.4), vec3f(-0.6, 0.70, -1.2), vec3f(0.2, 1.20, -0.1),
        vec3f(-1.8, 0.45, 0.9), vec3f(1.0, 1.05, 0.9), vec3f(-0.9, 1.25, 0.3),
        vec3f(0.4, 0.60, -1.4), vec3f(2.2, 0.9, 1.5), vec3f(-2.3, 0.8, -0.6)
    );
    for (var i = 0; i < 12; i++) {
        let fi = f32(i);
        let p = base[i] + vec3f(
            sin(time * (0.7 + fi * 0.07) + fi * 1.7) * 0.35,
            sin(time * (1.1 + fi * 0.05) + fi * 0.9) * 0.18,
            cos(time * (0.6 + fi * 0.06) + fi * 1.3) * 0.35
        );
        let v = p - ro;
        let t = dot(v, rd);
        if t > 0.0 && t < tmax {
            let closest = ro + rd * t;
            let d = length(p - closest);
            let pulse = 0.55 + 0.45 * sin(time * 2.2 + fi * 1.9);
            let core = 0.0008 / (d * d + 0.0008);
            let halo = 0.02 / (d + 0.06);
            let c = mix(vec3f(1.0, 0.85, 0.35), vec3f(0.70, 0.60, 1.0), fract(fi * 0.37));
            glow += c * (core * 0.02 + halo * 0.06) * pulse;
        }
    }
    return glow;
}

@fragment fn fs_main(in: Out) -> @location(0) vec4f {
    let time = u.params.x;
    let aspect = max(u.params.y / max(u.params.z, 1.0), 0.1);
    let yaw = radians(u.params.w) * 0.08 + time * 0.045;
    let pitch = clamp(radians(u.params2.x) * 0.05 - 0.08, -0.30, 0.22);

    let uv = in.uv * vec2f(aspect, 1.0);
    let bob = 2.05 + sin(time * 0.25) * 0.08;
    let radius = 7.8 + sin(time * 0.12) * 0.15;
    let ro = vec3f(sin(yaw) * radius, bob + pitch * 2.0, cos(yaw) * radius);
    let target_pos = vec3f(0.0, -0.10, 0.0);
    let forward = normalize(target_pos - ro);
    let right = normalize(cross(vec3f(0.0, 1.0, 0.0), forward));
    let up = cross(forward, right);
    let rd = normalize(forward * 1.75 + right * uv.x + up * uv.y);

    var col = sky(rd, time);
    let hit = raymarch(ro, rd, time);
    var scene_t = 45.0;
    if hit.mat > 0 {
        scene_t = hit.d;
        let p = ro + rd * hit.d;
        let n = normal(p, time);
        let tod = u.params2.y;
        let day_w = smoothstep(7.0, 8.5, tod) * (1.0 - smoothstep(17.0, 19.0, tod));
        let sun = normalize(mix(vec3f(-0.6, 0.7, -0.4), vec3f(0.3, 1.0, -0.2), day_w));
        let fill = normalize(vec3f(0.5, 0.2, 0.7));
        let diff = max(dot(n, sun), 0.0);
        let back = max(dot(n, fill), 0.0) * 0.22;
        let amb = mix(0.28, 0.42, day_w);
        let tex = block_color(hit.mat, p, n, time);
        var base = tex.rgb;
        let flicker = 0.90 + 0.10 * sin(time * 7.0) * sin(time * 11.3 + 0.4);
        var lit = base * (amb + diff * (0.95 + 0.25 * day_w) + back);
        if hit.mat == 5 {
            lit = base * (1.9 * flicker) + vec3f(0.25, 0.14, 0.03) * flicker;
        }
        if hit.mat == 6 {
            let fres = pow(1.0 - max(dot(n, -rd), 0.0), 4.0);
            lit = mix(lit, sky(reflect(rd, n), time), 0.25 + fres * 0.35);
            lit += vec3f(0.12, 0.25, 0.35) * diff;
        }
        if hit.mat == 7 {
            lit = base * (0.8 + 0.4 * diff) + vec3f(0.10, 0.18, 0.28);
        }
        if hit.mat == 9 {
            lit = base * (0.6 + 0.6 * diff) + vec3f(0.35, 0.65, 1.0) * (0.25 + 0.25 * sin(time * 1.5 + p.y * 3.0));
        }
        lit += vec3f(1.0, 0.42, 0.24) * pow(1.0 - max(dot(n, -rd), 0.0), 4.0) * 0.16;

        let lamp1 = vec3f(1.20, 1.03 + sin(time * 0.7) * 0.05, 1.05);
        let lamp2 = vec3f(-0.72, 0.78 + sin(time * 0.7) * 0.05, -0.25);
        let to1 = lamp1 - p; let d1 = length(to1);
        let to2 = lamp2 - p; let d2 = length(to2);
        let l1 = max(dot(n, normalize(to1)), 0.0) * (0.9 / (1.0 + d1 * d1));
        let l2 = max(dot(n, normalize(to2)), 0.0) * (0.7 / (1.0 + d2 * d2));
        lit += vec3f(1.0, 0.75, 0.35) * (l1 + l2) * 0.35 * flicker;

        let fog = smoothstep(10.0, 45.0, hit.d);
        col = mix(lit, col, fog);
    }

    col += fireflies(ro, rd, time, scene_t);
    let v = in.uv * vec2f(aspect, 1.0);
    col *= 1.0 - 0.10 * dot(v, v);
    col = pow(max(col, vec3f(0.0)), vec3f(0.97));
    return vec4f(col, 1.0);
}
