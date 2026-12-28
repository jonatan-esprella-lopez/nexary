#![forbid(unsafe_code)]

//! Live `wgpu` swapchain desktop window runner (`NX-024`, `arquitectura/04_canvas.md`).
//! Renders any `nex_ui::CanvasApp` directly to a native OS GPU swapchain surface
//! via 1 batched draw call per frame with zero CPU readback.

use crate::atlas::GlyphAtlas;
use crate::canvas::{
    batch_display_list_with_atlas, create_canvas_pipeline, upload_atlas_if_dirty, QuadVertex,
};
use accesskit_winit::{
    Adapter as AccessKitAdapter, Event as AccessKitEvent, WindowEvent as AccessKitWindowEvent,
};
use nex_ui::a11y::{self, A11yAction};
use nex_ui::CanvasApp;
use nex_ui_ir::{build_scene, DisplayList};
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowAttributes, WindowId};

/// Launches `app` in a native Windows/Linux window backed by a live `wgpu` GPU swapchain
/// and native OS accessibility (`accesskit_winit`).
pub fn run_gpu_window<A: CanvasApp + 'static>(
    app: A,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let event_loop = EventLoop::<AccessKitEvent>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let mut runner = GpuWindowRunner {
        app,
        initial_width: width,
        initial_height: height,
        proxy,
        state: None,
        a11y_adapter: None,
        cursor: (0.0, 0.0),
        focused_key: None,
        last_scene: DisplayList::default(),
        init_error: None,
    };
    event_loop.run_app(&mut runner).map_err(|e| e.to_string())?;
    if let Some(err) = runner.init_error {
        return Err(err);
    }
    Ok(())
}

struct GpuSurfaceState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    atlas_tex: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    atlas: GlyphAtlas,
}

impl GpuSurfaceState {
    fn new(window: Arc<Window>) -> Result<Self, String> {
        pollster::block_on(Self::new_async(window))
    }

    async fn new_async(window: Arc<Window>) -> Result<Self, String> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance
            .create_surface(Arc::clone(&window))
            .map_err(|e| format!("create_surface failed: {e}"))?;

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .ok_or_else(|| "no compatible GPU adapter for swapchain".to_string())?;

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("nex-gpu-surface-device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_defaults(),
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await
            .map_err(|e| format!("request_device failed: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| "surface exposes no texture formats".to_string())?;

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let (pipeline, atlas_tex, bind_group) = create_canvas_pipeline(&device, format);
        let mut atlas = GlyphAtlas::new();
        upload_atlas_if_dirty(&queue, &atlas_tex, &mut atlas);

        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            pipeline,
            atlas_tex,
            bind_group,
            atlas,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    fn render(&mut self, dl: &DisplayList) {
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            Err(_) => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let verts = batch_display_list_with_atlas(dl, &mut self.atlas);
        upload_atlas_if_dirty(&self.queue, &self.atlas_tex, &mut self.atlas);
        let mut vbytes = Vec::with_capacity(verts.len() * (QuadVertex::STRIDE as usize));
        for v in &verts {
            v.write_le_bytes(&mut vbytes);
        }
        let vbuf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nex-swapchain-vbuf"),
            size: (vbytes.len().max(QuadVertex::STRIDE as usize)) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !vbytes.is_empty() {
            self.queue.write_buffer(&vbuf, 0, &vbytes);
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("nex-swapchain-enc"),
            });
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nex-swapchain-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if !verts.is_empty() {
                rpass.set_pipeline(&self.pipeline);
                rpass.set_bind_group(0, &self.bind_group, &[]);
                rpass.set_vertex_buffer(0, vbuf.slice(..));
                rpass.draw(0..verts.len() as u32, 0..1);
            }
        }
        self.queue.submit(Some(encoder.finish()));
        frame.present();
    }
}

struct GpuWindowRunner<A: CanvasApp> {
    app: A,
    initial_width: u32,
    initial_height: u32,
    proxy: EventLoopProxy<AccessKitEvent>,
    state: Option<GpuSurfaceState>,
    a11y_adapter: Option<AccessKitAdapter>,
    cursor: (f32, f32),
    focused_key: Option<String>,
    last_scene: DisplayList,
    init_error: Option<String>,
}

impl<A: CanvasApp> GpuWindowRunner<A> {
    fn redraw(&mut self) {
        let Some(st) = &mut self.state else {
            return;
        };
        let tree = self.app.view();
        let theme = self.app.theme();
        self.last_scene = build_scene(
            &tree,
            st.config.width as f32,
            st.config.height as f32,
            &theme,
            self.focused_key.as_deref(),
        );
        if let Some(adapter) = &mut self.a11y_adapter {
            let title = self.app.title();
            let semantics = &self.last_scene.semantics;
            adapter.update_if_active(|| a11y::build_tree_update(title, semantics));
        }
        st.render(&self.last_scene);
    }

    fn focus_next(&mut self) {
        let keys = self.last_scene.semantics.focusable_keys();
        if keys.is_empty() {
            self.focused_key = None;
            return;
        }
        let next = match &self.focused_key {
            Some(cur) => keys
                .iter()
                .position(|k| k == cur)
                .map(|i| (i + 1) % keys.len())
                .unwrap_or(0),
            None => 0,
        };
        self.focused_key = Some(keys[next].clone());
    }
}

impl<A: CanvasApp> ApplicationHandler<AccessKitEvent> for GpuWindowRunner<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_none() {
            let attrs = WindowAttributes::default()
                .with_title(format!("{} [GPU wgpu]", self.app.title()))
                .with_inner_size(LogicalSize::new(self.initial_width, self.initial_height))
                .with_visible(false);
            match event_loop.create_window(attrs) {
                Ok(win) => {
                    let adapter = AccessKitAdapter::with_event_loop_proxy(
                        event_loop,
                        &win,
                        self.proxy.clone(),
                    );
                    win.set_visible(true);
                    let win = Arc::new(win);
                    match GpuSurfaceState::new(Arc::clone(&win)) {
                        Ok(st) => {
                            win.request_redraw();
                            self.a11y_adapter = Some(adapter);
                            self.state = Some(st);
                        }
                        Err(e) => {
                            self.init_error = Some(e);
                            event_loop.exit();
                        }
                    }
                }
                Err(e) => {
                    self.init_error = Some(e.to_string());
                    event_loop.exit();
                }
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AccessKitEvent) {
        match event.window_event {
            AccessKitWindowEvent::InitialTreeRequested => {
                if let Some(adapter) = &mut self.a11y_adapter {
                    let title = self.app.title();
                    let semantics = &self.last_scene.semantics;
                    adapter.update_if_active(|| a11y::build_tree_update(title, semantics));
                }
            }
            AccessKitWindowEvent::ActionRequested(req) => {
                if let Some(act) = a11y::resolve_action(&self.last_scene.semantics, &req) {
                    match act {
                        A11yAction::Focus(key) => {
                            self.focused_key = Some(key);
                        }
                        A11yAction::Click { key, action_id } => {
                            self.focused_key = Some(key);
                            self.app.on_action(&action_id);
                        }
                        A11yAction::SetText { key, value } => {
                            self.focused_key = Some(key.clone());
                            if let Some(input_id) = self
                                .last_scene
                                .hit_regions
                                .iter()
                                .find(|r| r.key == key)
                                .and_then(|r| r.input_id.clone())
                            {
                                self.app.on_text_input(&input_id, &value);
                            }
                        }
                    }
                    if let Some(st) = &self.state {
                        st.window.request_redraw();
                    }
                }
            }
            AccessKitWindowEvent::AccessibilityDeactivated => {}
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let (Some(adapter), Some(st)) = (&mut self.a11y_adapter, &self.state) {
            adapter.process_event(&st.window, &event);
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(new_size) => {
                if let Some(st) = &mut self.state {
                    st.resize(new_size.width, new_size.height);
                    st.window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(region) = self
                    .last_scene
                    .hit_test(self.cursor.0, self.cursor.1)
                    .cloned()
                {
                    if region.focusable {
                        self.focused_key = Some(region.key);
                    }
                    if let Some(act) = region.action_id {
                        self.app.on_action(&act);
                    }
                    if let Some(st) = &self.state {
                        st.window.request_redraw();
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 36.0,
                    MouseScrollDelta::PixelDelta(p) => -p.y as f32,
                };
                self.app.on_scroll(dy);
                if let Some(st) = &self.state {
                    st.window.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match event.logical_key {
                    Key::Named(NamedKey::Tab) => self.focus_next(),
                    Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
                        if let Some(key) = self.focused_key.clone() {
                            if let Some(act) = self
                                .last_scene
                                .hit_regions
                                .iter()
                                .find(|r| r.key == key)
                                .and_then(|r| r.action_id.clone())
                            {
                                self.app.on_action(&act);
                            }
                        }
                    }
                    Key::Named(NamedKey::ArrowRight) => {
                        match nex_ui_ir::resolve_arrow_key(
                            &self.last_scene.semantics,
                            self.focused_key.as_deref(),
                            true,
                        ) {
                            nex_ui_ir::KeyNavOutcome::Action(act) => self.app.on_action(&act),
                            nex_ui_ir::KeyNavOutcome::FocusAndAction {
                                focus_key,
                                action_id,
                            } => {
                                self.focused_key = Some(focus_key);
                                self.app.on_action(&action_id);
                            }
                            nex_ui_ir::KeyNavOutcome::None => {}
                        }
                    }
                    Key::Named(NamedKey::ArrowLeft) => {
                        match nex_ui_ir::resolve_arrow_key(
                            &self.last_scene.semantics,
                            self.focused_key.as_deref(),
                            false,
                        ) {
                            nex_ui_ir::KeyNavOutcome::Action(act) => self.app.on_action(&act),
                            nex_ui_ir::KeyNavOutcome::FocusAndAction {
                                focus_key,
                                action_id,
                            } => {
                                self.focused_key = Some(focus_key);
                                self.app.on_action(&action_id);
                            }
                            nex_ui_ir::KeyNavOutcome::None => {}
                        }
                    }
                    Key::Named(NamedKey::Escape) => {
                        if let Some(act) = nex_ui_ir::resolve_escape_key(&self.last_scene.semantics)
                        {
                            self.app.on_action(&act);
                        }
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        match nex_ui_ir::resolve_vertical_arrow_key(
                            &self.last_scene.semantics,
                            self.focused_key.as_deref(),
                            true,
                        ) {
                            nex_ui_ir::KeyNavOutcome::Action(act) => self.app.on_action(&act),
                            nex_ui_ir::KeyNavOutcome::FocusAndAction {
                                focus_key,
                                action_id,
                            } => {
                                self.focused_key = Some(focus_key);
                                self.app.on_action(&action_id);
                            }
                            nex_ui_ir::KeyNavOutcome::None => self.app.on_scroll(28.0),
                        }
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        match nex_ui_ir::resolve_vertical_arrow_key(
                            &self.last_scene.semantics,
                            self.focused_key.as_deref(),
                            false,
                        ) {
                            nex_ui_ir::KeyNavOutcome::Action(act) => self.app.on_action(&act),
                            nex_ui_ir::KeyNavOutcome::FocusAndAction {
                                focus_key,
                                action_id,
                            } => {
                                self.focused_key = Some(focus_key);
                                self.app.on_action(&action_id);
                            }
                            nex_ui_ir::KeyNavOutcome::None => self.app.on_scroll(-28.0),
                        }
                    }
                    Key::Named(NamedKey::Backspace) => {
                        if let Some(key) = self.focused_key.clone() {
                            if let Some(id) = self
                                .last_scene
                                .hit_regions
                                .iter()
                                .find(|r| r.key == key)
                                .and_then(|r| r.input_id.clone())
                            {
                                self.app.on_text_input(&id, "\x08");
                            }
                        }
                    }
                    Key::Character(ref ch) => {
                        if let Some(key) = self.focused_key.clone() {
                            if let Some(id) = self
                                .last_scene
                                .hit_regions
                                .iter()
                                .find(|r| r.key == key)
                                .and_then(|r| r.input_id.clone())
                            {
                                self.app.on_text_input(&id, ch.as_str());
                            }
                        }
                    }
                    _ => {}
                }
                if let Some(st) = &self.state {
                    st.window.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.app.wants_watch_poll() {
            if self.app.poll_reload() {
                if let Some(st) = &self.state {
                    st.window.request_redraw();
                }
            }
            event_loop.set_control_flow(ControlFlow::wait_duration(
                std::time::Duration::from_millis(250),
            ));
        }
    }
}
