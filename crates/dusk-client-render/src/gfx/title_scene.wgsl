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

fn sdBox(p: vec3f, b: vec3f) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec3f(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
}

struct Hit { d: f32, mat: i32 };

fn map(p: vec3f, time: f32) -> Hit {
    var h = Hit(1000.0, 0);
    let bob = sin(time * 0.7) * 0.05;
    let q = p - vec3f(0.0, bob, 0.0);

    // Layered island body (Minecraft-like blocky tiers), kept as boxes.
    let top  = sdBox(q - vec3f(0.0, -0.10, 0.0), vec3f(2.3, 0.24, 2.3));
    let mid  = sdBox(q - vec3f(0.1, -0.62, 0.0), vec3f(1.85, 0.30, 1.75));
    let low  = sdBox(q - vec3f(-0.1, -1.18, 0.15), vec3f(1.25, 0.30, 1.05));
    let tip  = sdBox(q - vec3f(0.0, -1.74, 0.0), vec3f(0.68, 0.30, 0.64));
    let tip2 = sdBox(q - vec3f(0.05, -2.22, -0.05), vec3f(0.30, 0.20, 0.28));
    let island = min(min(min(top, mid), min(low, tip)), tip2);
    if island < h.d { h = Hit(island, 1); }

    // Grass cap sits on top of the island (top surface ~ y=0.14).
    let grass = sdBox(q - vec3f(0.0, 0.18, 0.0), vec3f(2.10, 0.08, 2.10));
    if grass < h.d { h = Hit(grass, 2); }

    // Oak-like tree: trunk rooted into the grass cap.
    let trunk = sdBox(q - vec3f(-0.95, 0.62, -0.55), vec3f(0.12, 0.36, 0.12));
    if trunk < h.d { h = Hit(trunk, 3); }
    let l1 = sdBox(q - vec3f(-0.95, 1.08, -0.55), vec3f(0.50, 0.18, 0.50));
    let l2 = sdBox(q - vec3f(-0.95, 1.42, -0.55), vec3f(0.36, 0.16, 0.36));
    let l3 = sdBox(q - vec3f(-0.95, 1.70, -0.55), vec3f(0.18, 0.12, 0.18));
    let leaves = min(l1, min(l2, l3));
    if leaves < h.d { h = Hit(leaves, 4); }

    // A smaller bush.
    let bush = sdBox(q - vec3f(1.15, 0.40, -0.85), vec3f(0.30, 0.18, 0.30));
    if bush < h.d { h = Hit(bush, 4); }

    // Lantern post.
    let post = sdBox(q - vec3f(1.15, 0.52, 0.85), vec3f(0.05, 0.30, 0.05));
    if post < h.d { h = Hit(post, 3); }
    let lamp = sdBox(q - vec3f(1.15, 0.90, 0.85), vec3f(0.11, 0.13, 0.11));
    if lamp < h.d { h = Hit(lamp, 5); }

    // Mini assistant bot strolling around the grass cap.
    let walk_a = time * 0.32;
    let bot_pos = vec3f(cos(walk_a) * 1.92, 0.26, sin(walk_a) * 1.88);
    let step = sin(time * 6.5);
    let fwd = normalize(vec3f(-sin(walk_a), 0.0, cos(walk_a)));
    let side = normalize(vec3f(fwd.z, 0.0, -fwd.x));
    let bp = q - bot_pos - vec3f(0.0, abs(step) * 0.025, 0.0);
    let bl = vec3f(dot(bp, side), bp.y, dot(bp, fwd));
    let legL = sdBox(bl - vec3f(-0.045, 0.045, step * 0.045), vec3f(0.035, 0.045, 0.035));
    let legR = sdBox(bl - vec3f( 0.045, 0.045, -step * 0.045), vec3f(0.035, 0.045, 0.035));
    let torso = sdBox(bl - vec3f(0.0, 0.165, 0.0), vec3f(0.085, 0.075, 0.055));
    let armL = sdBox(bl - vec3f(-0.115, 0.165, -step * 0.040), vec3f(0.025, 0.060, 0.028));
    let armR = sdBox(bl - vec3f( 0.115, 0.165,  step * 0.040), vec3f(0.025, 0.060, 0.028));
    let head = sdBox(bl - vec3f(0.0, 0.295, 0.0), vec3f(0.10, 0.075, 0.09));
    let face = sdBox(bl - vec3f(0.0, 0.295, 0.086), vec3f(0.072, 0.046, 0.012));
    let ant = sdBox(bl - vec3f(0.0, 0.395, 0.0), vec3f(0.012, 0.035, 0.012));
    let bot_shell = min(min(min(legL, legR), min(torso, min(armL, armR))), min(min(head, face), ant));
    if bot_shell < h.d { h = Hit(bot_shell, 7); }
    let eyeL = sdBox(bl - vec3f(-0.032, 0.305, 0.099), vec3f(0.016, 0.018, 0.006));
    let eyeR = sdBox(bl - vec3f( 0.032, 0.305, 0.099), vec3f(0.016, 0.018, 0.006));
    let antTip = sdBox(bl - vec3f(0.0, 0.435, 0.0), vec3f(0.025, 0.020, 0.025));
    let bot_glow = min(min(eyeL, eyeR), antTip);
    if bot_glow < h.d { h = Hit(bot_glow, 8); }

    // Small cube moon orbiting the island.
    let moon_a = time * 0.45;
    let moon_pos = vec3f(cos(moon_a) * 3.1, 1.35 + sin(moon_a * 1.3) * 0.18, sin(moon_a) * 3.1);
    let moon = sdBox(q - moon_pos, vec3f(0.24, 0.24, 0.24));
    if moon < h.d { h = Hit(moon, 6); }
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
    for (var i = 0; i < 96; i++) {
        let p = ro + rd * t;
        h = map(p, time);
        if h.d < 0.001 || t > 42.0 { break; }
        t += h.d * 0.9;
    }
    h.d = t;
    if t > 42.0 { h.mat = 0; }
    return h;
}

fn starfield(rd: vec3f, time: f32) -> vec3f {
    let p = rd * 100.0;
    let cell = floor(p);
    let rnd = hash31(cell);
    var col = vec3f(0.0);
    if rnd > 0.988 {
        let center = vec3f(hash31(cell + 1.0), hash31(cell + 2.0), hash31(cell + 3.0));
        let d = length(fract(p) - center);
        let tw = 0.65 + 0.35 * sin(time * (1.5 + rnd * 3.0) + rnd * 6.28);
        let s = smoothstep(0.065, 0.0, d) * tw;
        let tint = mix(vec3f(1.0, 0.95, 0.85), vec3f(0.75, 0.85, 1.0), hash31(cell + 7.0));
        col += tint * s;
    }
    if rnd > 0.9975 {
        let center = vec3f(hash31(cell + 4.0), hash31(cell + 5.0), hash31(cell + 6.0));
        let d = length(fract(p) - center);
        col += vec3f(1.0, 0.95, 0.9) * smoothstep(0.12, 0.0, d) * 0.8;
    }
    return col;
}

fn nebula(rd: vec3f) -> vec3f {
    let y = rd.y;
    let n1 = sin(rd.x * 4.0 + rd.z * 2.0) * 0.5 + 0.5;
    let n2 = sin(rd.x * 1.5 - rd.z * 3.5 + 1.2) * 0.5 + 0.5;
    let band = smoothstep(0.15, 0.55, y) * (1.0 - smoothstep(0.55, 0.95, y));
    let purple = vec3f(0.35, 0.15, 0.55) * n1;
    let blue = vec3f(0.10, 0.20, 0.55) * n2;
    return (purple + blue) * band * 0.10;
}

fn background_sun(rd: vec3f, time: f32) -> vec3f {
    // A blocky cube sun in the background, framed behind the island and following
    // the title camera's yaw so it stays in view as the camera orbits.
    let yaw = radians(u.params.w) * 0.10 + time * 0.055;
    let base = vec3f(-sin(yaw), 0.0, -cos(yaw));
    let side = vec3f(cos(yaw), 0.0, -sin(yaw));
    let center = normalize(base * 0.92 + vec3f(0.0, 0.08, 0.0) + side * 0.22);
    let up = vec3f(0.0, 1.0, 0.0);
    let right = normalize(cross(up, center));
    let up2 = cross(center, right);
    let local = rd - center * dot(rd, center);
    let q = abs(vec2f(dot(local, right), dot(local, up2))) - vec2f(0.052, 0.052);
    let d = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0);
    let vis = smoothstep(-0.15, 0.05, rd.y);

    // cube face + warm bevelled edge + square glow
    var c = vec3f(1.0, 0.82, 0.42) * smoothstep(0.008, -0.004, d) * 1.5;
    c += vec3f(1.0, 0.55, 0.20) * smoothstep(0.012, 0.002, abs(d)) * 0.30;
    c += vec3f(1.0, 0.58, 0.22) * (0.0045 / (max(d, 0.0) * max(d, 0.0) + 0.0025)) * 0.25;
    c += vec3f(1.0, 0.88, 0.58) * smoothstep(0.14, 0.0, d) * 0.22;
    return c * vis;
}

fn sky(rd: vec3f, time: f32) -> vec3f {
    let y = clamp(rd.y * 0.5 + 0.5, 0.0, 1.0);
    let tod = u.params2.y; // local time of day 0..24

    // weights for four phases: night, dawn, day, dusk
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
    col += warm * pow(1.0 - abs(rd.y - 0.06), 10.0) * 0.20;
    col += nebula(rd) * (0.4 + 0.8 * night_w + 0.3 * dusk_w);

    let star_vis = clamp(night_w + dusk_w * 0.7 + dawn_w * 0.2, 0.0, 1.0);
    col += starfield(rd, time) * smoothstep(0.30, 0.82, y) * 1.25 * star_vis;
    col += background_sun(rd, time);
    return col;
}

fn sample_block(tex_index: i32, uv: vec2f) -> vec4f {
    return textureSample(block_tex, block_sampler, fract(uv), tex_index);
}

fn block_color(mat: i32, p: vec3f, n: vec3f, time: f32) -> vec4f {
    // Triplanar-ish face UVs, snapped to block grid for a Minecraft feel.
    let an = abs(n);
    var uv = vec2f(0.0);
    if an.y >= an.x && an.y >= an.z {
        uv = p.xz;
    } else if an.x >= an.z {
        uv = p.zy;
    } else {
        uv = p.xy;
    }
    // snap to a 1-block grid
    uv = uv - floor(uv / 1.0) * 1.0;

    if mat == 2 { // grass block: top/side/bottom
        if n.y > 0.5 {
            let t = sample_block(TEX_GRASS_TOP, uv);
            return vec4f(t.rgb * vec3f(0.72, 0.95, 0.62), t.a);
        } else if n.y < -0.5 {
            return sample_block(TEX_DIRT, uv);
        } else {
            let t = sample_block(TEX_GRASS_SIDE, uv);
            return vec4f(t.rgb, t.a);
        }
    }
    if mat == 1 { // island body: dirt near top, stone below
        let local_y = p.y - sin(time * 0.7) * 0.05;
        if n.y > 0.5 && local_y > -0.3 {
            return sample_block(TEX_DIRT, uv);
        }
        if local_y < -1.2 || n.y < -0.5 {
            return sample_block(TEX_STONE, uv);
        }
        // blend dirt/stone by height
        let dirt = sample_block(TEX_DIRT, uv).rgb;
        let stone = sample_block(TEX_STONE, uv).rgb;
        let k = smoothstep(-0.2, -1.4, local_y);
        return vec4f(mix(dirt, stone, k), 1.0);
    }
    if mat == 3 { // log
        if an.y > 0.5 { return sample_block(TEX_OAK_LOG_TOP, uv); }
        return sample_block(TEX_OAK_LOG, uv);
    }
    if mat == 4 { // leaves
        let t = sample_block(TEX_OAK_LEAVES, uv);
        // keep it opaque-ish for title scene (avoids holes)
        let a = max(t.a, 0.75);
        return vec4f(t.rgb * vec3f(0.52, 0.95, 0.48), a);
    }
    if mat == 5 { // glowstone/lamp
        return sample_block(TEX_GLOWSTONE, uv);
    }
    if mat == 6 { // moon
        let t = sample_block(TEX_STONE, uv);
        return vec4f(mix(t.rgb, vec3f(0.95, 0.94, 0.90), 0.72), 1.0);
    }
    if mat == 7 { // mini assistant bot shell
        let t = sample_block(TEX_STONE, uv);
        return vec4f(t.rgb * vec3f(0.22, 0.28, 0.38), 1.0);
    }
    if mat == 8 { // bot eyes and antenna light
        return vec4f(vec3f(0.40, 0.95, 1.0), 1.0);
    }
    return vec4f(0.5, 0.4, 0.3, 1.0);
}

fn fireflies(ro: vec3f, rd: vec3f, time: f32, tmax: f32) -> vec3f {
    var glow = vec3f(0.0);
    let base = array<vec3f, 10>(
        vec3f(-1.4, 0.55, -0.2), vec3f(0.8, 0.75, 0.2), vec3f(-0.2, 0.95, 1.1),
        vec3f(1.5, 0.50, -0.4), vec3f(-0.6, 0.70, -1.2), vec3f(0.2, 1.20, -0.1),
        vec3f(-1.8, 0.45, 0.9), vec3f(1.0, 1.05, 0.9), vec3f(-0.9, 1.25, 0.3), vec3f(0.4, 0.60, -1.4)
    );
    for (var i = 0; i < 10; i++) {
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
            let c = mix(vec3f(1.0, 0.85, 0.35), vec3f(0.75, 0.55, 1.0), fract(fi * 0.37));
            glow += c * (core * 0.02 + halo * 0.06) * pulse;
        }
    }
    return glow;
}

@fragment fn fs_main(in: Out) -> @location(0) vec4f {
    let time = u.params.x;
    let aspect = max(u.params.y / max(u.params.z, 1.0), 0.1);
    let yaw = radians(u.params.w) * 0.10 + time * 0.055;
    let pitch = clamp(radians(u.params2.x) * 0.06 - 0.10, -0.35, 0.25);

    let uv = in.uv * vec2f(aspect, 1.0);
    let bob = 2.0 + sin(time * 0.25) * 0.06;
    let ro = vec3f(sin(yaw) * 7.8, bob + pitch * 2.0, cos(yaw) * 7.8);
    let target_pos = vec3f(0.0, -0.15, 0.0);
    let forward = normalize(target_pos - ro);
    let right = normalize(cross(vec3f(0.0, 1.0, 0.0), forward));
    let up = cross(forward, right);
    let rd = normalize(forward * 1.75 + right * uv.x + up * uv.y);

    var col = sky(rd, time);
    let hit = raymarch(ro, rd, time);
    var scene_t = 40.0;
    if hit.mat > 0 {
        scene_t = hit.d;
        let p = ro + rd * hit.d;
        let n = normal(p, time);
        let sun = normalize(vec3f(-0.6, 0.8, -0.4));
        let fill = normalize(vec3f(0.5, 0.2, 0.7));
        let diff = max(dot(n, sun), 0.0);
        let back = max(dot(n, fill), 0.0) * 0.22;
        let amb = 0.30;

        let tex = block_color(hit.mat, p, n, time);
        var base = tex.rgb;

        let flicker = 0.90 + 0.10 * sin(time * 7.0) * sin(time * 11.3 + 0.4);
        var lit = base * (amb + diff * 0.95 + back);
        if hit.mat == 5 {
            lit = base * (1.8 * flicker) + vec3f(0.25, 0.14, 0.03) * flicker;
        }
        if hit.mat == 6 {
            let moon_light = 0.65 + 0.35 * max(dot(n, sun), 0.0);
            lit = base * moon_light + vec3f(0.22, 0.22, 0.26) * pow(1.0 - max(dot(n, -rd), 0.0), 2.0);
        }
        if hit.mat == 8 {
            lit = base * 1.2 + vec3f(0.02, 0.08, 0.10);
        }
        lit += vec3f(1.0, 0.42, 0.24) * pow(1.0 - max(dot(n, -rd), 0.0), 4.0) * 0.18;

        let lamp_pos = vec3f(1.15, 0.95 + sin(time * 0.7) * 0.05, 0.85);
        let to_lamp = lamp_pos - p;
        let lamp_dist = length(to_lamp);
        let lamp = max(dot(n, normalize(to_lamp)), 0.0) * (0.8 / (1.0 + lamp_dist * lamp_dist));
        lit += vec3f(1.0, 0.75, 0.35) * lamp * 0.35 * flicker;

        let fog = smoothstep(10.0, 40.0, hit.d);
        col = mix(lit, col, fog);
    }

    col += fireflies(ro, rd, time, scene_t);
    let v = in.uv * vec2f(aspect, 1.0);
    col *= 1.0 - 0.10 * dot(v, v);
    return vec4f(col, 1.0);
}
