//! GLSL ES 3.00 (`#version 300 es`) shader programs and compiler helpers for WebGL2.

use web_sys::{WebGl2RenderingContext as GL, WebGlProgram, WebGlShader};

pub const TERRAIN_VERT: &str = r#"#version 300 es
precision highp float;
precision highp int;

layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec4 a_light;
layout(location = 3) in uint a_tex_layer;

uniform mat4 u_view_proj;
uniform vec3 u_sky_bot;
uniform float u_daylight;
uniform float u_brightness;
uniform float u_y_offset;

out vec2 v_uv;
flat out uint v_tex_layer;
out vec3 v_light_color;
out vec3 v_world_pos;

void main() {
    vec3 pos = vec3(a_pos.x, a_pos.y + u_y_offset, a_pos.z);
    // DLACZEGO: Mat4::perspective produces OpenGL [-1, 1] NDC Z natively; no Vulkan remap needed.
    gl_Position = u_view_proj * vec4(pos, 1.0);
    v_uv = a_uv;
    v_tex_layer = a_tex_layer;
    v_world_pos = pos;

    vec3 sky_ambient = mix(vec3(0.05, 0.07, 0.14), u_sky_bot, clamp(u_daylight * 1.1, 0.0, 1.0));
    vec3 sun_color = mix(vec3(0.14, 0.18, 0.28), vec3(1.06, 0.98, 0.88), clamp(u_daylight, 0.0, 1.0));
    float sky_factor = pow(a_light.y, 1.25);
    vec3 natural_light = (sun_color * 0.85 + sky_ambient * 0.35) * (sky_factor * u_daylight);

    vec3 torch_color = vec3(1.30, 0.88, 0.42);
    float block_factor = pow(a_light.z, 1.15);
    vec3 torch_light = torch_color * block_factor;

    vec3 cave_ambient = vec3(0.045, 0.045, 0.055);
    float ambient_boost = u_brightness * 0.16;
    float bright_scale = 1.0 + u_brightness * 0.22;

    vec3 total_light = (natural_light + torch_light + cave_ambient + vec3(ambient_boost)) * a_light.x * bright_scale;
    v_light_color = clamp(total_light, vec3(0.04), vec3(1.45));
}
"#;

pub const TERRAIN_OPAQUE_FRAG: &str = r#"#version 300 es
precision highp float;
precision highp int;
precision highp sampler2DArray;

in vec2 v_uv;
flat in uint v_tex_layer;
in vec3 v_light_color;
in vec3 v_world_pos;

uniform sampler2DArray u_textures;
uniform vec4 u_camera_fog; // (cam_x, cam_y, cam_z, max_fog_dist)
uniform vec4 u_fog_color;  // (r, g, b, fog_enabled)
uniform vec4 u_clip_plane;

out vec4 frag_color;

void main() {
    if (dot(v_world_pos, u_clip_plane.xyz) + u_clip_plane.w < 0.0) {
        discard;
    }
    vec4 texel = texture(u_textures, vec3(v_uv, float(v_tex_layer)));
    float dist = distance(v_world_pos, u_camera_fog.xyz);
    vec3 lit = texel.rgb * v_light_color;
    float max_fog = u_camera_fog.w > 0.0 ? u_camera_fog.w : 180.0;
    float fog_t = clamp((dist - max_fog * 0.45) / (max_fog * 0.55), 0.0, 1.0) * u_fog_color.w;
    frag_color = vec4(mix(lit, u_fog_color.rgb, fog_t), 1.0);
}
"#;

pub const TERRAIN_CUTOUT_FRAG: &str = r#"#version 300 es
precision highp float;
precision highp int;
precision highp sampler2DArray;

in vec2 v_uv;
flat in uint v_tex_layer;
in vec3 v_light_color;
in vec3 v_world_pos;

uniform sampler2DArray u_textures;
uniform vec4 u_camera_fog;
uniform vec4 u_fog_color;
uniform vec4 u_clip_plane;

out vec4 frag_color;

void main() {
    if (dot(v_world_pos, u_clip_plane.xyz) + u_clip_plane.w < 0.0) {
        discard;
    }
    vec4 texel = texture(u_textures, vec3(v_uv, float(v_tex_layer)));
    float dist = distance(v_world_pos, u_camera_fog.xyz);
    if (texel.a < 0.1 && dist < 120.0) {
        discard;
    }
    vec3 lit = texel.rgb * v_light_color;
    float max_fog = u_camera_fog.w > 0.0 ? u_camera_fog.w : 180.0;
    float fog_t = clamp((dist - max_fog * 0.45) / (max_fog * 0.55), 0.0, 1.0) * u_fog_color.w;
    frag_color = vec4(mix(lit, u_fog_color.rgb, fog_t), 1.0);
}
"#;

pub const TERRAIN_TRANS_FRAG: &str = r#"#version 300 es
precision highp float;
precision highp int;
precision highp sampler2DArray;

in vec2 v_uv;
flat in uint v_tex_layer;
in vec3 v_light_color;
in vec3 v_world_pos;

uniform sampler2DArray u_textures;
uniform vec4 u_camera_fog;
uniform vec4 u_fog_color;
uniform vec4 u_clip_plane;

out vec4 frag_color;

void main() {
    if (dot(v_world_pos, u_clip_plane.xyz) + u_clip_plane.w < 0.0) {
        discard;
    }
    vec4 texel = texture(u_textures, vec3(v_uv, float(v_tex_layer)));
    float dist = distance(v_world_pos, u_camera_fog.xyz);
    vec3 lit = texel.rgb * v_light_color;
    float max_fog = u_camera_fog.w > 0.0 ? u_camera_fog.w : 180.0;
    float fog_t = clamp((dist - max_fog * 0.45) / (max_fog * 0.55), 0.0, 1.0) * u_fog_color.w;
    float alpha = (v_tex_layer == 8u || v_tex_layer == 19u) ? 0.48 : 1.0;
    frag_color = vec4(mix(lit, u_fog_color.rgb, fog_t), alpha);
}
"#;

pub const SKY_VERT: &str = r#"#version 300 es
precision highp float;

out vec2 v_ndc;

void main() {
    vec2 pos = vec2(
        gl_VertexID == 1 ? 3.0 : -1.0,
        gl_VertexID == 2 ? 3.0 : -1.0
    );
    gl_Position = vec4(pos, 1.0, 1.0);
    v_ndc = pos;
}
"#;

pub const SKY_FRAG: &str = r#"#version 300 es
precision highp float;

in vec2 v_ndc;

uniform mat4 u_inv_view_proj;
uniform vec4 u_sky_top;     // (r, g, b, daylight)
uniform vec4 u_sky_bot;     // (r, g, b, is_rether)
uniform vec3 u_sun_dir;
uniform vec3 u_moon_dir;

out vec4 frag_color;

void main() {
    vec3 ray_dir = normalize((u_inv_view_proj * vec4(v_ndc, 1.0, 1.0)).xyz);

    float t = clamp(ray_dir.y * 0.8 + 0.2, 0.0, 1.0);
    vec3 col = mix(u_sky_bot.rgb, u_sky_top.rgb, t);

    if (u_sky_bot.w < 0.5) {
        vec3 sun_dir = normalize(u_sun_dir);
        float sun_dot = dot(ray_dir, sun_dir);
        if (sun_dot > 0.993) {
            float sun_disc = smoothstep(0.993, 0.997, sun_dot);
            col = mix(col, vec3(1.0, 0.98, 0.75), sun_disc);
        }
        if (sun_dot > 0.85) {
            float sun_glow = pow(sun_dot, 32.0) * 0.45;
            col += vec3(1.0, 0.65, 0.25) * sun_glow;
        }

        vec3 moon_dir = normalize(u_moon_dir);
        float moon_dot = dot(ray_dir, moon_dir);
        if (moon_dot > 0.995) {
            float moon_disc = smoothstep(0.995, 0.998, moon_dot);
            col = mix(col, vec3(0.92, 0.95, 1.0), moon_disc);
        }
        if (moon_dot > 0.90) {
            float moon_glow = pow(moon_dot, 40.0) * 0.25;
            col += vec3(0.5, 0.65, 0.95) * moon_glow;
        }

        float daylight = u_sky_top.w;
        if (daylight < 0.65 && ray_dir.y > 0.02) {
            float star_alpha = clamp((0.65 - daylight) / 0.50, 0.0, 1.0);
            vec3 star_grid = floor(ray_dir * 160.0);
            float star_rand = fract(sin(dot(star_grid, vec3(12.9898, 78.233, 45.164))) * 43758.5453);
            if (star_rand > 0.988) {
                float star_bright = (star_rand - 0.988) / 0.012 * star_alpha;
                col += vec3(star_bright * 0.9, star_bright * 0.95, star_bright);
            }
        }
    }

    frag_color = vec4(col, 1.0);
}
"#;

pub const ENTITY_VERT: &str = r#"#version 300 es
precision highp float;
precision highp int;

layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in uint a_texture_layer;
layout(location = 3) in vec4 a_color;
layout(location = 4) in vec4 a_tint;

uniform mat4 u_view_proj;

out vec2 v_uv;
flat out uint v_texture_layer;
out vec3 v_world_pos;
out vec4 v_color;
out vec4 v_tint;

void main() {
    gl_Position = u_view_proj * vec4(a_pos, 1.0);
    v_uv = a_uv;
    v_texture_layer = a_texture_layer;
    v_world_pos = a_pos;
    v_color = a_color;
    v_tint = a_tint;
}
"#;

pub const ENTITY_FRAG: &str = r#"#version 300 es
precision highp float;
precision highp int;
precision highp sampler2DArray;

in vec2 v_uv;
flat in uint v_texture_layer;
in vec3 v_world_pos;
in vec4 v_color;
in vec4 v_tint;

uniform sampler2DArray u_textures;
uniform vec4 u_camera_fog; // (cam_x, cam_y, cam_z, max_fog_dist)
uniform vec4 u_fog_color;  // (r, g, b, fog_enabled)

out vec4 frag_color;

void main() {
    vec4 texel = (v_texture_layer != 0xffffffffu)
        ? texture(u_textures, vec3(v_uv, float(v_texture_layer)))
        : vec4(1.0);
    if (texel.a < 0.05) {
        discard;
    }
    vec3 rgb = mix(texel.rgb * v_color.rgb, v_tint.rgb, v_tint.a);
    float dist = distance(v_world_pos, u_camera_fog.xyz);
    float max_fog = u_camera_fog.w > 0.0 ? u_camera_fog.w : 180.0;
    float fog_t = clamp((dist - max_fog * 0.45) / (max_fog * 0.55), 0.0, 1.0) * u_fog_color.w;
    frag_color = vec4(mix(rgb, u_fog_color.rgb, fog_t), texel.a * v_color.a);
}
"#;

pub const PORTAL_MASK_VERT: &str = r#"#version 300 es
precision highp float;
layout(location = 0) in vec3 a_pos;
uniform mat4 u_view_proj;
void main() {
    gl_Position = u_view_proj * vec4(a_pos, 1.0);
}
"#;

pub const PORTAL_MASK_FRAG: &str = r#"#version 300 es
precision highp float;
out vec4 frag_color;
void main() {
    frag_color = vec4(0.0);
}
"#;

pub const PORTAL_JELLY_FRAG: &str = r#"#version 300 es
precision highp float;

uniform sampler2D u_portal_tex;
uniform vec4 u_params; // (time, width, height, dst_is_rether)

out vec4 frag_color;

void main() {
    // DLACZEGO: copyTexSubImage2D stores the framebuffer bottom-up, matching gl_FragCoord.xy directly.
    vec2 size = max(u_params.yz, vec2(1.0));
    vec2 inv_size = 1.0 / size;
    vec2 uv = gl_FragCoord.xy * inv_size;
    float t = u_params.x;

    float amp = clamp(size.y * 0.0042, 1.8, 5.0);
    float w1 = sin(uv.y * 17.0 + t * 2.15 + sin(uv.x * 9.0 - t * 1.35) * 1.35);
    float w2 = cos(uv.x * 15.0 - t * 1.85 + cos(uv.y * 11.0 + t * 1.15) * 1.30);
    float w3 = sin((uv.x + uv.y) * 23.0 + t * 2.85) * 0.45;
    vec2 wobble_px = vec2(w1 + w3, w2 - w3) * amp;
    vec2 margin = inv_size * 1.5;
    vec2 max_uv = vec2(1.0) - margin;
    vec2 base_uv = clamp(uv + wobble_px * inv_size, margin, max_uv);

    float blur_scale = clamp(size.y / 360.0, 1.0, 2.6);
    vec2 b1 = inv_size * (1.6 * blur_scale);
    vec2 b2 = inv_size * (3.0 * blur_scale);

    vec3 col = texture(u_portal_tex, base_uv).rgb * 0.28;
    col += (
        texture(u_portal_tex, clamp(base_uv + vec2(b1.x, 0.0), margin, max_uv)).rgb +
        texture(u_portal_tex, clamp(base_uv - vec2(b1.x, 0.0), margin, max_uv)).rgb +
        texture(u_portal_tex, clamp(base_uv + vec2(0.0, b1.y), margin, max_uv)).rgb +
        texture(u_portal_tex, clamp(base_uv - vec2(0.0, b1.y), margin, max_uv)).rgb
    ) * 0.11;
    col += (
        texture(u_portal_tex, clamp(base_uv + vec2(b2.x, b2.y), margin, max_uv)).rgb +
        texture(u_portal_tex, clamp(base_uv + vec2(-b2.x, b2.y), margin, max_uv)).rgb +
        texture(u_portal_tex, clamp(base_uv + vec2(b2.x, -b2.y), margin, max_uv)).rgb +
        texture(u_portal_tex, clamp(base_uv + vec2(-b2.x, -b2.y), margin, max_uv)).rgb
    ) * 0.07;

    vec2 disp = wobble_px * inv_size * 0.22;
    float cr = texture(u_portal_tex, clamp(base_uv + disp, margin, max_uv)).r;
    float cb = texture(u_portal_tex, clamp(base_uv - disp, margin, max_uv)).b;
    col = vec3(mix(col.r, cr, 0.28), col.g, mix(col.b, cb, 0.28));

    float wave_sheen = 0.055 + 0.035 * sin(uv.x * 13.0 - uv.y * 19.0 + t * 2.4);
    vec3 tint = (u_params.w > 0.5) ? vec3(0.76, 0.36, 0.92) : vec3(0.58, 0.48, 0.94);
    col = mix(col, tint, wave_sheen);
    frag_color = vec4(col, 1.0);
}
"#;

pub const FULLSCREEN_VERT: &str = r#"#version 300 es
precision highp float;
out vec2 v_uv;
void main() {
    vec2 pos = vec2(
        gl_VertexID == 1 ? 3.0 : -1.0,
        gl_VertexID == 2 ? 3.0 : -1.0
    );
    gl_Position = vec4(pos, 1.0, 1.0);
    v_uv = vec2(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
}
"#;

pub const POSTFX_FRAG: &str = r#"#version 300 es
precision highp float;

in vec2 v_uv;
uniform vec4 u_params0; // (underwater, lava, burning_fire, time)
uniform vec4 u_params1; // (damage_alpha, low_hp_active, width, height)

out vec4 frag_color;

vec4 blend_over(vec4 dst_pm, vec3 src_rgb, float src_a) {
    return vec4(
        src_rgb * src_a + dst_pm.rgb * (1.0 - src_a),
        src_a + dst_pm.a * (1.0 - src_a)
    );
}

void main() {
    float px = floor(v_uv.x * u_params1.z);
    float py = floor(v_uv.y * u_params1.w);
    float time = u_params0.w;
    vec4 pm = vec4(0.0);

    if (u_params0.y > 0.5) {
        pm = blend_over(pm, vec3(0.92, 0.28, 0.02), 0.85);
        float wave = trunc(sin(time * 2.5) * 4.0);
        if (py >= 10.0 + wave) {
            float fy = py - floor(py / 17.0) * 17.0;
            if (fy < 2.0) {
                pm = blend_over(pm, vec3(1.0, 0.55, 0.05), 0.18);
            }
        }
    } else {
        if (u_params0.x > 0.5) {
            pm = blend_over(pm, vec3(0.04, 0.28, 0.48), 0.34);
            float wave = trunc(sin(time * 1.8) * 3.0);
            if (py >= 18.0 + wave) {
                float fy = py - floor(py / 31.0) * 31.0;
                if (fy < 1.0) {
                    pm = blend_over(pm, vec3(0.25, 0.65, 0.80), 0.08);
                }
            }
        }
        if (u_params0.z > 0.5) {
            float fx = px * 0.12;
            float wave = (sin(fx + time * 14.0) * 0.5 + cos(fx * 0.5 - time * 9.0) * 0.5) * 18.0;
            float base_y = u_params1.w - 68.0;
            float flame_top = clamp(base_y + 16.0 - trunc(wave), 0.0, u_params1.w);
            if (py >= flame_top) {
                float total_h = max(u_params1.w - flame_top, 1.0);
                float prog = (py - flame_top) / total_h;
                if (prog < 0.30) {
                    pm = blend_over(pm, vec3(1.0, 0.90, 0.20), 0.50);
                } else if (prog < 0.65) {
                    pm = blend_over(pm, vec3(0.98, 0.48, 0.08), 0.60);
                } else {
                    pm = blend_over(pm, vec3(0.85, 0.15, 0.02), 0.68);
                }
            }
        }
    }

    if (u_params1.x > 0.001) {
        pm = blend_over(pm, vec3(0.95, 0.05, 0.05), u_params1.x);
    }

    if (u_params1.y > 0.5) {
        float dist_x = min(px, (u_params1.z - 1.0) - px);
        float dist_y = min(py, (u_params1.w - 1.0) - py);
        float layer = min(dist_x, dist_y);
        if (layer < 55.0 && layer >= 0.0) {
            float pulse = sin(time * 6.5) * 0.5 + 0.5;
            float base_alpha = 0.22 + 0.32 * pulse;
            float t = 1.0 - (layer / 55.0);
            float alpha = base_alpha * t * t * 0.75;
            pm = blend_over(pm, vec3(0.85, 0.02, 0.02), alpha);
        }
    }

    frag_color = pm;
}
"#;

pub const BIOME_TINT_FRAG: &str = r#"#version 300 es
precision highp float;
uniform vec4 u_color;
out vec4 frag_color;
void main() {
    frag_color = u_color;
}
"#;

pub const HUD_FRAG: &str = r#"#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_hud_tex;
out vec4 frag_color;
void main() {
    frag_color = texture(u_hud_tex, v_uv);
}
"#;

fn compile_shader(gl: &GL, shader_type: u32, source: &str) -> Result<WebGlShader, String> {
    let shader = gl
        .create_shader(shader_type)
        .ok_or_else(|| "Failed to allocate WebGL2 shader".to_owned())?;
    gl.shader_source(&shader, source);
    gl.compile_shader(&shader);
    if gl
        .get_shader_parameter(&shader, GL::COMPILE_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(shader)
    } else {
        let log = gl.get_shader_info_log(&shader).unwrap_or_default();
        gl.delete_shader(Some(&shader));
        Err(format!("WebGL2 shader compile error: {log}"))
    }
}

pub fn compile_program(gl: &GL, vert_src: &str, frag_src: &str) -> Result<WebGlProgram, String> {
    let vs = compile_shader(gl, GL::VERTEX_SHADER, vert_src)?;
    let fs = match compile_shader(gl, GL::FRAGMENT_SHADER, frag_src) {
        Ok(s) => s,
        Err(e) => {
            gl.delete_shader(Some(&vs));
            return Err(e);
        }
    };

    let prog = gl
        .create_program()
        .ok_or_else(|| "Failed to allocate WebGL2 program".to_owned())?;
    gl.attach_shader(&prog, &vs);
    gl.attach_shader(&prog, &fs);
    gl.link_program(&prog);
    gl.delete_shader(Some(&vs));
    gl.delete_shader(Some(&fs));

    if gl
        .get_program_parameter(&prog, GL::LINK_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(prog)
    } else {
        let log = gl.get_program_info_log(&prog).unwrap_or_default();
        gl.delete_program(Some(&prog));
        Err(format!("WebGL2 program link error: {log}"))
    }
}
