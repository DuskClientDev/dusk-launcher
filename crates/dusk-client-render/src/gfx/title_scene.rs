//! Dusk title background: a small floating island in dusk space.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

fn scene_start() -> &'static Instant {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now)
}

static LAST_YAW_DEG: AtomicU32 = AtomicU32::new(0.0_f32.to_bits());
static LAST_PITCH_DEG: AtomicU32 = AtomicU32::new(10.0_f32.to_bits());

/// Seconds since the procedural title scene started, shared with the HUD so
/// overlays anchored to scene objects stay in sync with the shader.
pub fn scene_time() -> f32 {
    scene_start().elapsed().as_secs_f32()
}

/// Screen position (in the given width/height's units) of the walking mini
/// bot's speech anchor, or `None` when the procedural title scene is off.
/// Mirrors the camera and walk math in `title_scene.wgsl`.
pub fn bot_screen_pos(width: f32, height: f32) -> Option<(f32, f32)> {
    if !dusk_title_scene_enabled() || height <= 0.0 {
        return None;
    }
    let time = scene_time();
    let yaw_deg = f32::from_bits(LAST_YAW_DEG.load(Ordering::Relaxed));
    let pitch_deg = f32::from_bits(LAST_PITCH_DEG.load(Ordering::Relaxed));
    project_bot(width, height, time, yaw_deg, pitch_deg)
}

fn project_bot(
    width: f32,
    height: f32,
    time: f32,
    yaw_deg: f32,
    pitch_deg: f32,
) -> Option<(f32, f32)> {
    let aspect = (width / height).max(0.1);

    let yaw = yaw_deg.to_radians() * 0.10 + time * 0.055;
    let pitch = (pitch_deg.to_radians() * 0.06 - 0.10).clamp(-0.35, 0.25);
    let bob = 2.0 + (time * 0.25).sin() * 0.06;
    let ro = [yaw.sin() * 7.8, bob + pitch * 2.0, yaw.cos() * 7.8];

    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    };
    let normalize = |v: [f32; 3]| {
        let len = dot(v, v).sqrt().max(1e-8);
        [v[0] / len, v[1] / len, v[2] / len]
    };
    let forward = normalize(sub([0.0, -0.15, 0.0], ro));
    let right = normalize(cross([0.0, 1.0, 0.0], forward));
    let up = cross(forward, right);

    let walk_a = time * 0.32;
    let island_bob = (time * 0.7).sin() * 0.05;
    let bot = [
        walk_a.cos() * 1.92,
        0.26 + island_bob + 0.30,
        walk_a.sin() * 1.88,
    ];
    let v = sub(bot, ro);
    let z = dot(v, forward);
    if z <= 0.0 {
        return None;
    }
    let u = dot(v, right) / z * 1.75;
    let vv = dot(v, up) / z * 1.75;
    Some(((u / aspect + 1.0) * 0.5 * width, (1.0 - vv) * 0.5 * height))
}

pub fn dusk_title_scene_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("DUSK_TITLE_SCENE")
            .map(|v| {
                !matches!(
                    v.to_ascii_lowercase().as_str(),
                    "classic" | "panorama" | "off" | "0" | "false"
                )
            })
            .unwrap_or(true)
    })
}

#[derive(Clone, Debug)]
pub struct BlockTexture {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl BlockTexture {
    fn from_png(bytes: &[u8]) -> Option<Self> {
        let (width, height, rgba) = crate::hud::decode_cache::decode_cached(bytes).ok()?;
        Some(Self { rgba, width, height })
    }
    fn fallback(rgba: [u8; 4]) -> Self {
        Self { rgba: rgba.repeat(16 * 16), width: 16, height: 16 }
    }
    fn resized(&self, size: u32) -> Vec<u8> {
        if self.width == size && self.height == size {
            return self.rgba.clone();
        }
        let mut out = vec![0u8; (size * size * 4) as usize];
        for y in 0..size {
            for x in 0..size {
                let sx = (x * self.width / size).min(self.width - 1);
                let sy = (y * self.height / size).min(self.height - 1);
                let src = ((sy * self.width + sx) * 4) as usize;
                let dst = ((y * size + x) * 4) as usize;
                out[dst..dst + 4].copy_from_slice(&self.rgba[src..src + 4]);
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Textures {
    pub grass_top: BlockTexture,
    pub grass_side: BlockTexture,
    pub dirt: BlockTexture,
    pub stone: BlockTexture,
    pub oak_log: BlockTexture,
    pub oak_log_top: BlockTexture,
    pub oak_leaves: BlockTexture,
    pub glowstone: BlockTexture,
}

impl Textures {
    pub fn load(root: &dusk_assets::resource_source::ResourceSource) -> Self {
        let load = |name: &str, fallback: [u8; 4]| {
            let path = format!("assets/minecraft/textures/block/{name}.png");
            root.read(&path)
                .ok()
                .and_then(|b| BlockTexture::from_png(&b))
                .unwrap_or_else(|| BlockTexture::fallback(fallback))
        };
        Self {
            grass_top: load("grass_block_top", [95, 159, 53, 255]),
            grass_side: load("grass_block_side", [110, 98, 65, 255]),
            dirt: load("dirt", [134, 96, 67, 255]),
            stone: load("stone", [125, 125, 125, 255]),
            oak_log: load("oak_log", [102, 76, 47, 255]),
            oak_log_top: load("oak_log_top", [152, 121, 76, 255]),
            oak_leaves: load("oak_leaves", [58, 118, 42, 255]),
            glowstone: load("glowstone", [255, 200, 90, 255]),
        }
    }
    pub fn fallback() -> Self {
        let f = BlockTexture::fallback;
        Self {
            grass_top: f([95, 159, 53, 255]),
            grass_side: f([110, 98, 65, 255]),
            dirt: f([134, 96, 67, 255]),
            stone: f([125, 125, 125, 255]),
            oak_log: f([102, 76, 47, 255]),
            oak_log_top: f([152, 121, 76, 255]),
            oak_leaves: f([58, 118, 42, 255]),
            glowstone: f([255, 200, 90, 255]),
        }
    }
    fn layers(&self, size: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for t in [&self.grass_top, &self.grass_side, &self.dirt, &self.stone, &self.oak_log, &self.oak_log_top, &self.oak_leaves, &self.glowstone] {
            out.extend_from_slice(&t.resized(size));
        }
        out
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    projection: [[f32; 4]; 4],
    params: [f32; 4],  // time, width, height, yaw_deg
    params2: [f32; 4], // x=pitch_deg, y=time_of_day (0..24), _, _
}

pub(super) struct TitleScene {
    pipeline: wgpu::RenderPipeline,
    _layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    start: Instant,
}

impl TitleScene {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, textures: &Textures) -> Self {
        let tex_size = 16u32;
        let layer_count = 8u32;
        let tex_data = textures.layers(tex_size);

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Dusk title scene block textures"),
            size: wgpu::Extent3d { width: tex_size, height: tex_size, depth_or_array_layers: layer_count },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
        });
        for layer in 0..layer_count {
            let start = (layer as usize) * (tex_size * tex_size * 4) as usize;
            let end = start + (tex_size * tex_size * 4) as usize;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                    aspect: wgpu::TextureAspect::All,
                },
                &tex_data[start..end],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(tex_size * 4),
                    rows_per_image: Some(tex_size),
                },
                wgpu::Extent3d { width: tex_size, height: tex_size, depth_or_array_layers: 1 },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Dusk title scene block sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Dusk title scene uniform"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Dusk title scene bindings"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Dusk title scene bind group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Dusk title scene shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("title_scene.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Dusk title scene layout"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Dusk title scene"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, _layout: layout, uniform, bind_group, start: *scene_start() }
    }

    pub(super) fn prepare(&self, queue: &wgpu::Queue, width: u32, height: u32, yaw: f32, pitch: f32) {
        LAST_YAW_DEG.store(yaw.to_bits(), Ordering::Relaxed);
        LAST_PITCH_DEG.store(pitch.to_bits(), Ordering::Relaxed);
        let now = chrono::Local::now();
        use chrono::Timelike;
        let time_of_day = now.hour() as f32 + now.minute() as f32 / 60.0 + now.second() as f32 / 3600.0;
        let uniform = Uniform {
            projection: glam::Mat4::IDENTITY.to_cols_array_2d(),
            params: [self.start.elapsed().as_secs_f32(), width as f32, height as f32, yaw],
            params2: [pitch, time_of_day, 0.0, 0.0],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
    }

    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..6, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::project_bot;

    #[test]
    fn walking_bot_stays_on_screen_and_moves() {
        let mut xs = Vec::new();
        for step in 0..20 {
            let t = step as f32 * 1.0;
            let pos = project_bot(640.0, 360.0, t, -2.0 * t, 10.0)
                .expect("bot should be in front of the title camera");
            assert!(pos.0.is_finite() && pos.1.is_finite());
            assert!((0.0..=640.0).contains(&pos.0), "x {}", pos.0);
            assert!((0.0..=360.0).contains(&pos.1), "y {}", pos.1);
            xs.push(pos.0);
        }
        let span = xs.iter().copied().fold((f32::MAX, f32::MIN), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        });
        assert!(span.1 - span.0 > 50.0, "bot should walk across the screen");
    }
}
