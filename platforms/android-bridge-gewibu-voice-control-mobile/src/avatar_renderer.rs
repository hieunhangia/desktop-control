use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use anyhow::{Result, anyhow};
use avatar_wgpu::{
    AvatarPipelineConfig, AvatarRenderInput, AvatarRenderPipeline, select_surface_format,
    select_transparent_alpha_mode,
};
use jni::JNIEnv;
use jni::objects::{JClass, JObject};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jfloat, jint, jlong};
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, DisplayHandle, HandleError, HasDisplayHandle,
    HasWindowHandle, RawDisplayHandle, RawWindowHandle, WindowHandle,
};
use tokio::runtime::{Builder, Runtime};

use crate::avatar_engine::MobileAvatarEngine;

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: *mut c_void, surface: *mut c_void) -> *mut c_void;
    fn ANativeWindow_release(window: *mut c_void);
}

static ACTIVE_ENGINE: OnceLock<Mutex<Option<Weak<MobileAvatarEngine>>>> = OnceLock::new();

fn active_engine_slot() -> &'static Mutex<Option<Weak<MobileAvatarEngine>>> {
    ACTIVE_ENGINE.get_or_init(|| Mutex::new(None))
}

pub fn register_active_engine(engine: &Arc<MobileAvatarEngine>) {
    if let Ok(mut guard) = active_engine_slot().lock() {
        *guard = Some(Arc::downgrade(engine));
    }
}

fn current_active_engine() -> Option<Arc<MobileAvatarEngine>> {
    active_engine_slot()
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(Weak::upgrade))
}

struct AndroidNativeWindow {
    ptr: NonNull<c_void>,
}

// Safety: ANativeWindow is reference-counted and thread-safe for ownership transfer.
unsafe impl Send for AndroidNativeWindow {}
unsafe impl Sync for AndroidNativeWindow {}

impl AndroidNativeWindow {
    fn from_surface(env: &JNIEnv<'_>, surface: &JObject<'_>) -> Result<Self> {
        if surface.is_null() {
            return Err(anyhow!("Android Surface is null"));
        }
        let raw_env = env.get_native_interface() as *mut c_void;
        let raw_surface = surface.as_raw() as *mut c_void;
        // Safety: raw_env is a valid JNIEnv* for the current call and raw_surface is a non-null jobject.
        let win = unsafe { ANativeWindow_fromSurface(raw_env, raw_surface) };
        NonNull::new(win)
            .map(|ptr| Self { ptr })
            .ok_or_else(|| anyhow!("ANativeWindow_fromSurface returned null"))
    }
}

impl HasWindowHandle for AndroidNativeWindow {
    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
        let handle = AndroidNdkWindowHandle::new(self.ptr);
        // Safety: `self.ptr` stays valid for the lifetime of `&self` (released only in `Drop`).
        unsafe { Ok(WindowHandle::borrow_raw(RawWindowHandle::AndroidNdk(handle))) }
    }
}

impl HasDisplayHandle for AndroidNativeWindow {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        let handle = AndroidDisplayHandle::new();
        // Safety: AndroidDisplayHandle carries no pointers and is always valid.
        unsafe { Ok(DisplayHandle::borrow_raw(RawDisplayHandle::Android(handle))) }
    }
}

impl Drop for AndroidNativeWindow {
    fn drop(&mut self) {
        // Safety: `self.ptr` was acquired from ANativeWindow_fromSurface and is released exactly once here.
        unsafe { ANativeWindow_release(self.ptr.as_ptr()) };
    }
}

// Strict drop order: pipeline, surface, config, queue, and device MUST be declared before `_window`
// so wgpu tears down the swapchain and device before `ANativeWindow_release` runs.
struct SurfaceState {
    pipeline: AvatarRenderPipeline,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    queue: wgpu::Queue,
    device: wgpu::Device,
    _window: AndroidNativeWindow,
}

fn sanitize_density(density: f32) -> f32 {
    if density.is_finite() && density > 0.0 {
        density
    } else {
        1.0
    }
}

pub struct MobileAvatarRenderer {
    instance: wgpu::Instance,
    rt: Runtime,
    surface_state: Option<SurfaceState>,
    density: f32,
}

impl MobileAvatarRenderer {
    pub fn new() -> Result<Self> {
        let rt = Builder::new_current_thread().build()?;
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            ..Default::default()
        });
        Ok(Self {
            instance,
            rt,
            surface_state: None,
            density: 1.0,
        })
    }

    pub fn attach_surface(
        &mut self,
        env: &JNIEnv<'_>,
        surface_obj: &JObject<'_>,
        width: i32,
        height: i32,
        density: f32,
    ) -> Result<()> {
        self.detach_surface();

        if width <= 0 || height <= 0 {
            return Err(anyhow!("Invalid surface dimensions: {width}x{height}"));
        }
        let width = width as u32;
        let height = height as u32;
        let density = sanitize_density(density);

        let window = AndroidNativeWindow::from_surface(env, surface_obj)?;
        let raw_window_handle = window
            .window_handle()
            .map_err(|e| anyhow!("window_handle failed: {e}"))?
            .as_raw();
        let raw_display_handle = window
            .display_handle()
            .map_err(|e| anyhow!("display_handle failed: {e}"))?
            .as_raw();

        // Safety: `window` is stored inside `SurfaceState` after `surface` and `device`, guaranteeing
        // it outlives `surface` on drop.
        let surface: wgpu::Surface<'static> = unsafe {
            self.instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle,
                    raw_window_handle,
                })
                .map_err(|e| anyhow!("create_surface_unsafe failed: {e}"))?
        };

        let (adapter, device, queue) = self.rt.block_on(async {
            let adapter = match self
                .instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: false,
                })
                .await
            {
                Ok(a) => a,
                Err(first_err) => {
                    tracing::warn!(
                        error = %first_err,
                        "LowPower adapter request failed; retrying with HighPerformance"
                    );
                    self.instance
                        .request_adapter(&wgpu::RequestAdapterOptions {
                            power_preference: wgpu::PowerPreference::HighPerformance,
                            compatible_surface: Some(&surface),
                            force_fallback_adapter: false,
                        })
                        .await
                        .map_err(|e| anyhow!("request_adapter failed: {e}"))?
                }
            };

            let adapter_limits = adapter.limits();
            if !adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::VERTEX_STORAGE)
            {
                return Err(anyhow!(
                    "Adapter does not support DownlevelFlags::VERTEX_STORAGE required for avatar skinning"
                ));
            }
            if adapter_limits.max_storage_buffers_per_shader_stage < 1 {
                return Err(anyhow!(
                    "Adapter does not support vertex storage buffers required for avatar skinning"
                ));
            }
            if !adapter
                .get_texture_format_features(avatar_wgpu::OFFSCREEN_FORMAT)
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4)
            {
                return Err(anyhow!(
                    "Adapter does not support 4x MSAA for offscreen format {:?}",
                    avatar_wgpu::OFFSCREEN_FORMAT
                ));
            }
            if !adapter
                .get_texture_format_features(avatar_wgpu::DEPTH_FORMAT)
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4)
            {
                return Err(anyhow!(
                    "Adapter does not support 4x MSAA for depth format {:?}",
                    avatar_wgpu::DEPTH_FORMAT
                ));
            }
            let mut required_limits = wgpu::Limits::downlevel_defaults()
                .using_resolution(adapter_limits.clone())
                .using_alignment(adapter_limits.clone());
            required_limits.max_storage_buffers_per_shader_stage = required_limits
                .max_storage_buffers_per_shader_stage
                .min(adapter_limits.max_storage_buffers_per_shader_stage);

            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("gewibu_android_avatar_device"),
                    required_features: wgpu::Features::empty(),
                    required_limits,
                    ..Default::default()
                })
                .await
                .map_err(|e| anyhow!("request_device failed: {e}"))?;

            Ok::<_, anyhow::Error>((adapter, device, queue))
        })?;

        device.on_uncaptured_error(Arc::new(|err| {
            tracing::error!(error = %err, "Uncaptured Android avatar wgpu error");
        }));

        let caps = surface.get_capabilities(&adapter);
        let format = select_surface_format(&caps.formats)
            .ok_or_else(|| anyhow!("Android surface reports no supported texture formats"))?;
        let alpha_mode = select_transparent_alpha_mode(&caps.alpha_modes);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let pipeline = AvatarRenderPipeline::new(
            &device,
            &queue,
            AvatarPipelineConfig {
                surface_format: format,
                ssaa_override: Some(1),
                post_multiplied: alpha_mode == wgpu::CompositeAlphaMode::PostMultiplied,
            },
        );

        self.density = density;
        self.surface_state = Some(SurfaceState {
            pipeline,
            surface,
            config,
            queue,
            device,
            _window: window,
        });

        Ok(())
    }

    pub fn resize(&mut self, width: i32, height: i32, density: f32) -> bool {
        if width <= 0 || height <= 0 {
            return false;
        }
        let Some(state) = self.surface_state.as_mut() else {
            return false;
        };
        self.density = sanitize_density(density);
        let new_w = width as u32;
        let new_h = height as u32;
        if state.config.width != new_w || state.config.height != new_h {
            state.config.width = new_w;
            state.config.height = new_h;
            state.surface.configure(&state.device, &state.config);
        }
        true
    }

    pub fn render_frame(&mut self) -> i32 {
        let Some(engine) = current_active_engine() else {
            return 0;
        };
        let Some(state) = self.surface_state.as_mut() else {
            return 0;
        };
        let w = state.config.width.max(1);
        let h = state.config.height.max(1);
        let aspect = w as f32 / h as f32;
        let density = self.density;

        let mut override_result: Option<i32> = None;
        let mut detach_after = false;

        let outcome = engine.step_and_render(aspect, |model, snapshot| {
            let frame = match state.surface.get_current_texture() {
                Ok(tex) => tex,
                Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                    state.surface.configure(&state.device, &state.config);
                    override_result = Some(16);
                    return;
                }
                Err(wgpu::SurfaceError::Timeout) => {
                    override_result = Some(33);
                    return;
                }
                Err(wgpu::SurfaceError::OutOfMemory) => {
                    tracing::error!("Android avatar surface returned OutOfMemory; detaching");
                    detach_after = true;
                    override_result = Some(-1);
                    return;
                }
                Err(wgpu::SurfaceError::Other) => {
                    tracing::warn!("Android avatar surface returned SurfaceError::Other");
                    override_result = Some(33);
                    return;
                }
            };

            let view = frame
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            state.pipeline.prepare(
                &state.device,
                &state.queue,
                AvatarRenderInput { model, snapshot },
                [w, h],
                density,
            );

            let mut encoder =
                state
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("gewibu_android_avatar_encoder"),
                    });
            state.pipeline.render_offscreen(&mut encoder, model);
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("gewibu_android_avatar_surface_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                state.pipeline.render_blit(&mut pass);
            }
            state.queue.submit(Some(encoder.finish()));
            frame.present();
        });

        if detach_after {
            self.detach_surface();
        }
        if let Some(code) = override_result {
            return code;
        }
        if !outcome.rendered {
            return 0;
        }
        outcome.next_frame_interval_ms as i32
    }

    pub fn detach_surface(&mut self) {
        self.surface_state = None;
    }
}

unsafe fn renderer_mut<'a>(handle: jlong) -> Option<&'a mut MobileAvatarRenderer> {
    if handle == 0 {
        return None;
    }
    let ptr = handle as *mut MobileAvatarRenderer;
    // Safety: caller guarantees `handle` came from `nativeCreateRenderer` and is still live.
    unsafe { ptr.as_mut() }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_gehihi_android_avatar_AvatarNativeBridge_nativeCreateRenderer(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jlong {
    match MobileAvatarRenderer::new() {
        Ok(renderer) => Box::into_raw(Box::new(renderer)) as jlong,
        Err(err) => {
            tracing::warn!(error = %err, "Failed to create MobileAvatarRenderer");
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_gehihi_android_avatar_AvatarNativeBridge_nativeAttachSurface(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    surface: JObject<'_>,
    width: jint,
    height: jint,
    density: jfloat,
) -> jboolean {
    let Some(renderer) = (unsafe { renderer_mut(handle) }) else {
        return JNI_FALSE;
    };
    match renderer.attach_surface(&env, &surface, width, height, density) {
        Ok(()) => JNI_TRUE,
        Err(err) => {
            tracing::warn!(error = %err, "Failed to attach Android avatar surface");
            JNI_FALSE
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_gehihi_android_avatar_AvatarNativeBridge_nativeResizeSurface(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    width: jint,
    height: jint,
    density: jfloat,
) -> jboolean {
    let Some(renderer) = (unsafe { renderer_mut(handle) }) else {
        return JNI_FALSE;
    };
    if renderer.resize(width, height, density) {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_gehihi_android_avatar_AvatarNativeBridge_nativeRenderFrame(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jint {
    let Some(renderer) = (unsafe { renderer_mut(handle) }) else {
        return 0;
    };
    renderer.render_frame()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_gehihi_android_avatar_AvatarNativeBridge_nativeDetachSurface(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) {
    if let Some(renderer) = unsafe { renderer_mut(handle) } {
        renderer.detach_surface();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_gehihi_android_avatar_AvatarNativeBridge_nativeDestroyRenderer(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) {
    if handle == 0 {
        return;
    }
    let ptr = handle as *mut MobileAvatarRenderer;
    // Safety: caller guarantees `handle` came from `nativeCreateRenderer` and is destroyed once.
    unsafe {
        drop(Box::from_raw(ptr));
    }
}
