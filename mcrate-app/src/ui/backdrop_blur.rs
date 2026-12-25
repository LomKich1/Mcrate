//! Размытый фон за окном настроек (Material 3).
//!
//! egui рисует кадр за один проход, и прочитать пиксели под окном шейдер не может. Поэтому, пока настройки
//! открыты, приложение каждый кадр ещё раз раскладывается во втором контексте (как в `egui_glass::LiveBackdrop`),
//! рисуется в текстуру и размывается (`blur.wgsl`). Пока окно гаснет, выводится последняя картинка.

use std::sync::{Arc, Mutex};

use egui::epaint::Primitive;
use egui::{ClippedPrimitive, Color32, Context, Id, Layout, Rect, Shape, TexturesDelta, Ui, UiBuilder};
use egui_wgpu::{CallbackResources, CallbackTrait, RenderState, ScreenDescriptor};

use crate::settings::Design;
use crate::theme::Theme;

/// Во сколько раз текстура фона меньше экрана: 1 полный размер, 2 или 4 дешевле, сила размытия та же.
const DOWNSCALE: u32 = 1;
/// Сила размытия: сигма Гаусса в логических px.
const BLUR_SIGMA: f32 = 10.0;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Где и как был нарисован корневой `Ui`: второй контекст повторяет это точно.
pub(crate) type Origin = (Id, Rect, Rect, egui::LayerId, Layout);

pub(crate) fn origin(ui: &Ui) -> Origin {
    (ui.scope_id(), ui.max_rect(), ui.clip_rect(), ui.layer_id(), *ui.layout())
}

struct Scene {
    primitives: Vec<ClippedPrimitive>,
    clear: Color32,
}

/// Изменения текстур второго контекста, ещё не отданные видеокарте. egui присылает каждое только раз.
#[derive(Default)]
struct PendingTextures(Mutex<TexturesDelta>);

impl Drop for PendingTextures {
    /// Применить их уже некому, а epaint в отладочной сборке паникует на брошенных изменениях.
    fn drop(&mut self) {
        self.0.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
    }
}

#[derive(Clone)]
pub(crate) struct BackdropBlur {
    twin: Context,
    /// Дизайн, чьи шрифты уже стоят во втором контексте: ставить их каждый кадр дорого.
    fonts: Arc<Mutex<Option<Design>>>,
    scene: Arc<Mutex<Option<Scene>>>,
    textures: Arc<PendingTextures>,
}

impl BackdropBlur {
    pub(crate) fn new(render_state: &RenderState) -> Self {
        let resources = Resources::new(&render_state.device, render_state.target_format);
        render_state.renderer.write().callback_resources.insert(resources);
        Self { twin: Context::default(), fonts: Arc::default(), scene: Arc::default(), textures: Arc::default() }
    }

    /// Раскладывает `draw` во втором контексте и запоминает результат до вывода (`shape`).
    pub(crate) fn capture(&self, ctx: &Context, theme: &Theme, (id, rect, clip, layer, layout): Origin, mut draw: impl FnMut(&mut Ui)) {
        let mut input = ctx.input(|i| i.raw.clone());
        input.events.clear();
        input.dropped_files.clear();
        input.hovered_files.clear();
        self.twin.memory_mut(|memory| *memory = ctx.memory(|memory| memory.clone()));
        // Стиль и масштаб приезжают с копией памяти, а шрифты ставим после неё и только при смене дизайна.
        let mut installed = self.fonts.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *installed != Some(theme.settings.design) {
            let mut fonts = crate::fonts::definitions(theme.settings.design);
            crate::icons::add_to_definitions(&mut fonts);
            self.twin.set_fonts(fonts);
            *installed = Some(theme.settings.design);
        }
        let twin = self.twin.clone();
        let output = self.twin.run_ui(input, |_root| {
            let mut ui = Ui::new(twin.clone(), id, UiBuilder::new().layer_id(layer).max_rect(rect).layout(layout));
            ui.set_clip_rect(clip);
            draw(&mut ui);
        });
        let primitives = self.twin.tessellate(output.shapes, output.pixels_per_point);
        self.textures.0.lock().expect("blur texture lock").append(output.textures_delta);
        *self.scene.lock().expect("blur scene lock") = Some(Scene { primitives, clear: theme.palette.surface });
    }

    /// Фигура, выводящая размытый фон в `rect` с непрозрачностью `fade`.
    pub(crate) fn shape(&self, rect: Rect, fade: f32) -> Shape {
        let scene = self.scene.lock().expect("blur scene lock").take();
        let callback = BlurCallback { scene: Mutex::new(scene), textures: self.textures.clone(), fade };
        Shape::Callback(egui_wgpu::Callback::new_paint_callback(rect, callback))
    }
}

/// Одна из двух текстур в четверть экрана и всё для чтения из неё.
struct Target {
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
}

struct Resources {
    renderer: egui_wgpu::Renderer,
    layout: wgpu::BindGroupLayout,
    blur: wgpu::RenderPipeline,
    show: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    /// Параметры: проход по горизонтали, по вертикали и вывод на экран.
    params: [wgpu::Buffer; 3],
    size: [u32; 2],
    /// `[0]`: сцена и итог (читается проходом по горизонтали), `[1]`: промежуточная, `[2]`: `[0]` для вывода.
    targets: Option<[Target; 3]>,
    srgb: bool,
}

impl Resources {
    fn new(device: &wgpu::Device, screen_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("blur.wgsl"));
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let uniform = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mcrate_blur"),
            entries: &[entry(0, texture), entry(1, sampler), entry(2, uniform)],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mcrate_blur"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |fragment: &str, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mcrate_blur"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let blur = pipeline("fs_blur", FORMAT, None);
        let show = pipeline("fs_show", screen_format, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));
        let params = std::array::from_fn(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mcrate_blur_params"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mcrate_blur"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let renderer = egui_wgpu::Renderer::new(device, FORMAT, egui_wgpu::RendererOptions::default());
        Self { renderer, layout, blur, show, sampler, params, size: [0, 0], targets: None, srgb: screen_format.is_srgb() }
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if self.targets.is_some() && self.size == size {
            return;
        }
        let views: [wgpu::TextureView; 2] = std::array::from_fn(|_| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("mcrate_blur_target"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            texture.create_view(&wgpu::TextureViewDescriptor::default())
        });
        let [first, second] = views;
        let target = |view: wgpu::TextureView, params: &wgpu::Buffer| {
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mcrate_blur"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: params.as_entire_binding() },
                ],
            });
            Target { view, bind }
        };
        let shown = target(first.clone(), &self.params[2]);
        self.targets = Some([target(first, &self.params[0]), target(second, &self.params[1]), shown]);
        self.size = size;
    }

    fn write_params(&self, queue: &wgpu::Queue, index: usize, values: [f32; 4]) {
        let bytes: Vec<u8> = values.iter().flat_map(|value| value.to_ne_bytes()).collect();
        queue.write_buffer(&self.params[index], 0, &bytes);
    }
}

fn pass<'a>(encoder: &'a mut wgpu::CommandEncoder, view: &wgpu::TextureView, clear: wgpu::Color) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("mcrate_blur"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    })
}

struct BlurCallback {
    scene: Mutex<Option<Scene>>,
    textures: Arc<PendingTextures>,
    fade: f32,
}

impl CallbackTrait for BlurCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = resources.get_mut::<Resources>() else { return Vec::new() };
        res.write_params(queue, 2, [0.0, 0.0, self.fade, if res.srgb { 1.0 } else { 0.0 }]);
        let Some(mut scene) = self.scene.lock().ok().and_then(|mut scene| scene.take()) else { return Vec::new() };
        if screen.size_in_pixels.contains(&0) {
            return Vec::new();
        }
        // Колбэки сцены (свои шейдеры) во втором рендерере ресурсов не имеют: пропускаем их.
        scene.primitives.retain(|p| matches!(p.primitive, Primitive::Mesh(_)));
        let mut textures = std::mem::take(&mut *self.textures.0.lock().expect("blur texture lock"));
        for (id, deltas) in &textures.set {
            for delta in deltas {
                res.renderer.update_texture(device, queue, *id, delta);
            }
        }
        let size = screen.size_in_pixels.map(|side| (side / DOWNSCALE).max(1));
        res.ensure_targets(device, size);
        let small = ScreenDescriptor { size_in_pixels: size, pixels_per_point: screen.pixels_per_point / DOWNSCALE as f32 };
        let commands = res.renderer.update_buffers(device, queue, encoder, &scene.primitives, &small);
        let sigma = BLUR_SIGMA * screen.pixels_per_point / DOWNSCALE as f32;
        res.write_params(queue, 0, [1.0 / size[0] as f32, 0.0, sigma, 0.0]);
        res.write_params(queue, 1, [0.0, 1.0 / size[1] as f32, sigma, 0.0]);
        let Some(targets) = res.targets.as_ref() else { return commands };
        {
            let [r, g, b, _] = scene.clear.to_array().map(|channel| f64::from(channel) / 255.0);
            let clear = wgpu::Color { r, g, b, a: 1.0 };
            let mut scene_pass = pass(encoder, &targets[0].view, clear).forget_lifetime();
            res.renderer.render(&mut scene_pass, &scene.primitives, &small);
        }
        for (from, to) in [(0, 1), (1, 0)] {
            let mut blur_pass = pass(encoder, &targets[to].view, wgpu::Color::BLACK);
            blur_pass.set_pipeline(&res.blur);
            blur_pass.set_bind_group(0, &targets[from].bind, &[]);
            blur_pass.draw(0..3, 0..1);
        }
        for id in &textures.free {
            res.renderer.free_texture(id);
        }
        textures.clear();
        commands
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &CallbackResources) {
        let Some(res) = resources.get::<Resources>() else { return };
        let Some(targets) = res.targets.as_ref() else { return };
        pass.set_pipeline(&res.show);
        pass.set_bind_group(0, &targets[2].bind, &[]);
        pass.draw(0..3, 0..1);
    }
}
