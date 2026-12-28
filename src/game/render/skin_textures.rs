use super::*;

// ---------------------------------------------------------------------------
// bonk2.io skin textures
// ---------------------------------------------------------------------------

pub(super) const SKIN_CLIP_VERT: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;

varying lowp vec2 uv;
varying lowp vec4 color;
varying highp vec2 screenPos;

uniform mat4 Model;
uniform mat4 Projection;

void main() {
    gl_Position = Projection * Model * vec4(position, 1);
    color = color0 / 255.0;
    uv = texcoord;
    screenPos = position.xy;
}"#;

pub(super) const SKIN_CLIP_FRAG: &str = r#"#version 100
precision highp float;
varying lowp vec4 color;
varying lowp vec2 uv;
varying highp vec2 screenPos;

uniform sampler2D Texture;
uniform highp vec4 Circle;

void main() {
    vec4 base = color * texture2D(Texture, uv);
    float d = distance(screenPos, Circle.xy);
    float a = clamp(Circle.z - d + 0.5, 0.0, 1.0);
    gl_FragColor = vec4(base.rgb, base.a * a);
}"#;

pub(super) const SKIN_CLIP_METAL: &str = r#"
#include <metal_stdlib>
using namespace metal;

pub(super) struct Uniforms
{
    float4x4 Model;
    float4x4 Projection;
    float4 _Time;
    float4 Circle;
};

pub(super) struct Vertex
{
    float3 position [[attribute(0)]];
    float2 texcoord [[attribute(1)]];
    float4 color0   [[attribute(2)]];
};

pub(super) struct RasterizerData
{
    float4 position [[position]];
    float4 color    [[user(locn0)]];
    float2 uv       [[user(locn1)]];
    float2 screenPos[[user(locn2)]];
};

vertex RasterizerData vertexShader(Vertex v [[stage_in]], constant Uniforms& uniforms [[buffer(0)]])
{
    RasterizerData out;
    out.position = uniforms.Model * uniforms.Projection * float4(v.position, 1);
    out.color = v.color0 / 255.0;
    out.uv = v.texcoord;
    out.screenPos = v.position.xy;
    return out;
}

fragment float4 fragmentShader(RasterizerData in [[stage_in]],
                               constant Uniforms& uniforms [[buffer(0)]],
                               texture2d<float> tex [[texture(0)]],
                               sampler texSmplr [[sampler(0)]])
{
    float4 base = in.color * tex.sample(texSmplr, in.uv);
    float d = distance(in.screenPos, uniforms.Circle.xy);
    float a = clamp(uniforms.Circle.z - d + 0.5, 0.0, 1.0);
    return float4(base.rgb, base.a * a);
}
"#;

#[derive(Default)]
pub(super) struct SkinTextures {
    tex: Vec<Option<Texture2D>>, // indexed by layer id (1..=115)
    dims: Vec<(f32, f32)>,       // intrinsic SVG width/height per layer id
    /// Shader material that masks layer sprites to the avatar's base circle.
    clip_mat: Option<Material>,
}

impl SkinTextures {
    pub(super) async fn load() -> Self {
        let mut tex: Vec<Option<Texture2D>> = vec![None; 116];
        let mut dims: Vec<(f32, f32)> = vec![(100.0, 100.0); 116];
        if let Ok(text) = std::fs::read_to_string(manifest_path("graphics/skins/manifest.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(arr) = v.as_array() {
                    for item in arr {
                        let id = item.get("id").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                        let w = item.get("w").and_then(|x| x.as_f64()).unwrap_or(100.0) as f32;
                        let h = item.get("h").and_then(|x| x.as_f64()).unwrap_or(100.0) as f32;
                        if id > 0 && id < dims.len() {
                            dims[id] = (w, h);
                        }
                    }
                }
            }
        }
        for id in 1..=115usize {
            let path = manifest_path(&format!("graphics/skins/skin_{:03}.png", id));
            if path.exists() {
                if let Ok(t) = load_texture(&path.to_string_lossy()).await {
                    t.set_filter(FilterMode::Linear);
                    tex[id] = Some(t);
                }
            }
        }
        let clip_mat = Self::load_clip_material();
        Self {
            tex,
            dims,
            clip_mat,
        }
    }

    pub(super) fn load_clip_material() -> Option<Material> {
        let backend = unsafe { get_internal_gl().quad_context.info().backend };
        let source = match backend {
            Backend::OpenGl => ShaderSource::Glsl {
                vertex: SKIN_CLIP_VERT,
                fragment: SKIN_CLIP_FRAG,
            },
            Backend::Metal => ShaderSource::Msl {
                program: SKIN_CLIP_METAL,
            },
        };
        let params = MaterialParams {
            uniforms: vec![UniformDesc::new("Circle", UniformType::Float4)],
            pipeline_params: PipelineParams {
                primitive_type: PrimitiveType::Triangles,
                color_blend: Some(BlendState::new(
                    Equation::Add,
                    BlendFactor::Value(BlendValue::SourceAlpha),
                    BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
                )),
                ..Default::default()
            },
            ..Default::default()
        };
        load_material(source, params).ok()
    }

    pub(super) fn loaded(&self) -> bool {
        self.tex.iter().any(|t| t.is_some())
    }

    /// Draw an avatar like the bonk.io renderer: base circle (15-unit radius)
    /// with layer sprites scaled by `layer.scale` and tinted by `layer.color`.
    pub(super) fn draw(&self, avatar: &Avatar, cx: f32, cy: f32, radius: f32) {
        self.draw_alpha(avatar, cx, cy, radius, 1.0);
    }

    pub(super) fn draw_alpha(&self, avatar: &Avatar, cx: f32, cy: f32, radius: f32, alpha: f32) {
        let fade = |c: Color| Color::new(c.r, c.g, c.b, c.a * alpha);
        draw_circle(cx, cy, radius, fade(world_color(avatar.bc)));
        let ppu = radius / 15.0;
        let clipped = if let Some(mat) = &self.clip_mat {
            mat.set_uniform("Circle", vec4(cx, cy, radius, 0.0));
            gl_use_material(mat);
            true
        } else {
            false
        };
        for l in avatar.layers.iter().rev() {
            let id = l.id as usize;
            if id == 0 || id >= self.tex.len() {
                continue;
            }
            let Some(Some(t)) = self.tex.get(id) else {
                continue;
            };
            let (w0, h0) = self.dims.get(id).copied().unwrap_or((100.0, 100.0));
            let s = l.scale.abs() * ppu;
            let w = (w0 * s).max(1.0);
            let h = (h0 * s).max(1.0);
            let x = cx + l.x * ppu - w * 0.5;
            let y = cy + l.y * ppu - h * 0.5;
            draw_texture_ex(
                t,
                x,
                y,
                fade(world_color(l.color)),
                DrawTextureParams {
                    dest_size: Some(vec2(w, h)),
                    rotation: l.angle.to_radians(),
                    flip_x: l.flip_x,
                    flip_y: l.flip_y,
                    ..Default::default()
                },
            );
        }
        if clipped {
            gl_use_default_material();
        }
        draw_circle_lines(
            cx,
            cy,
            radius,
            (radius * 0.05).max(1.0),
            Color::new(1.0, 1.0, 1.0, 0.30 * alpha),
        );
    }
}
