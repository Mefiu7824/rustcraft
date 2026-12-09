//! WGSL shaders for direct-to-surface WGPU rendering (terrain, sky, portals, entities, post-FX, HUD).
//! Single color target (no linear-depth MRT or compute readback).

pub(super) const WORLD_SHADER: &str = r#"
struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_position: vec4<f32>,
    camera_pitch: vec4<f32>,
    sky_top: vec4<f32>,
    sky_bot: vec4<f32>,
    fog_color: vec4<f32>,
    sun_dir: vec4<f32>,
    moon_dir: vec4<f32>,
    clip_plane: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var textures: texture_2d_array<f32>;
@group(0) @binding(2) var texture_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) light: vec4<f32>,
    @location(3) texture_layer: u32,
    @location(4) y_offset: f32,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) texture_layer: u32,
    @location(2) light_color: vec3<f32>,
    @location(3) world_position: vec3<f32>,
};

@vertex
fn world_vertex(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    let pos = vec3<f32>(input.position.x, input.position.y + input.y_offset, input.position.z);
    let clip = globals.view_proj * vec4<f32>(pos, 1.0);
    // DLACZEGO: Mat4::perspective produces OpenGL [-1, 1] NDC Z; remap to WGPU [0, 1].
    output.position = vec4<f32>(clip.x, clip.y, clip.z * 0.5 + clip.w * 0.5, clip.w);
    output.uv = input.uv;
    output.texture_layer = input.texture_layer;
    output.world_position = pos;

    let daylight = globals.camera_pitch.w;
    let sky_ambient = mix(vec3<f32>(0.05, 0.07, 0.14), globals.sky_bot.xyz, clamp(daylight * 1.1, 0.0, 1.0));
    let sun_color = mix(vec3<f32>(0.14, 0.18, 0.28), vec3<f32>(1.06, 0.98, 0.88), clamp(daylight, 0.0, 1.0));
    let sky_factor = pow(input.light.y, 1.25);
    let natural_light = (sun_color * 0.85 + sky_ambient * 0.35) * (sky_factor * daylight);

    let torch_color = vec3<f32>(1.30, 0.88, 0.42);
    let block_factor = pow(input.light.z, 1.15);
    let torch_light = torch_color * block_factor;

    let cave_ambient = vec3<f32>(0.045, 0.045, 0.055);
    let brightness = globals.fog_color.w;
    let ambient_boost = brightness * 0.16;
    let bright_scale = 1.0 + brightness * 0.22;

    let total_light = (natural_light + torch_light + cave_ambient + vec3<f32>(ambient_boost)) * input.light.x * bright_scale;
    output.light_color = clamp(total_light, vec3<f32>(0.04), vec3<f32>(1.45));
    return output;
}

@fragment
fn world_fragment(input: VertexOutput) -> @location(0) vec4<f32> {
    let texel = textureSample(textures, texture_sampler, input.uv, i32(input.texture_layer));
    if (dot(input.world_position, globals.clip_plane.xyz) + globals.clip_plane.w < 0.0) {
        discard;
    }
    let distance_to_camera = distance(input.world_position, globals.camera_position.xyz);
    let lit = texel.rgb * input.light_color;
    let max_fog_dist = select(globals.camera_pitch.z, 180.0, globals.camera_pitch.z <= 0.0);
    let fog_t = clamp((distance_to_camera - max_fog_dist * 0.45) / (max_fog_dist * 0.55), 0.0, 1.0) * globals.camera_pitch.y;
    let final_rgb = mix(lit, globals.fog_color.xyz, fog_t);
    return vec4<f32>(final_rgb, 1.0);
}

@fragment
fn world_fragment_cutout(input: VertexOutput) -> @location(0) vec4<f32> {
    let texel = textureSample(textures, texture_sampler, input.uv, i32(input.texture_layer));
    if (dot(input.world_position, globals.clip_plane.xyz) + globals.clip_plane.w < 0.0) {
        discard;
    }
    let distance_to_camera = distance(input.world_position, globals.camera_position.xyz);
    if (texel.a < 0.1 && distance_to_camera < 120.0) {
        discard;
    }
    let lit = texel.rgb * input.light_color;
    let max_fog_dist = select(globals.camera_pitch.z, 180.0, globals.camera_pitch.z <= 0.0);
    let fog_t = clamp((distance_to_camera - max_fog_dist * 0.45) / (max_fog_dist * 0.55), 0.0, 1.0) * globals.camera_pitch.y;
    let final_rgb = mix(lit, globals.fog_color.xyz, fog_t);
    return vec4<f32>(final_rgb, 1.0);
}

@fragment
fn world_fragment_trans(input: VertexOutput) -> @location(0) vec4<f32> {
    let texel = textureSample(textures, texture_sampler, input.uv, i32(input.texture_layer));
    if (dot(input.world_position, globals.clip_plane.xyz) + globals.clip_plane.w < 0.0) {
        discard;
    }
    let distance_to_camera = distance(input.world_position, globals.camera_position.xyz);
    let lit = texel.rgb * input.light_color;
    let max_fog_dist = select(globals.camera_pitch.z, 180.0, globals.camera_pitch.z <= 0.0);
    let fog_t = clamp((distance_to_camera - max_fog_dist * 0.45) / (max_fog_dist * 0.55), 0.0, 1.0) * globals.camera_pitch.y;
    let final_rgb = mix(lit, globals.fog_color.xyz, fog_t);
    let alpha = select(1.0, 0.48, input.texture_layer == 8u || input.texture_layer == 19u);
    return vec4<f32>(final_rgb, alpha);
}

struct SkyOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn sky_vertex(@builtin(vertex_index) index: u32) -> SkyOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0)
    );
    var output: SkyOutput;
    let position = positions[index];
    output.position = vec4<f32>(position, 1.0, 1.0);
    output.ndc = position;
    return output;
}

@fragment
fn sky_fragment(input: SkyOutput) -> @location(0) vec4<f32> {
    let ray_dir = normalize((globals.inv_view_proj * vec4<f32>(input.ndc.x, input.ndc.y, 1.0, 1.0)).xyz);

    let t = clamp(ray_dir.y * 0.8 + 0.2, 0.0, 1.0);
    var col = mix(globals.sky_bot.xyz, globals.sky_top.xyz, t);

    if (globals.sky_bot.w < 0.5) {
        let sun_dir = normalize(globals.sun_dir.xyz);
        let sun_dot = dot(ray_dir, sun_dir);
        if (sun_dot > 0.993) {
            let sun_disc = smoothstep(0.993, 0.997, sun_dot);
            col = mix(col, vec3<f32>(1.0, 0.98, 0.75), sun_disc);
        }
        if (sun_dot > 0.85) {
            let sun_glow = pow(sun_dot, 32.0) * 0.45;
            col += vec3<f32>(1.0, 0.65, 0.25) * sun_glow;
        }

        let moon_dir = normalize(globals.moon_dir.xyz);
        let moon_dot = dot(ray_dir, moon_dir);
        if (moon_dot > 0.995) {
            let moon_disc = smoothstep(0.995, 0.998, moon_dot);
            col = mix(col, vec3<f32>(0.92, 0.95, 1.0), moon_disc);
        }
        if (moon_dot > 0.90) {
            let moon_glow = pow(moon_dot, 40.0) * 0.25;
            col += vec3<f32>(0.5, 0.65, 0.95) * moon_glow;
        }

        let daylight = globals.camera_pitch.w;
        if (daylight < 0.65 && ray_dir.y > 0.02) {
            let star_alpha = clamp((0.65 - daylight) / 0.50, 0.0, 1.0);
            let star_grid = floor(ray_dir * 160.0);
            let star_rand = fract(sin(dot(star_grid, vec3<f32>(12.9898, 78.233, 45.164))) * 43758.5453);
            if (star_rand > 0.988) {
                let star_bright = (star_rand - 0.988) / 0.012 * star_alpha;
                col += vec3<f32>(star_bright * 0.9, star_bright * 0.95, star_bright * 1.0);
            }
        }
    }

    return vec4<f32>(col, 1.0);
}

"#;

pub(super) const PORTAL_JELLY_SHADER: &str = r#"
struct PortalJellyUniforms {
    view_proj: mat4x4<f32>,
    params: vec4<f32>, // (time, width, height, <0 disabled | 0 overworld | 1 rether)
};

@group(0) @binding(0) var<uniform> portal_fx: PortalJellyUniforms;
@group(0) @binding(1) var portal_tex: texture_2d<f32>;
@group(0) @binding(2) var portal_sampler: sampler;

@vertex
fn portal_jelly_vertex(@location(0) pos: vec3<f32>) -> @builtin(position) vec4<f32> {
    let clip = portal_fx.view_proj * vec4<f32>(pos, 1.0);
    // DLACZEGO: Mat4::perspective produces OpenGL [-1, 1] NDC Z; remap to WGPU [0, 1].
    return vec4<f32>(clip.x, clip.y, clip.z * 0.5 + clip.w * 0.5, clip.w);
}

@fragment
fn portal_jelly_fragment(@builtin(position) frag_pos: vec4<f32>) -> @location(0) vec4<f32> {
    let inv_size = vec2<f32>(
        1.0 / max(portal_fx.params.y, 1.0),
        1.0 / max(portal_fx.params.z, 1.0),
    );
    let uv = frag_pos.xy * inv_size;
    if (portal_fx.params.w < -0.5) {
        return vec4<f32>(textureSample(portal_tex, portal_sampler, uv).rgb, 1.0);
    }
    let t = portal_fx.params.x;

    // Organiczny, żelowaty falujący wobble skalowany do rozdzielczości ekranu.
    let amp = clamp(portal_fx.params.z * 0.0055, 2.2, 6.5);
    let w1 = sin(uv.y * 17.0 + t * 2.15 + sin(uv.x * 9.0 - t * 1.35) * 1.35);
    let w2 = cos(uv.x * 15.0 - t * 1.85 + cos(uv.y * 11.0 + t * 1.15) * 1.30);
    let w3 = sin((uv.x + uv.y) * 23.0 + t * 2.85) * 0.45;
    let wobble_px = vec2<f32>(w1 + w3, w2 - w3) * amp;
    let margin = inv_size * 1.5;
    let max_uv = vec2<f32>(1.0) - margin;
    let base_uv = clamp(uv + wobble_px * inv_size, margin, max_uv);

    // Miękkie 9-punktowe rozmycie nadające lekko niewyraźny, galaretowaty wygląd portalu.
    let blur_scale = clamp(portal_fx.params.z / 360.0, 1.1, 3.0);
    let b1 = inv_size * (1.8 * blur_scale);
    let b2 = inv_size * (3.4 * blur_scale);

    var col = textureSample(portal_tex, portal_sampler, base_uv).rgb * 0.28;
    col += (
        textureSample(portal_tex, portal_sampler, clamp(base_uv + vec2<f32>(b1.x, 0.0), margin, max_uv)).rgb +
        textureSample(portal_tex, portal_sampler, clamp(base_uv - vec2<f32>(b1.x, 0.0), margin, max_uv)).rgb +
        textureSample(portal_tex, portal_sampler, clamp(base_uv + vec2<f32>(0.0, b1.y), margin, max_uv)).rgb +
        textureSample(portal_tex, portal_sampler, clamp(base_uv - vec2<f32>(0.0, b1.y), margin, max_uv)).rgb
    ) * 0.11;
    col += (
        textureSample(portal_tex, portal_sampler, clamp(base_uv + vec2<f32>(b2.x, b2.y), margin, max_uv)).rgb +
        textureSample(portal_tex, portal_sampler, clamp(base_uv + vec2<f32>(-b2.x, b2.y), margin, max_uv)).rgb +
        textureSample(portal_tex, portal_sampler, clamp(base_uv + vec2<f32>(b2.x, -b2.y), margin, max_uv)).rgb +
        textureSample(portal_tex, portal_sampler, clamp(base_uv + vec2<f32>(-b2.x, -b2.y), margin, max_uv)).rgb
    ) * 0.07;

    let disp = wobble_px * inv_size * 0.24;
    let cr = textureSample(portal_tex, portal_sampler, clamp(base_uv + disp, margin, max_uv)).r;
    let cb = textureSample(portal_tex, portal_sampler, clamp(base_uv - disp, margin, max_uv)).b;
    col = vec3<f32>(mix(col.r, cr, 0.30), col.g, mix(col.b, cb, 0.30));

    let wave_sheen = 0.055 + 0.035 * sin(uv.x * 13.0 - uv.y * 19.0 + t * 2.4);
    let tint = select(vec3<f32>(0.58, 0.48, 0.94), vec3<f32>(0.76, 0.36, 0.92), portal_fx.params.w > 0.5);
    col = mix(col, tint, wave_sheen);
    return vec4<f32>(col, 1.0);
}
"#;

pub(super) const ENTITY_SHADER: &str = r#"
struct EntityGlobals {
    view_proj: mat4x4<f32>,
    camera_fog: vec4<f32>,
    fog_color: vec4<f32>,
    clip_plane: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: EntityGlobals;
@group(0) @binding(1) var textures: texture_2d_array<f32>;
@group(0) @binding(2) var texture_sampler: sampler;
@group(0) @binding(3) var skin_textures: texture_2d_array<f32>;
@group(0) @binding(4) var skin_sampler: sampler;

struct EntityInput {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) texture_layer: u32,
    @location(3) color: vec4<f32>,
    @location(4) tint: vec4<f32>,
};

struct EntityOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) texture_layer: u32,
    @location(2) world_pos: vec3<f32>,
    @location(3) color: vec4<f32>,
    @location(4) tint: vec4<f32>,
};

@vertex
fn entity_vertex(input: EntityInput) -> EntityOutput {
    var out: EntityOutput;
    let clip = globals.view_proj * vec4<f32>(input.pos, 1.0);
    out.position = vec4<f32>(clip.x, clip.y, clip.z * 0.5 + clip.w * 0.5, clip.w);
    out.uv = input.uv;
    out.texture_layer = input.texture_layer;
    out.world_pos = input.pos;
    out.color = input.color;
    out.tint = input.tint;
    return out;
}

@fragment
fn entity_fragment(input: EntityOutput) -> @location(0) vec4<f32> {
    // DLACZEGO: Sample both arrays unconditionally before select so textureSample stays in uniform control flow.
    let raw_layer = input.texture_layer;
    let untextured = raw_layer == 0xffffffffu;
    let is_skin_opaque = !untextured && ((raw_layer & 0x40000000u) != 0u);
    let is_skin_overlay = !untextured && ((raw_layer & 0x80000000u) != 0u);
    let is_skin = is_skin_opaque || is_skin_overlay;

    let safe_atlas_layer = select(i32(raw_layer), 0, untextured || is_skin);
    let safe_skin_layer = select(0, i32(raw_layer & 0x3fffffffu), is_skin);
    let atlas_sample = textureSample(textures, texture_sampler, input.uv, safe_atlas_layer);
    let skin_sample = textureSample(skin_textures, skin_sampler, input.uv, safe_skin_layer);
    let skin_texel = select(skin_sample, vec4<f32>(skin_sample.rgb, 1.0), is_skin_opaque);
    let chosen = select(atlas_sample, skin_texel, is_skin);
    let texel = select(chosen, vec4<f32>(1.0), untextured);

    if (dot(input.world_pos, globals.clip_plane.xyz) + globals.clip_plane.w < 0.0) {
        discard;
    }
    if (texel.a < 0.05) {
        discard;
    }
    let rgb = mix(texel.rgb * input.color.rgb, input.tint.rgb, input.tint.a);
    let dist = distance(input.world_pos, globals.camera_fog.xyz);
    let max_fog = select(globals.camera_fog.w, 180.0, globals.camera_fog.w <= 0.0);
    let fog_t = clamp((dist - max_fog * 0.45) / (max_fog * 0.55), 0.0, 1.0) * globals.fog_color.w;
    return vec4<f32>(mix(rgb, globals.fog_color.rgb, fog_t), texel.a * input.color.a);
}
"#;

pub(super) const OVERLAY_SHADER: &str = r#"
struct PostFxUniforms {
    params0: vec4<f32>, // (underwater, lava, burning_fire, time)
    params1: vec4<f32>, // (damage_alpha, low_hp_active, width, height)
    biome_color: vec4<f32>,
    hud_flags: vec4<u32>, // (opaque_2d, 0, 0, 0)
};

@group(0) @binding(0) var<uniform> overlay: PostFxUniforms;
@group(0) @binding(1) var hud_tex: texture_2d<f32>;
@group(0) @binding(2) var hud_sampler: sampler;

struct FullscreenOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn fullscreen_vertex(@builtin(vertex_index) index: u32) -> FullscreenOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0)
    );
    let pos = positions[index];
    var out: FullscreenOut;
    out.position = vec4<f32>(pos, 0.0, 1.0);
    out.uv = vec2<f32>(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return out;
}

fn blend_over(dst_pm: vec4<f32>, src_rgb: vec3<f32>, src_a: f32) -> vec4<f32> {
    return vec4<f32>(
        src_rgb * src_a + dst_pm.rgb * (1.0 - src_a),
        src_a + dst_pm.a * (1.0 - src_a)
    );
}

@fragment
fn postfx_fragment(input: FullscreenOut) -> @location(0) vec4<f32> {
    let px = floor(input.uv.x * overlay.params1.z);
    let py = floor(input.uv.y * overlay.params1.w);
    let time = overlay.params0.w;
    var pm = vec4<f32>(0.0);

    if (overlay.params0.y > 0.5) {
        pm = blend_over(pm, vec3<f32>(0.92, 0.28, 0.02), 0.85);
        let wave = trunc(sin(time * 2.5) * 4.0);
        if (py >= 10.0 + wave) {
            let fy = py - floor(py / 17.0) * 17.0;
            if (fy < 2.0) {
                pm = blend_over(pm, vec3<f32>(1.0, 0.55, 0.05), 0.18);
            }
        }
    } else {
        if (overlay.params0.x > 0.5) {
            pm = blend_over(pm, vec3<f32>(0.04, 0.28, 0.48), 0.34);
            let wave = trunc(sin(time * 1.8) * 3.0);
            if (py >= 18.0 + wave) {
                let fy = py - floor(py / 31.0) * 31.0;
                if (fy < 1.0) {
                    pm = blend_over(pm, vec3<f32>(0.25, 0.65, 0.80), 0.08);
                }
            }
        }
        if (overlay.params0.z > 0.5) {
            let fx = px * 0.12;
            let wave = (sin(fx + time * 14.0) * 0.5 + cos(fx * 0.5 - time * 9.0) * 0.5) * 18.0;
            let base_y = overlay.params1.w - 68.0;
            let flame_top = clamp(base_y + 16.0 - trunc(wave), 0.0, overlay.params1.w);
            if (py >= flame_top) {
                let total_h = max(overlay.params1.w - flame_top, 1.0);
                let prog = (py - flame_top) / total_h;
                if (prog < 0.30) {
                    pm = blend_over(pm, vec3<f32>(1.0, 0.90, 0.20), 0.50);
                } else if (prog < 0.65) {
                    pm = blend_over(pm, vec3<f32>(0.98, 0.48, 0.08), 0.60);
                } else {
                    pm = blend_over(pm, vec3<f32>(0.85, 0.15, 0.02), 0.68);
                }
            }
        }
    }

    if (overlay.params1.x > 0.001) {
        pm = blend_over(pm, vec3<f32>(0.95, 0.05, 0.05), overlay.params1.x);
    }

    if (overlay.params1.y > 0.5) {
        let dist_x = min(px, (overlay.params1.z - 1.0) - px);
        let dist_y = min(py, (overlay.params1.w - 1.0) - py);
        let layer = min(dist_x, dist_y);
        if (layer < 55.0 && layer >= 0.0) {
            let pulse = sin(time * 6.5) * 0.5 + 0.5;
            let base_alpha = 0.22 + 0.32 * pulse;
            let t = 1.0 - (layer / 55.0);
            let alpha = base_alpha * t * t * 0.75;
            pm = blend_over(pm, vec3<f32>(0.85, 0.02, 0.02), alpha);
        }
    }

    return pm;
}

@fragment
fn biome_fragment(_input: FullscreenOut) -> @location(0) vec4<f32> {
    return overlay.biome_color;
}

@fragment
fn hud_fragment(input: FullscreenOut) -> @location(0) vec4<f32> {
    let c = textureSample(hud_tex, hud_sampler, input.uv);
    let a = select(c.a, 1.0, overlay.hud_flags.x != 0u);
    return vec4<f32>(c.rgb, a);
}
"#;
