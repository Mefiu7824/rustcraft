//! Render pipelines, dynamic uniform buffers, and bind groups for direct-to-surface WGPU rendering.

use bytemuck::{Pod, Zeroable};

use super::entities::{EntityGlobals, WgpuEntityVertex};
use super::shaders::{ENTITY_SHADER, OVERLAY_SHADER, WORLD_SHADER};
use super::super::types::{Globals, GpuVertex};

pub(super) const UNIFORM_STRIDE: usize = 256;
pub(super) const ENTITY_UNIFORM_SLOTS: usize = 5;
pub(super) const OVERLAY_UNIFORM_SLOTS: usize = 5;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(super) struct OverlayUniforms {
    pub(super) params0: [f32; 4],
    pub(super) params1: [f32; 4],
    pub(super) biome_color: [f32; 4],
    pub(super) hud_flags: [u32; 4],
}

pub(super) struct SurfacePipelines {
    pub(super) world_opaque: ::wgpu::RenderPipeline,
    pub(super) world_cutout: ::wgpu::RenderPipeline,
    pub(super) world_trans: ::wgpu::RenderPipeline,
    pub(super) world_sky: ::wgpu::RenderPipeline,
    pub(super) portal_mask: ::wgpu::RenderPipeline,
    pub(super) portal_depth_clear: ::wgpu::RenderPipeline,
    pub(super) portal_depth_restore: ::wgpu::RenderPipeline,
    pub(super) portal_opaque: ::wgpu::RenderPipeline,
    pub(super) portal_cutout: ::wgpu::RenderPipeline,
    pub(super) portal_trans: ::wgpu::RenderPipeline,
    pub(super) portal_sky: ::wgpu::RenderPipeline,
    pub(super) entity_opaque: ::wgpu::RenderPipeline,
    pub(super) entity_blend: ::wgpu::RenderPipeline,
    pub(super) portal_entity_opaque: ::wgpu::RenderPipeline,
    pub(super) postfx: ::wgpu::RenderPipeline,
    pub(super) biome_darken: ::wgpu::RenderPipeline,
    pub(super) biome_brighten: ::wgpu::RenderPipeline,
    pub(super) hud_opaque: ::wgpu::RenderPipeline,
    pub(super) hud_alpha: ::wgpu::RenderPipeline,

    pub(super) globals_buffer: ::wgpu::Buffer,
    pub(super) world_bind_group: ::wgpu::BindGroup,
    pub(super) portal_globals_buffers: [::wgpu::Buffer; 2],
    pub(super) portal_bind_groups: [::wgpu::BindGroup; 2],
    pub(super) portal_quad_buffers: [::wgpu::Buffer; 2],
    pub(super) instance_buffer: ::wgpu::Buffer,
    pub(super) entity_uniform_buffer: ::wgpu::Buffer,
    pub(super) entity_bind_group: ::wgpu::BindGroup,
    pub(super) overlay_uniform_buffer: ::wgpu::Buffer,
    pub(super) overlay_bind_layout: ::wgpu::BindGroupLayout,
    pub(super) hud_sampler: ::wgpu::Sampler,
}

fn world_pipeline_set(
    device: &::wgpu::Device,
    shader: &::wgpu::ShaderModule,
    layout: &::wgpu::PipelineLayout,
    v_layout: &::wgpu::VertexBufferLayout<'_>,
    i_layout: &::wgpu::VertexBufferLayout<'_>,
    format: ::wgpu::TextureFormat,
    stencil: ::wgpu::StencilState,
    prefix: &str,
) -> (
    ::wgpu::RenderPipeline,
    ::wgpu::RenderPipeline,
    ::wgpu::RenderPipeline,
    ::wgpu::RenderPipeline,
) {
    let opaque_target = [Some(::wgpu::ColorTargetState {
        format,
        blend: None,
        write_mask: ::wgpu::ColorWrites::ALL,
    })];
    let alpha_target = [Some(::wgpu::ColorTargetState {
        format,
        blend: Some(::wgpu::BlendState::ALPHA_BLENDING),
        write_mask: ::wgpu::ColorWrites::ALL,
    })];

    let make = |label: String,
                frag_ep: &str,
                targets: &[Option<::wgpu::ColorTargetState>],
                depth_write: bool,
                depth_cmp: ::wgpu::CompareFunction,
                cull: Option<::wgpu::Face>| {
        device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
            label: Some(&label),
            layout: Some(layout),
            vertex: ::wgpu::VertexState {
                module: shader,
                entry_point: "world_vertex",
                buffers: &[v_layout.clone(), i_layout.clone()],
            },
            fragment: Some(::wgpu::FragmentState {
                module: shader,
                entry_point: frag_ep,
                targets,
            }),
            primitive: ::wgpu::PrimitiveState {
                cull_mode: cull,
                ..Default::default()
            },
            depth_stencil: Some(::wgpu::DepthStencilState {
                format: ::wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: depth_write,
                depth_compare: depth_cmp,
                stencil: stencil.clone(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
        })
    };

    let opaque = make(
        format!("{prefix} opaque"),
        "world_fragment",
        &opaque_target,
        true,
        ::wgpu::CompareFunction::Less,
        Some(::wgpu::Face::Back),
    );
    let cutout = make(
        format!("{prefix} cutout"),
        "world_fragment_cutout",
        &opaque_target,
        true,
        ::wgpu::CompareFunction::Less,
        Some(::wgpu::Face::Back),
    );
    let trans = make(
        format!("{prefix} transparent"),
        "world_fragment_trans",
        &alpha_target,
        false,
        ::wgpu::CompareFunction::LessEqual,
        None,
    );
    let sky = device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
        label: Some(&format!("{prefix} sky")),
        layout: Some(layout),
        vertex: ::wgpu::VertexState {
            module: shader,
            entry_point: "sky_vertex",
            buffers: &[],
        },
        fragment: Some(::wgpu::FragmentState {
            module: shader,
            entry_point: "sky_fragment",
            targets: &opaque_target,
        }),
        primitive: ::wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(::wgpu::DepthStencilState {
            format: ::wgpu::TextureFormat::Depth24PlusStencil8,
            depth_write_enabled: false,
            depth_compare: ::wgpu::CompareFunction::LessEqual,
            stencil,
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
    });
    (opaque, cutout, trans, sky)
}

impl SurfacePipelines {
    pub(super) fn build(
        device: &::wgpu::Device,
        atlas_view: &::wgpu::TextureView,
        skin_view: &::wgpu::TextureView,
        format: ::wgpu::TextureFormat,
        instance_capacity: usize,
    ) -> Self {
        let atlas_sampler = device.create_sampler(&::wgpu::SamplerDescriptor {
            label: Some("RustCraft surface atlas sampler"),
            mag_filter: ::wgpu::FilterMode::Nearest,
            min_filter: ::wgpu::FilterMode::Nearest,
            mipmap_filter: ::wgpu::FilterMode::Linear,
            address_mode_u: ::wgpu::AddressMode::Repeat,
            address_mode_v: ::wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        let skin_sampler = device.create_sampler(&::wgpu::SamplerDescriptor {
            label: Some("RustCraft surface skin sampler"),
            mag_filter: ::wgpu::FilterMode::Nearest,
            min_filter: ::wgpu::FilterMode::Nearest,
            address_mode_u: ::wgpu::AddressMode::ClampToEdge,
            address_mode_v: ::wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let hud_sampler = device.create_sampler(&::wgpu::SamplerDescriptor {
            label: Some("RustCraft surface HUD sampler"),
            mag_filter: ::wgpu::FilterMode::Nearest,
            min_filter: ::wgpu::FilterMode::Nearest,
            address_mode_u: ::wgpu::AddressMode::ClampToEdge,
            address_mode_v: ::wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let world_bgl = device.create_bind_group_layout(&::wgpu::BindGroupLayoutDescriptor {
            label: Some("RustCraft surface world BGL"),
            entries: &[
                ::wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ::wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: ::wgpu::BindingType::Buffer {
                        ty: ::wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ::wgpu::ShaderStages::FRAGMENT,
                    ty: ::wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: ::wgpu::TextureViewDimension::D2Array,
                        sample_type: ::wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ::wgpu::ShaderStages::FRAGMENT,
                    ty: ::wgpu::BindingType::Sampler(::wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let globals_buffer = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft surface globals"),
            size: size_of::<Globals>() as u64,
            usage: ::wgpu::BufferUsages::UNIFORM | ::wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let make_world_bg = |buf: &::wgpu::Buffer, label: &str| {
            device.create_bind_group(&::wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &world_bgl,
                entries: &[
                    ::wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    },
                    ::wgpu::BindGroupEntry {
                        binding: 1,
                        resource: ::wgpu::BindingResource::TextureView(atlas_view),
                    },
                    ::wgpu::BindGroupEntry {
                        binding: 2,
                        resource: ::wgpu::BindingResource::Sampler(&atlas_sampler),
                    },
                ],
            })
        };
        let world_bind_group = make_world_bg(&globals_buffer, "RustCraft surface world BG");
        let portal_globals_buffers = std::array::from_fn(|i| {
            device.create_buffer(&::wgpu::BufferDescriptor {
                label: Some(&format!("RustCraft surface portal globals {i}")),
                size: size_of::<Globals>() as u64,
                usage: ::wgpu::BufferUsages::UNIFORM | ::wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let portal_bind_groups = std::array::from_fn(|i| {
            make_world_bg(&portal_globals_buffers[i], "RustCraft surface portal BG")
        });
        let portal_quad_buffers = std::array::from_fn(|i| {
            device.create_buffer(&::wgpu::BufferDescriptor {
                label: Some(&format!("RustCraft surface portal quad {i}")),
                size: (6 * size_of::<[f32; 3]>()) as u64,
                usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let instance_buffer = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft surface chunk instances"),
            size: (instance_capacity * size_of::<f32>()) as u64,
            usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let world_shader = device.create_shader_module(::wgpu::ShaderModuleDescriptor {
            label: Some("RustCraft surface world shader"),
            source: ::wgpu::ShaderSource::Wgsl(WORLD_SHADER.into()),
        });
        let world_pl = device.create_pipeline_layout(&::wgpu::PipelineLayoutDescriptor {
            label: Some("RustCraft surface world PL"),
            bind_group_layouts: &[&world_bgl],
            push_constant_ranges: &[],
        });
        let v_layout = ::wgpu::VertexBufferLayout {
            array_stride: size_of::<GpuVertex>() as ::wgpu::BufferAddress,
            step_mode: ::wgpu::VertexStepMode::Vertex,
            attributes: &[
                ::wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: ::wgpu::VertexFormat::Float32x3,
                },
                ::wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: ::wgpu::VertexFormat::Unorm8x2,
                },
                ::wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 2,
                    format: ::wgpu::VertexFormat::Unorm8x4,
                },
                ::wgpu::VertexAttribute {
                    offset: 20,
                    shader_location: 3,
                    format: ::wgpu::VertexFormat::Uint32,
                },
            ],
        };
        let i_layout = ::wgpu::VertexBufferLayout {
            array_stride: size_of::<f32>() as ::wgpu::BufferAddress,
            step_mode: ::wgpu::VertexStepMode::Instance,
            attributes: &[::wgpu::VertexAttribute {
                offset: 0,
                shader_location: 4,
                format: ::wgpu::VertexFormat::Float32,
            }],
        };

        let (world_opaque, world_cutout, world_trans, world_sky) = world_pipeline_set(
            device,
            &world_shader,
            &world_pl,
            &v_layout,
            &i_layout,
            format,
            ::wgpu::StencilState::default(),
            "Surface world",
        );

        let portal_stencil = ::wgpu::StencilState {
            front: ::wgpu::StencilFaceState {
                compare: ::wgpu::CompareFunction::Equal,
                fail_op: ::wgpu::StencilOperation::Keep,
                depth_fail_op: ::wgpu::StencilOperation::Keep,
                pass_op: ::wgpu::StencilOperation::Keep,
            },
            back: ::wgpu::StencilFaceState {
                compare: ::wgpu::CompareFunction::Equal,
                fail_op: ::wgpu::StencilOperation::Keep,
                depth_fail_op: ::wgpu::StencilOperation::Keep,
                pass_op: ::wgpu::StencilOperation::Keep,
            },
            read_mask: 0xFF,
            write_mask: 0x00,
        };
        let (portal_opaque, portal_cutout, portal_trans, portal_sky) = world_pipeline_set(
            device,
            &world_shader,
            &world_pl,
            &v_layout,
            &i_layout,
            format,
            portal_stencil.clone(),
            "Surface portal",
        );

        let portal_quad_layout = ::wgpu::VertexBufferLayout {
            array_stride: size_of::<[f32; 3]>() as ::wgpu::BufferAddress,
            step_mode: ::wgpu::VertexStepMode::Vertex,
            attributes: &[::wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: ::wgpu::VertexFormat::Float32x3,
            }],
        };
        let no_color = [Some(::wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: ::wgpu::ColorWrites::empty(),
        })];
        let portal_mask = device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
            label: Some("Surface portal mask"),
            layout: Some(&world_pl),
            vertex: ::wgpu::VertexState {
                module: &world_shader,
                entry_point: "portal_quad_vertex",
                buffers: &[portal_quad_layout.clone()],
            },
            fragment: Some(::wgpu::FragmentState {
                module: &world_shader,
                entry_point: "portal_mask_fragment",
                targets: &no_color,
            }),
            primitive: ::wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(::wgpu::DepthStencilState {
                format: ::wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: false,
                depth_compare: ::wgpu::CompareFunction::LessEqual,
                stencil: ::wgpu::StencilState {
                    front: ::wgpu::StencilFaceState {
                        compare: ::wgpu::CompareFunction::Always,
                        fail_op: ::wgpu::StencilOperation::Keep,
                        depth_fail_op: ::wgpu::StencilOperation::Keep,
                        pass_op: ::wgpu::StencilOperation::Replace,
                    },
                    back: ::wgpu::StencilFaceState {
                        compare: ::wgpu::CompareFunction::Always,
                        fail_op: ::wgpu::StencilOperation::Keep,
                        depth_fail_op: ::wgpu::StencilOperation::Keep,
                        pass_op: ::wgpu::StencilOperation::Replace,
                    },
                    read_mask: 0xFF,
                    write_mask: 0xFF,
                },
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
        });
        let portal_depth_clear = device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
            label: Some("Surface portal depth clear"),
            layout: Some(&world_pl),
            vertex: ::wgpu::VertexState {
                module: &world_shader,
                entry_point: "portal_depth_clear_vertex",
                buffers: &[],
            },
            fragment: Some(::wgpu::FragmentState {
                module: &world_shader,
                entry_point: "portal_mask_fragment",
                targets: &no_color,
            }),
            primitive: ::wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(::wgpu::DepthStencilState {
                format: ::wgpu::TextureFormat::Depth24PlusStencil8,
                depth_write_enabled: true,
                depth_compare: ::wgpu::CompareFunction::Always,
                stencil: portal_stencil.clone(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
        });
        let portal_depth_restore =
            device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
                label: Some("Surface portal depth restore"),
                layout: Some(&world_pl),
                vertex: ::wgpu::VertexState {
                    module: &world_shader,
                    entry_point: "portal_quad_vertex",
                    buffers: &[portal_quad_layout],
                },
                fragment: Some(::wgpu::FragmentState {
                    module: &world_shader,
                    entry_point: "portal_mask_fragment",
                    targets: &no_color,
                }),
                primitive: ::wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(::wgpu::DepthStencilState {
                    format: ::wgpu::TextureFormat::Depth24PlusStencil8,
                    depth_write_enabled: true,
                    depth_compare: ::wgpu::CompareFunction::Always,
                    stencil: portal_stencil.clone(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview: None,
            });

        // Entity pipelines (dynamic uniform offset)
        let entity_bgl = device.create_bind_group_layout(&::wgpu::BindGroupLayoutDescriptor {
            label: Some("RustCraft surface entity BGL"),
            entries: &[
                ::wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ::wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: ::wgpu::BindingType::Buffer {
                        ty: ::wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: ::wgpu::BufferSize::new(size_of::<EntityGlobals>() as u64),
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ::wgpu::ShaderStages::FRAGMENT,
                    ty: ::wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: ::wgpu::TextureViewDimension::D2Array,
                        sample_type: ::wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ::wgpu::ShaderStages::FRAGMENT,
                    ty: ::wgpu::BindingType::Sampler(::wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ::wgpu::ShaderStages::FRAGMENT,
                    ty: ::wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: ::wgpu::TextureViewDimension::D2Array,
                        sample_type: ::wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: ::wgpu::ShaderStages::FRAGMENT,
                    ty: ::wgpu::BindingType::Sampler(::wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let entity_uniform_buffer = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft surface entity uniforms"),
            size: (UNIFORM_STRIDE * ENTITY_UNIFORM_SLOTS) as u64,
            usage: ::wgpu::BufferUsages::UNIFORM | ::wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let entity_bind_group = device.create_bind_group(&::wgpu::BindGroupDescriptor {
            label: Some("RustCraft surface entity BG"),
            layout: &entity_bgl,
            entries: &[
                ::wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ::wgpu::BindingResource::Buffer(::wgpu::BufferBinding {
                        buffer: &entity_uniform_buffer,
                        offset: 0,
                        size: ::wgpu::BufferSize::new(size_of::<EntityGlobals>() as u64),
                    }),
                },
                ::wgpu::BindGroupEntry {
                    binding: 1,
                    resource: ::wgpu::BindingResource::TextureView(atlas_view),
                },
                ::wgpu::BindGroupEntry {
                    binding: 2,
                    resource: ::wgpu::BindingResource::Sampler(&atlas_sampler),
                },
                ::wgpu::BindGroupEntry {
                    binding: 3,
                    resource: ::wgpu::BindingResource::TextureView(skin_view),
                },
                ::wgpu::BindGroupEntry {
                    binding: 4,
                    resource: ::wgpu::BindingResource::Sampler(&skin_sampler),
                },
            ],
        });
        let entity_shader = device.create_shader_module(::wgpu::ShaderModuleDescriptor {
            label: Some("RustCraft surface entity shader"),
            source: ::wgpu::ShaderSource::Wgsl(ENTITY_SHADER.into()),
        });
        let entity_pl = device.create_pipeline_layout(&::wgpu::PipelineLayoutDescriptor {
            label: Some("RustCraft surface entity PL"),
            bind_group_layouts: &[&entity_bgl],
            push_constant_ranges: &[],
        });
        let entity_v_layout = ::wgpu::VertexBufferLayout {
            array_stride: size_of::<WgpuEntityVertex>() as ::wgpu::BufferAddress,
            step_mode: ::wgpu::VertexStepMode::Vertex,
            attributes: &[
                ::wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: ::wgpu::VertexFormat::Float32x3,
                },
                ::wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: ::wgpu::VertexFormat::Float32x2,
                },
                ::wgpu::VertexAttribute {
                    offset: 20,
                    shader_location: 2,
                    format: ::wgpu::VertexFormat::Uint32,
                },
                ::wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 3,
                    format: ::wgpu::VertexFormat::Unorm8x4,
                },
                ::wgpu::VertexAttribute {
                    offset: 28,
                    shader_location: 4,
                    format: ::wgpu::VertexFormat::Unorm8x4,
                },
            ],
        };
        let make_entity_pipe = |label: &str,
                                blend: Option<::wgpu::BlendState>,
                                depth_write: bool,
                                depth_cmp: ::wgpu::CompareFunction,
                                stencil: ::wgpu::StencilState| {
            device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&entity_pl),
                vertex: ::wgpu::VertexState {
                    module: &entity_shader,
                    entry_point: "entity_vertex",
                    buffers: &[entity_v_layout.clone()],
                },
                fragment: Some(::wgpu::FragmentState {
                    module: &entity_shader,
                    entry_point: "entity_fragment",
                    targets: &[Some(::wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: ::wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: ::wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(::wgpu::DepthStencilState {
                    format: ::wgpu::TextureFormat::Depth24PlusStencil8,
                    depth_write_enabled: depth_write,
                    depth_compare: depth_cmp,
                    stencil,
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview: None,
            })
        };
        let entity_opaque = make_entity_pipe(
            "Surface entity opaque",
            None,
            true,
            ::wgpu::CompareFunction::Less,
            ::wgpu::StencilState::default(),
        );
        let entity_blend = make_entity_pipe(
            "Surface entity blend",
            Some(::wgpu::BlendState::ALPHA_BLENDING),
            false,
            ::wgpu::CompareFunction::LessEqual,
            ::wgpu::StencilState::default(),
        );
        let portal_entity_opaque = make_entity_pipe(
            "Surface portal entity opaque",
            None,
            true,
            ::wgpu::CompareFunction::Less,
            portal_stencil,
        );

        // Overlay pipelines (post-FX, biome tint, HUD)
        let overlay_bind_layout =
            device.create_bind_group_layout(&::wgpu::BindGroupLayoutDescriptor {
                label: Some("RustCraft surface overlay BGL"),
                entries: &[
                    ::wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: ::wgpu::ShaderStages::FRAGMENT,
                        ty: ::wgpu::BindingType::Buffer {
                            ty: ::wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: ::wgpu::BufferSize::new(
                                size_of::<OverlayUniforms>() as u64,
                            ),
                        },
                        count: None,
                    },
                    ::wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: ::wgpu::ShaderStages::FRAGMENT,
                        ty: ::wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: ::wgpu::TextureViewDimension::D2,
                            sample_type: ::wgpu::TextureSampleType::Float { filterable: true },
                        },
                        count: None,
                    },
                    ::wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: ::wgpu::ShaderStages::FRAGMENT,
                        ty: ::wgpu::BindingType::Sampler(::wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let overlay_uniform_buffer = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft surface overlay uniforms"),
            size: (UNIFORM_STRIDE * OVERLAY_UNIFORM_SLOTS) as u64,
            usage: ::wgpu::BufferUsages::UNIFORM | ::wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let overlay_shader = device.create_shader_module(::wgpu::ShaderModuleDescriptor {
            label: Some("RustCraft surface overlay shader"),
            source: ::wgpu::ShaderSource::Wgsl(OVERLAY_SHADER.into()),
        });
        let overlay_pl = device.create_pipeline_layout(&::wgpu::PipelineLayoutDescriptor {
            label: Some("RustCraft surface overlay PL"),
            bind_group_layouts: &[&overlay_bind_layout],
            push_constant_ranges: &[],
        });
        let make_overlay_pipe = |label: &str, frag_ep: &str, blend: Option<::wgpu::BlendState>| {
            device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&overlay_pl),
                vertex: ::wgpu::VertexState {
                    module: &overlay_shader,
                    entry_point: "fullscreen_vertex",
                    buffers: &[],
                },
                fragment: Some(::wgpu::FragmentState {
                    module: &overlay_shader,
                    entry_point: frag_ep,
                    targets: &[Some(::wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: ::wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: ::wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
            })
        };
        let postfx = make_overlay_pipe(
            "Surface postfx",
            "postfx_fragment",
            Some(::wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let biome_darken = make_overlay_pipe(
            "Surface biome darken",
            "biome_fragment",
            Some(::wgpu::BlendState {
                color: ::wgpu::BlendComponent {
                    src_factor: ::wgpu::BlendFactor::Dst,
                    dst_factor: ::wgpu::BlendFactor::Zero,
                    operation: ::wgpu::BlendOperation::Add,
                },
                alpha: ::wgpu::BlendComponent::OVER,
            }),
        );
        let biome_brighten = make_overlay_pipe(
            "Surface biome brighten",
            "biome_fragment",
            Some(::wgpu::BlendState {
                color: ::wgpu::BlendComponent {
                    src_factor: ::wgpu::BlendFactor::Dst,
                    dst_factor: ::wgpu::BlendFactor::One,
                    operation: ::wgpu::BlendOperation::Add,
                },
                alpha: ::wgpu::BlendComponent::OVER,
            }),
        );
        let hud_opaque = make_overlay_pipe("Surface HUD opaque", "hud_fragment", None);
        let hud_alpha = make_overlay_pipe(
            "Surface HUD alpha",
            "hud_fragment",
            Some(::wgpu::BlendState::ALPHA_BLENDING),
        );

        Self {
            world_opaque,
            world_cutout,
            world_trans,
            world_sky,
            portal_mask,
            portal_depth_clear,
            portal_depth_restore,
            portal_opaque,
            portal_cutout,
            portal_trans,
            portal_sky,
            entity_opaque,
            entity_blend,
            portal_entity_opaque,
            postfx,
            biome_darken,
            biome_brighten,
            hud_opaque,
            hud_alpha,
            globals_buffer,
            world_bind_group,
            portal_globals_buffers,
            portal_bind_groups,
            portal_quad_buffers,
            instance_buffer,
            entity_uniform_buffer,
            entity_bind_group,
            overlay_uniform_buffer,
            overlay_bind_layout,
            hud_sampler,
        }
    }
}
