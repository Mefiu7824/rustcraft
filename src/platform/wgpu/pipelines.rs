//! WGPU bind groups, vertex layouts, world/portal stencil render pipelines, and compute post-process pipeline.

use super::shaders::{POST_PROCESS_SHADER, SHADER};
use super::types::{Globals, GpuVertex, TEXTURE_LAYER_COUNT, VulkanContext};

pub(super) struct BuiltPipelines {
    pub(super) pipeline: ::wgpu::RenderPipeline,
    pub(super) cutout_pipeline: ::wgpu::RenderPipeline,
    pub(super) transparent_pipeline: ::wgpu::RenderPipeline,
    pub(super) sky_pipeline: ::wgpu::RenderPipeline,
    pub(super) portal_mask_pipeline: ::wgpu::RenderPipeline,
    pub(super) portal_depth_clear_pipeline: ::wgpu::RenderPipeline,
    pub(super) portal_depth_restore_pipeline: ::wgpu::RenderPipeline,
    pub(super) portal_pipeline: ::wgpu::RenderPipeline,
    pub(super) portal_cutout_pipeline: ::wgpu::RenderPipeline,
    pub(super) portal_transparent_pipeline: ::wgpu::RenderPipeline,
    pub(super) portal_sky_pipeline: ::wgpu::RenderPipeline,
    pub(super) bind_group: ::wgpu::BindGroup,
    pub(super) globals_buffer: ::wgpu::Buffer,
    pub(super) portal_globals_buffers: [::wgpu::Buffer; 2],
    pub(super) portal_bind_groups: [::wgpu::BindGroup; 2],
    pub(super) portal_quad_buffers: [::wgpu::Buffer; 2],
    pub(super) instance_buffer: ::wgpu::Buffer,
    pub(super) post_pipeline: ::wgpu::ComputePipeline,
    pub(super) post_bind_layout: ::wgpu::BindGroupLayout,
}

fn transparent_color_targets() -> [Option<::wgpu::ColorTargetState>; 2] {
    [
        Some(::wgpu::ColorTargetState {
            format: ::wgpu::TextureFormat::Rgba8Unorm,
            blend: Some(::wgpu::BlendState::ALPHA_BLENDING),
            write_mask: ::wgpu::ColorWrites::ALL,
        }),
        // DLACZEGO: Woda i szkło nie mogą nadpisywać bufora głębi liniowej (`R32Float`),
        // ponieważ encje CPU (np. ryby pod wodą) testują głębię względem tego bufora.
        Some(::wgpu::ColorTargetState {
            format: ::wgpu::TextureFormat::R32Float,
            blend: None,
            write_mask: ::wgpu::ColorWrites::empty(),
        }),
    ]
}

fn create_world_pipeline_set(
    device: &::wgpu::Device,
    shader: &::wgpu::ShaderModule,
    pipeline_layout: &::wgpu::PipelineLayout,
    vertex_layout: &::wgpu::VertexBufferLayout<'_>,
    instance_layout: &::wgpu::VertexBufferLayout<'_>,
    stencil: ::wgpu::StencilState,
    label_prefix: &str,
) -> (
    ::wgpu::RenderPipeline,
    ::wgpu::RenderPipeline,
    ::wgpu::RenderPipeline,
    ::wgpu::RenderPipeline,
) {
    let color_targets = [
        Some(::wgpu::ColorTargetState {
            format: ::wgpu::TextureFormat::Rgba8Unorm,
            blend: None,
            write_mask: ::wgpu::ColorWrites::ALL,
        }),
        Some(::wgpu::ColorTargetState {
            format: ::wgpu::TextureFormat::R32Float,
            blend: None,
            write_mask: ::wgpu::ColorWrites::ALL,
        }),
    ];

    let pipeline = device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
        label: Some(&format!("{label_prefix} opaque")),
        layout: Some(pipeline_layout),
        vertex: ::wgpu::VertexState {
            module: shader,
            entry_point: "world_vertex",
            buffers: &[vertex_layout.clone(), instance_layout.clone()],
        },
        fragment: Some(::wgpu::FragmentState {
            module: shader,
            entry_point: "world_fragment",
            targets: &color_targets,
        }),
        primitive: ::wgpu::PrimitiveState {
            cull_mode: Some(::wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(::wgpu::DepthStencilState {
            format: ::wgpu::TextureFormat::Depth24PlusStencil8,
            depth_write_enabled: true,
            depth_compare: ::wgpu::CompareFunction::Less,
            stencil: stencil.clone(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
    });

    let cutout_pipeline = device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
        label: Some(&format!("{label_prefix} cutout")),
        layout: Some(pipeline_layout),
        vertex: ::wgpu::VertexState {
            module: shader,
            entry_point: "world_vertex",
            buffers: &[vertex_layout.clone(), instance_layout.clone()],
        },
        fragment: Some(::wgpu::FragmentState {
            module: shader,
            entry_point: "world_fragment_cutout",
            targets: &color_targets,
        }),
        primitive: ::wgpu::PrimitiveState {
            cull_mode: Some(::wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(::wgpu::DepthStencilState {
            format: ::wgpu::TextureFormat::Depth24PlusStencil8,
            depth_write_enabled: true,
            depth_compare: ::wgpu::CompareFunction::Less,
            stencil: stencil.clone(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
    });

    let transparent_targets = transparent_color_targets();
    let transparent_pipeline = device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
        label: Some(&format!("{label_prefix} transparent")),
        layout: Some(pipeline_layout),
        vertex: ::wgpu::VertexState {
            module: shader,
            entry_point: "world_vertex",
            buffers: &[vertex_layout.clone(), instance_layout.clone()],
        },
        fragment: Some(::wgpu::FragmentState {
            module: shader,
            entry_point: "world_fragment_trans",
            targets: &transparent_targets,
        }),
        primitive: ::wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(::wgpu::DepthStencilState {
            format: ::wgpu::TextureFormat::Depth24PlusStencil8,
            depth_write_enabled: false,
            depth_compare: ::wgpu::CompareFunction::LessEqual,
            stencil: stencil.clone(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
    });

    let sky_pipeline = device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
        label: Some(&format!("{label_prefix} sky")),
        layout: Some(pipeline_layout),
        vertex: ::wgpu::VertexState {
            module: shader,
            entry_point: "sky_vertex",
            buffers: &[],
        },
        fragment: Some(::wgpu::FragmentState {
            module: shader,
            entry_point: "sky_fragment",
            targets: &color_targets,
        }),
        primitive: Default::default(),
        depth_stencil: Some(::wgpu::DepthStencilState {
            format: ::wgpu::TextureFormat::Depth24PlusStencil8,
            depth_write_enabled: false,
            depth_compare: ::wgpu::CompareFunction::Equal,
            stencil,
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
    });

    (pipeline, cutout_pipeline, transparent_pipeline, sky_pipeline)
}

impl VulkanContext {
    pub(super) fn build_pipelines(
        device: &::wgpu::Device,
        texture: &::wgpu::Texture,
    ) -> BuiltPipelines {
        let shader = device.create_shader_module(::wgpu::ShaderModuleDescriptor {
            label: Some("RustCraft world shader"),
            source: ::wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let texture_view = texture.create_view(&::wgpu::TextureViewDescriptor {
            dimension: Some(::wgpu::TextureViewDimension::D2Array),
            array_layer_count: Some(TEXTURE_LAYER_COUNT),
            ..Default::default()
        });

        let sampler = device.create_sampler(&::wgpu::SamplerDescriptor {
            mag_filter: ::wgpu::FilterMode::Nearest,
            min_filter: ::wgpu::FilterMode::Nearest,
            mipmap_filter: ::wgpu::FilterMode::Linear,
            address_mode_u: ::wgpu::AddressMode::Repeat,
            address_mode_v: ::wgpu::AddressMode::Repeat,
            ..Default::default()
        });

        let create_globals_buf = |label: &str| {
            device.create_buffer(&::wgpu::BufferDescriptor {
                label: Some(label),
                size: size_of::<Globals>() as u64,
                usage: ::wgpu::BufferUsages::UNIFORM | ::wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let globals_buffer = create_globals_buf("RustCraft camera uniforms");
        let portal_globals_buffers = [
            create_globals_buf("RustCraft portal 0 uniforms"),
            create_globals_buf("RustCraft portal 1 uniforms"),
        ];

        let create_quad_buf = |label: &str| {
            device.create_buffer(&::wgpu::BufferDescriptor {
                label: Some(label),
                size: (6 * 3 * size_of::<f32>()) as u64,
                usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let portal_quad_buffers = [
            create_quad_buf("RustCraft portal 0 quad"),
            create_quad_buf("RustCraft portal 1 quad"),
        ];

        let bind_layout = device.create_bind_group_layout(&::wgpu::BindGroupLayoutDescriptor {
            label: Some("RustCraft world bindings"),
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
                        sample_type: ::wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: ::wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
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

        let make_bind_group = |label: &str, buf: &::wgpu::Buffer| {
            device.create_bind_group(&::wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &bind_layout,
                entries: &[
                    ::wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    },
                    ::wgpu::BindGroupEntry {
                        binding: 1,
                        resource: ::wgpu::BindingResource::TextureView(&texture_view),
                    },
                    ::wgpu::BindGroupEntry {
                        binding: 2,
                        resource: ::wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            })
        };
        let bind_group = make_bind_group("RustCraft world bind group", &globals_buffer);
        let portal_bind_groups = [
            make_bind_group("RustCraft portal 0 bind group", &portal_globals_buffers[0]),
            make_bind_group("RustCraft portal 1 bind group", &portal_globals_buffers[1]),
        ];

        let pipeline_layout = device.create_pipeline_layout(&::wgpu::PipelineLayoutDescriptor {
            label: Some("RustCraft world pipeline layout"),
            bind_group_layouts: &[&bind_layout],
            push_constant_ranges: &[],
        });

        let vertex_layout = ::wgpu::VertexBufferLayout {
            array_stride: size_of::<GpuVertex>() as u64,
            step_mode: ::wgpu::VertexStepMode::Vertex,
            attributes: &[
                ::wgpu::VertexAttribute {
                    format: ::wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                },
                ::wgpu::VertexAttribute {
                    format: ::wgpu::VertexFormat::Unorm8x2,
                    offset: 12,
                    shader_location: 1,
                },
                ::wgpu::VertexAttribute {
                    format: ::wgpu::VertexFormat::Unorm8x4,
                    offset: 16,
                    shader_location: 2,
                },
                ::wgpu::VertexAttribute {
                    format: ::wgpu::VertexFormat::Uint32,
                    offset: 20,
                    shader_location: 3,
                },
            ],
        };

        let instance_layout = ::wgpu::VertexBufferLayout {
            array_stride: 4,
            step_mode: ::wgpu::VertexStepMode::Instance,
            attributes: &[::wgpu::VertexAttribute {
                format: ::wgpu::VertexFormat::Float32,
                offset: 0,
                shader_location: 4,
            }],
        };

        let (pipeline, cutout_pipeline, transparent_pipeline, sky_pipeline) =
            create_world_pipeline_set(
                device,
                &shader,
                &pipeline_layout,
                &vertex_layout,
                &instance_layout,
                ::wgpu::StencilState::default(),
                "RustCraft main",
            );

        let stencil_eq_face = ::wgpu::StencilFaceState {
            compare: ::wgpu::CompareFunction::Equal,
            fail_op: ::wgpu::StencilOperation::Keep,
            depth_fail_op: ::wgpu::StencilOperation::Keep,
            pass_op: ::wgpu::StencilOperation::Keep,
        };
        let portal_stencil_eq = ::wgpu::StencilState {
            front: stencil_eq_face,
            back: stencil_eq_face,
            read_mask: 0xFF,
            write_mask: 0x00,
        };
        let (portal_pipeline, portal_cutout_pipeline, portal_transparent_pipeline, portal_sky_pipeline) =
            create_world_pipeline_set(
                device,
                &shader,
                &pipeline_layout,
                &vertex_layout,
                &instance_layout,
                portal_stencil_eq.clone(),
                "RustCraft portal",
            );

        let no_color_targets = [
            Some(::wgpu::ColorTargetState {
                format: ::wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: ::wgpu::ColorWrites::empty(),
            }),
            Some(::wgpu::ColorTargetState {
                format: ::wgpu::TextureFormat::R32Float,
                blend: None,
                write_mask: ::wgpu::ColorWrites::empty(),
            }),
        ];
        let stencil_write_face = ::wgpu::StencilFaceState {
            compare: ::wgpu::CompareFunction::Always,
            fail_op: ::wgpu::StencilOperation::Keep,
            depth_fail_op: ::wgpu::StencilOperation::Keep,
            pass_op: ::wgpu::StencilOperation::Replace,
        };
        let portal_quad_layout = ::wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: ::wgpu::VertexStepMode::Vertex,
            attributes: &[::wgpu::VertexAttribute {
                format: ::wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            }],
        };
        let portal_mask_pipeline = device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
            label: Some("RustCraft portal mask pipeline"),
            layout: Some(&pipeline_layout),
            vertex: ::wgpu::VertexState {
                module: &shader,
                entry_point: "portal_quad_vertex",
                buffers: &[portal_quad_layout.clone()],
            },
            fragment: Some(::wgpu::FragmentState {
                module: &shader,
                entry_point: "portal_mask_fragment",
                targets: &no_color_targets,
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
                    front: stencil_write_face,
                    back: stencil_write_face,
                    read_mask: 0xFF,
                    write_mask: 0xFF,
                },
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
        });

        let depth_clear_targets = [
            Some(::wgpu::ColorTargetState {
                format: ::wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: ::wgpu::ColorWrites::empty(),
            }),
            Some(::wgpu::ColorTargetState {
                format: ::wgpu::TextureFormat::R32Float,
                blend: None,
                write_mask: ::wgpu::ColorWrites::ALL,
            }),
        ];
        let portal_depth_clear_pipeline =
            device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
                label: Some("RustCraft portal depth clear pipeline"),
                layout: Some(&pipeline_layout),
                vertex: ::wgpu::VertexState {
                    module: &shader,
                    entry_point: "portal_depth_clear_vertex",
                    buffers: &[],
                },
                fragment: Some(::wgpu::FragmentState {
                    module: &shader,
                    entry_point: "portal_mask_fragment",
                    targets: &depth_clear_targets,
                }),
                primitive: Default::default(),
                depth_stencil: Some(::wgpu::DepthStencilState {
                    format: ::wgpu::TextureFormat::Depth24PlusStencil8,
                    depth_write_enabled: true,
                    depth_compare: ::wgpu::CompareFunction::Always,
                    stencil: portal_stencil_eq.clone(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview: None,
            });
        let portal_depth_restore_pipeline =
            device.create_render_pipeline(&::wgpu::RenderPipelineDescriptor {
                label: Some("RustCraft portal depth restore pipeline"),
                layout: Some(&pipeline_layout),
                vertex: ::wgpu::VertexState {
                    module: &shader,
                    entry_point: "portal_quad_vertex",
                    buffers: &[portal_quad_layout],
                },
                fragment: Some(::wgpu::FragmentState {
                    module: &shader,
                    entry_point: "portal_quad_depth_fragment",
                    targets: &depth_clear_targets,
                }),
                primitive: ::wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(::wgpu::DepthStencilState {
                    format: ::wgpu::TextureFormat::Depth24PlusStencil8,
                    depth_write_enabled: false,
                    depth_compare: ::wgpu::CompareFunction::Always,
                    stencil: portal_stencil_eq,
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview: None,
            });

        let post_shader = device.create_shader_module(::wgpu::ShaderModuleDescriptor {
            label: Some("RustCraft compute post-process"),
            source: ::wgpu::ShaderSource::Wgsl(POST_PROCESS_SHADER.into()),
        });

        let post_bind_layout = device.create_bind_group_layout(&::wgpu::BindGroupLayoutDescriptor {
            label: Some("RustCraft compute bind layout"),
            entries: &[
                ::wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ::wgpu::ShaderStages::COMPUTE,
                    ty: ::wgpu::BindingType::Texture {
                        sample_type: ::wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: ::wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ::wgpu::ShaderStages::COMPUTE,
                    ty: ::wgpu::BindingType::Texture {
                        sample_type: ::wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: ::wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ::wgpu::ShaderStages::COMPUTE,
                    ty: ::wgpu::BindingType::Buffer {
                        ty: ::wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ::wgpu::ShaderStages::COMPUTE,
                    ty: ::wgpu::BindingType::Buffer {
                        ty: ::wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let post_pipeline_layout = device.create_pipeline_layout(&::wgpu::PipelineLayoutDescriptor {
            label: Some("RustCraft compute pipeline layout"),
            bind_group_layouts: &[&post_bind_layout],
            push_constant_ranges: &[],
        });

        let post_pipeline = device.create_compute_pipeline(&::wgpu::ComputePipelineDescriptor {
            label: Some("RustCraft compute pipeline"),
            layout: Some(&post_pipeline_layout),
            module: &post_shader,
            entry_point: "post_process",
        });

        let instance_buffer = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft chunk instance buffer"),
            size: 8192 * 4,
            usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        BuiltPipelines {
            pipeline,
            cutout_pipeline,
            transparent_pipeline,
            sky_pipeline,
            portal_mask_pipeline,
            portal_depth_clear_pipeline,
            portal_depth_restore_pipeline,
            portal_pipeline,
            portal_cutout_pipeline,
            portal_transparent_pipeline,
            portal_sky_pipeline,
            bind_group,
            globals_buffer,
            portal_globals_buffers,
            portal_bind_groups,
            portal_quad_buffers,
            instance_buffer,
            post_pipeline,
            post_bind_layout,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::transparent_color_targets;

    #[test]
    fn transparent_pipeline_does_not_write_linear_depth() {
        let targets = transparent_color_targets();
        let color_target = targets[0].as_ref().expect("color target must exist");
        assert_eq!(color_target.format, ::wgpu::TextureFormat::Rgba8Unorm);
        assert!(color_target.blend.is_some());
        assert_eq!(color_target.write_mask, ::wgpu::ColorWrites::ALL);

        let depth_target = targets[1].as_ref().expect("linear depth target must exist");
        assert_eq!(depth_target.format, ::wgpu::TextureFormat::R32Float);
        assert_eq!(depth_target.write_mask, ::wgpu::ColorWrites::empty());
    }
}
