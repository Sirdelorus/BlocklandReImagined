//! Native window and GPU ownership. Nothing creates a window until `run` is
//! explicitly called by the executable. Mapping tests never start an event loop.
use anyhow::{Context, Result, bail};
use bri_console::Clamp;
use bri_ui::api::{DisplayModes, RequestId, UiUpdate};
use bri_ui::binds::Platform;
use bri_ui::gpu::UiRenderer;
use bri_ui::input::{InputEvent, Key, Modifiers, MouseButton};
use bri_ui::ui::Ui;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, Ime, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

pub struct PlatformConfig {
    pub title: String,
    pub size: (u32, u32),
    pub fullscreen: bool,
    pub vsync: bool,
    /// Frame-rate cap while focused (`$pref::Video::MaxFps`), None for none.
    pub max_fps: Option<u32>,
    pub app: Box<dyn PlatformApp>,
    /// The GPU, opening since before the content loaded ([`EarlyGpu::start`]).
    pub early_gpu: Option<EarlyGpu>,
}

type Opened = (
    wgpu::Instance,
    wgpu::Adapter,
    wgpu::Device,
    wgpu::Queue,
    UiRenderer,
    ShaderCompiler,
);

/// A failure of the native event loop, with how long the loop ran before
/// failing. That separates a startup failure (the window never got going; on
/// Linux the X11 fallback may retry another backend) from a mid-session loss
/// of the display connection, where re-executing the game would only discard
/// the running session.
#[derive(Debug)]
pub struct LoopFailure {
    pub source: anyhow::Error,
    /// How long the event loop ran before failing.
    pub ran_for: Duration,
}

impl LoopFailure {
    /// The window never got going; retrying another backend is reasonable.
    pub fn is_startup_failure(&self) -> bool {
        self.ran_for <= STARTUP_FAILURE_LIMIT
    }
}

/// A failure this soon after entering the event loop still counts as startup:
/// by then the window has been up and presenting, so a later failure means
/// the game was running.
const STARTUP_FAILURE_LIMIT: Duration = Duration::from_secs(5);

impl std::fmt::Display for LoopFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use winit::error::EventLoopError;
        let lost = self.source.chain().any(|cause| {
            matches!(
                cause.downcast_ref::<EventLoopError>(),
                Some(EventLoopError::ExitFailure(_))
            )
        });
        if self.is_startup_failure() {
            write!(f, "the native event loop failed at startup")?;
        } else if lost {
            // The player sees this in the failure dialog; name what happened.
            write!(
                f,
                "the connection to the display server was lost after {:.0}s",
                self.ran_for.as_secs_f32()
            )?;
        } else {
            write!(
                f,
                "the native event loop ended after {:.0}s",
                self.ran_for.as_secs_f32()
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for LoopFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.source.as_ref())
    }
}

/// The GPU opened on a worker thread while the game loads its content, so
/// the two waits overlap instead of adding up. It picks the adapter before
/// the window exists; [`Graphics::new`] checks that adapter can present to
/// the window and otherwise opens the GPU the usual way ([`open_gpu`]).
pub struct EarlyGpu(std::thread::JoinHandle<Result<Opened>>);

impl EarlyGpu {
    /// Open the first backend `open_gpu` would try. Not on macOS, where the
    /// window system wants its GPU objects made on the main thread.
    pub fn start() -> Option<Self> {
        if cfg!(target_os = "macos") {
            return None;
        }
        let (backends, software) = *backend_order().first()?;
        let thread = std::thread::Builder::new()
            .name("open GPU".into())
            .spawn(move || -> Result<Opened> {
                let descriptor = || {
                    let mut descriptor =
                        wgpu::InstanceDescriptor::new_without_display_handle_from_env();
                    descriptor.backends = backends;
                    descriptor
                };
                let gpu = open_device(&descriptor, None, software)?;
                let renderer = UiRenderer::new(&gpu.device, &gpu.queue);
                Ok((
                    gpu.instance,
                    gpu.adapter,
                    gpu.device,
                    gpu.queue,
                    renderer,
                    gpu.compiler,
                ))
            })
            .ok()?;
        Some(Self(thread))
    }
    /// The early GPU with a surface for `window`, or None to open it anew.
    fn finish(self, window: &Arc<Window>) -> Option<(Opened, wgpu::Surface<'static>)> {
        let opened = match self.0.join() {
            Ok(Ok(opened)) => opened,
            // The usual path tries it again and reports why it fails.
            Ok(Err(_)) | Err(_) => return None,
        };
        let surface = opened.0.create_surface(window.clone()).ok()?;
        if !opened.1.is_surface_supported(&surface) {
            bri_console::echo(format!(
                "{} cannot draw to this window; choosing another GPU.",
                opened.1.get_info().name
            ));
            return None;
        }
        log_adapter(&opened.1, &[], opened.5);
        Some((opened, surface))
    }
}

/// Backends to try in order, and whether each is the software fallback.
fn backend_order() -> Vec<(wgpu::Backends, bool)> {
    match wgpu::Backends::from_env() {
        Some(backends) => vec![(backends, false), (backends, true)],
        // Only backends this build has for this platform, so Linux starts
        // with Vulkan instead of a failed attempt at DX12 and Metal.
        None => {
            let built = wgpu::Instance::enabled_backend_features();
            vec![
                (
                    wgpu::Backends::PRIMARY & !wgpu::Backends::VULKAN & built,
                    false,
                ),
                (wgpu::Backends::VULKAN & built, false),
                (wgpu::Backends::PRIMARY & built, true),
            ]
        }
    }
    .into_iter()
    .filter(|(backends, _)| !backends.is_empty())
    .collect()
}

/// What a player can do when no GPU backend opens, shown ahead of the
/// per-backend details.
#[cfg(target_os = "linux")]
const NO_GPU_HELP: &str = "No working Vulkan driver was found. Install the Vulkan driver for your graphics card (Mesa's Vulkan drivers for AMD and Intel, or NVIDIA's own driver), then start the game again";
#[cfg(windows)]
const NO_GPU_HELP: &str =
    "The graphics driver could not start. Update your graphics driver, then start the game again";
#[cfg(not(any(target_os = "linux", windows)))]
const NO_GPU_HELP: &str = "The graphics driver could not start";

fn request_device(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'static>>,
    software: bool,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: software,
        compatible_surface: surface,
        ..Default::default()
    }))
    .context("no compatible adapter")?;
    // Timestamps, where the GPU has them, time Add-On code's layers. FSR 3.1
    // also needs read-write 32-bit float storage textures (SPD mips, frame
    // info), which wgpu's static WebGPU-guaranteed format table does not grant
    // combined read-write storage for — only R32Float gets it there — so ask
    // the device to validate formats against the driver's real capabilities,
    // 16-bit norm texture support for its Lanczos LUT (R16Snorm; core on every
    // conformant Vulkan driver), and CLEAR_TEXTURE: the crate clears its SPD
    // mips with CommandEncoder::clear_texture every frame, which wgpu gates
    // behind that feature (Vulkan grants it unconditionally).
    let required_features = bri_client_sandbox::gpu::timing_features(&adapter)
        | adapter.features() & wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
        | adapter.features() & wgpu::Features::TEXTURE_FORMAT_16BIT_NORM
        | adapter.features() & wgpu::Features::CLEAR_TEXTURE;
    // FSR 3.1's luma pyramid pass binds eight storage textures in one compute
    // bind group, but wgpu's default limit is four; request whatever this
    // adapter supports (never more than that) so the passes can be built on any
    // GPU and weak ones still create the device.
    let required_limits = wgpu::Limits {
        max_storage_textures_per_shader_stage: adapter.limits().max_storage_textures_per_shader_stage,
        ..Default::default()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features,
        required_limits,
        ..Default::default()
    }))
    .context("creating the GPU device")?;
    Ok((adapter, device, queue))
}

/// A GPU opened on one instance, with the surface made from that instance.
struct OpenedDevice {
    instance: wgpu::Instance,
    surface: Option<wgpu::Surface<'static>>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    compiler: ShaderCompiler,
}

/// Makes the surface for a freshly created instance.
type SurfaceMaker<'a> = &'a dyn Fn(&wgpu::Instance) -> Result<wgpu::Surface<'static>>;

/// Open a device on a new instance from `descriptor`. On DirectX 12 a tiny
/// pipeline is built first with the compiler wgpu chose. DXC without
/// Microsoft's dxil.dll cannot sign DXIL
/// with the validator's proprietary hash, and a D3D12 runtime that does not
/// accept the unsigned form refuses every pipeline: a black screen. When the
/// test pipeline is refused, the GPU is opened again with FXC, whose
/// bytecode every D3D12 runtime accepts. No Windows version table: the
/// runtime itself answers.
fn open_device(
    descriptor: &dyn Fn() -> wgpu::InstanceDescriptor,
    surface: Option<SurfaceMaker<'_>>,
    software: bool,
) -> Result<OpenedDevice> {
    let open = |compiler: Option<wgpu::Dx12Compiler>| -> Result<_> {
        let mut descriptor = descriptor();
        if let Some(compiler) = compiler {
            descriptor.backend_options.dx12.shader_compiler = compiler;
        }
        let chosen = descriptor.backend_options.dx12.shader_compiler.clone();
        let instance = wgpu::Instance::new(descriptor);
        let surface = surface.map(|make| make(&instance)).transpose()?;
        let (adapter, device, queue) = request_device(&instance, surface.as_ref(), software)?;
        Ok((
            chosen,
            OpenedDevice {
                instance,
                surface,
                adapter,
                device,
                queue,
                compiler: ShaderCompiler::NotDx12,
            },
        ))
    };
    let (chosen, mut gpu) = open(None)?;
    gpu.compiler = match dx12_compiler_check(gpu.adapter.get_info().backend, &chosen) {
        Dx12CompilerCheck::NotDx12 => {
            probe_pipeline(&gpu.device, &gpu.queue).map_err(anyhow::Error::msg)?;
            ShaderCompiler::NotDx12
        }
        Dx12CompilerCheck::Fxc => {
            probe_pipeline(&gpu.device, &gpu.queue).map_err(anyhow::Error::msg)?;
            ShaderCompiler::FxcRequested
        }
        Dx12CompilerCheck::ProbeDxc => match probe_pipeline(&gpu.device, &gpu.queue) {
            Ok(()) => match chosen {
                wgpu::Dx12Compiler::Auto => ShaderCompiler::AutoAccepted,
                _ => ShaderCompiler::DxcAccepted,
            },
            Err(reason) => {
                bri_console::warn(format!(
                    "DirectX 12 pixel probe failed ({reason}); reopening the GPU with FXC."
                ));
                // Release the first device (and its surface) before the second.
                drop(gpu);
                let (_, mut gpu) = open(Some(wgpu::Dx12Compiler::Fxc))?;
                probe_pipeline(&gpu.device, &gpu.queue).map_err(anyhow::Error::msg)?;
                gpu.compiler = ShaderCompiler::FxcFallback;
                bri_console::echo("GPU pixel probe passed after reopening with FXC");
                return Ok(gpu);
            }
        },
    };
    bri_console::echo("GPU pixel probe passed (textured draw, depth and readback)");
    Ok(gpu)
}

/// Whether a device's shader compiler needs checking against its runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dx12CompilerCheck {
    /// Not DirectX 12: no DXIL, nothing to check.
    NotDx12,
    /// FXC was asked for (`WGPU_DX12_COMPILER=fxc`); its bytecode needs no
    /// DXIL signature.
    Fxc,
    /// wgpu may compile with DXC: build a test pipeline before trusting it.
    ProbeDxc,
}

fn dx12_compiler_check(backend: wgpu::Backend, compiler: &wgpu::Dx12Compiler) -> Dx12CompilerCheck {
    match (backend, compiler) {
        (wgpu::Backend::Dx12, wgpu::Dx12Compiler::Fxc) => Dx12CompilerCheck::Fxc,
        (wgpu::Backend::Dx12, _) => Dx12CompilerCheck::ProbeDxc,
        _ => Dx12CompilerCheck::NotDx12,
    }
}

/// What the opened device compiles its shaders with, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShaderCompiler {
    NotDx12,
    FxcRequested,
    /// Auto selection can fall back internally; DLL presence proves no choice.
    AutoAccepted,
    DxcAccepted,
    /// The first pixel probe failed; the reopened FXC device passed.
    FxcFallback,
}

/// Submit a textured draw with depth testing and validate its readback.
fn probe_pipeline(device: &wgpu::Device, queue: &wgpu::Queue) -> std::result::Result<(), String> {
    bri_render::device_probe::check(device, queue).map_err(|error| format!("{error:#}"))
}

fn log_adapter(adapter: &wgpu::Adapter, failures: &[String], compiler: ShaderCompiler) {
    let info = adapter.get_info();
    let limits = adapter.limits();
    bri_console::echo(format!(
        "GPU capabilities: max texture {}, max buffer {}, max storage binding {}, downlevel {:?}",
        limits.max_texture_dimension_2d,
        limits.max_buffer_size,
        limits.max_storage_buffer_binding_size,
        adapter.get_downlevel_capabilities().flags,
    ));
    bri_console::echo(format!(
        "GPU: {} ({:?}, {:?}, driver {} {})",
        info.name, info.backend, info.device_type, info.driver, info.driver_info
    ));
    if let Some(line) = dx12_shader_compiler(compiler) {
        bri_console::echo(line);
    }
    if !failures.is_empty() {
        bri_console::warn(format!(
            "Fell back to {:?} after: {}",
            info.backend,
            failures.join("; ")
        ));
    }
}

/// Log the requested, verified compiler policy. wgpu's Auto may choose
/// static DXC, dynamic DXC or FXC internally; a nearby DLL does not prove
/// which one it used.
fn dx12_shader_compiler(compiler: ShaderCompiler) -> Option<&'static str> {
    Some(match compiler {
        ShaderCompiler::NotDx12 => return None,
        ShaderCompiler::FxcRequested => "Shader compiler: FXC (WGPU_DX12_COMPILER asked for it)",
        ShaderCompiler::FxcFallback => {
            "Shader compiler: FXC (initial pixel probe failed; FXC pixel probe passed)"
        }
        ShaderCompiler::AutoAccepted => {
            "Shader compiler: wgpu Auto (DXC or FXC selected internally; pixel probe passed)"
        }
        ShaderCompiler::DxcAccepted => "Shader compiler: explicit DXC (pixel probe passed)",
    })
}

#[derive(Debug)]
pub enum PlatformCommand {
    Quit,
    ApplyDisplay {
        request: RequestId,
        resolution: (u32, u32),
        fullscreen: bool,
        vsync: bool,
    },
    ToggleFullscreen,
    /// Cap the focused frame rate, or stop capping it.
    FrameLimit(Option<u32>),
    /// Save the next presented frame as PNG. `hud` includes the interface.
    Screenshot {
        path: std::path::PathBuf,
        hud: bool,
    },
}

/// The bridge owns simulation/content/settings and consumes UiActions in
/// `pump`. The platform calls `Ui::update` itself; `tick` must not do so again.
/// GPU references are borrowed, and must not be retained across `gpu_stopped`.
pub trait PlatformApp {
    fn ui(&self) -> &Ui;
    fn ui_mut(&mut self) -> &mut Ui;
    fn tick(&mut self, _elapsed: Duration) -> Result<()> {
        Ok(())
    }
    fn pump(&mut self) -> Result<Vec<PlatformCommand>>;
    fn gpu_ready(
        &mut self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        _format: wgpu::TextureFormat,
    ) -> Result<()> {
        Ok(())
    }
    fn gpu_stopped(&mut self) {}
    /// The window's close button (or Alt+F4). Return false to keep running,
    /// for example while the player is asked about unsaved changes.
    fn close_requested(&mut self) -> bool {
        true
    }
    /// The window gained or lost keyboard focus.
    fn focus_changed(&mut self, _focused: bool) {}
    /// The device was lost (driver reset, TDR); `gpu_stopped` follows.
    fn gpu_lost(&mut self) {}
    /// Return true after clearing/rendering a scene; false asks the platform to
    /// clear to its neutral background before compositing UI.
    fn render_scene(&mut self, _frame: &mut RenderContext<'_>) -> Result<bool> {
        Ok(false)
    }
    /// Whether to time frames (the performance overlay is showing). While
    /// false, no GPU timestamps are written and `frame_timed` is not called.
    fn wants_frame_timing(&self) -> bool {
        false
    }
    /// A presented frame's timing.
    fn frame_timed(&mut self, _timing: crate::perf::FrameTiming) {}
    /// Where the last frame's time went on the main thread
    /// (`crate::frame_trace`), every frame, before the next `tick`.
    fn frame_finished(&mut self, _record: crate::frame_trace::FrameRecord) {}
}

pub struct RenderContext<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub target: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub size: (u32, u32),
    /// Allows the bridge to register original avatar/brick preview textures.
    pub ui_renderer: &'a mut UiRenderer,
}

struct Graphics {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    present_modes: Vec<wgpu::PresentMode>,
    renderer: UiRenderer,
    reconfigure: bool,
    /// Created the first time frames are timed; None inside when the GPU
    /// has no timestamps.
    frame_timer: Option<Option<crate::perf::GpuFrameTimer>>,
    device_lost: Arc<Mutex<Option<String>>>,
    /// Kept to rebuild the GPU after a device loss without an event loop.
    display: winit::event_loop::OwnedDisplayHandle,
}

/// Open an offscreen device with the game's backend order and compiler probe.
/// No native window or surface is created.
pub fn offscreen_gpu() -> Result<bri_ui::gpu::Headless> {
    let mut failures = Vec::new();
    for (backends, software) in backend_order() {
        let descriptor = || {
            let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
            descriptor.backends = backends;
            descriptor
        };
        match open_device(&descriptor, None, software) {
            Ok(gpu) => {
                log_adapter(&gpu.adapter, &failures, gpu.compiler);
                return Ok(bri_ui::gpu::Headless {
                    adapter_info: gpu.adapter.get_info(),
                    device: gpu.device,
                    queue: gpu.queue,
                });
            }
            Err(error) => failures.push(format!(
                "{backends:?}{}: {error:#}",
                if software { " (software)" } else { "" }
            )),
        }
    }
    Err(anyhow::anyhow!("No usable GPU backend: {}", failures.join("; ")).context(NO_GPU_HELP))
}

/// Open the discrete GPU on the first backend that works. A broken or missing
/// driver for one API (a common DX12 or Vulkan failure on older machines)
/// falls through to the next instead of ending the game; software rendering
/// (WARP) is the last resort so a player still reaches the menus and can
/// report the problem. `WGPU_BACKEND=dx12|vulkan|...` forces one backend.
fn open_gpu(
    window: &Arc<Window>,
    display: winit::event_loop::OwnedDisplayHandle,
) -> Result<(
    wgpu::Instance,
    wgpu::Surface<'static>,
    wgpu::Adapter,
    wgpu::Device,
    wgpu::Queue,
)> {
    let mut failures = Vec::new();
    for (backends, software) in backend_order() {
        let descriptor = || {
            let mut descriptor =
                wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display.clone()));
            descriptor.backends = backends;
            descriptor
        };
        let surface = |instance: &wgpu::Instance| {
            instance
                .create_surface(window.clone())
                .context("creating the render surface")
        };
        match open_device(&descriptor, Some(&surface), software) {
            Ok(OpenedDevice {
                instance,
                surface: Some(surface),
                adapter,
                device,
                queue,
                compiler,
            }) => {
                log_adapter(&adapter, &failures, compiler);
                return Ok((instance, surface, adapter, device, queue));
            }
            // open_device always makes a surface when given a maker.
            Ok(OpenedDevice { surface: None, .. }) => {
                failures.push(format!("{backends:?}: no render surface"))
            }
            Err(error) => failures.push(format!(
                "{backends:?}{}: {error:#}",
                if software { " (software)" } else { "" }
            )),
        }
    }
    Err(anyhow::anyhow!("No usable GPU backend: {}", failures.join("; ")).context(NO_GPU_HELP))
}
fn present_mode(vsync: bool, modes: &[wgpu::PresentMode]) -> Result<wgpu::PresentMode> {
    if vsync {
        return Ok(wgpu::PresentMode::Fifo);
    }
    [wgpu::PresentMode::Immediate, wgpu::PresentMode::Mailbox]
        .into_iter()
        .find(|m| modes.contains(m))
        .context("The display backend does not support an unsynchronized/low-latency present mode")
}

fn surface_format(formats: &[wgpu::TextureFormat]) -> Result<wgpu::TextureFormat> {
    // This renderer produces SDR display-space output. Do not select an HDR
    // float/10-bit surface merely because it precedes a compatible 8-bit one.
    [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ]
    .into_iter()
    .find(|format| formats.contains(format))
    .context("surface exposes no supported SDR RGBA8/BGRA8 format")
}

impl Graphics {
    fn new(
        window: Arc<Window>,
        vsync: bool,
        display: winit::event_loop::OwnedDisplayHandle,
        early: Option<EarlyGpu>,
    ) -> Result<Self> {
        let ((instance, adapter, device, queue, renderer, _), surface) =
            match early.and_then(|early| early.finish(&window)) {
                Some(opened) => opened,
                None => {
                    let (instance, surface, adapter, device, queue) =
                        open_gpu(&window, display.clone())?;
                    let renderer = UiRenderer::new(&device, &queue);
                    // open_gpu already logged the compiler; the slot goes unread.
                    let logged = ShaderCompiler::NotDx12;
                    (
                        (instance, adapter, device, queue, renderer, logged),
                        surface,
                    )
                }
            };
        let caps = surface.get_capabilities(&adapter);
        // UiRenderer samples authored art as unorm; a non-sRGB swapchain matches
        // the existing offscreen reference output without a second gamma curve.
        let format = surface_format(&caps.formats)?;
        let device_lost = Arc::new(Mutex::new(None));
        let lost_callback = device_lost.clone();
        device.set_device_lost_callback(move |reason, message| {
            if let Ok(mut error) = lost_callback.lock() {
                *error = Some(format!("{reason:?}: {message}"));
            }
        });
        let size = window.inner_size();
        // Screenshots copy the swapchain image when the backend allows it.
        let usage = if caps.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        };
        let config = wgpu::SurfaceConfiguration {
            usage,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.width.max(1),
            height: size.height.max(1),
            // A saved preference can outlive the GPU/monitor it was applied on.
            // Interactive changes still reject unsupported modes explicitly.
            present_mode: present_mode(vsync, &caps.present_modes).unwrap_or_else(|error| {
                bri_console::warn(format!(
                    "Saved display mode unavailable: {error}; starting with VSync."
                ));
                wgpu::PresentMode::Fifo
            }),
            desired_maximum_frame_latency: 2,
            alpha_mode: if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
                wgpu::CompositeAlphaMode::Opaque
            } else {
                caps.alpha_modes
                    .first()
                    .copied()
                    .unwrap_or(wgpu::CompositeAlphaMode::Auto)
            },
            // GUI and world output are authored display-space bytes. A surface
            // that exposes only sRGB still needs a compatible unorm view;
            // rendering directly to its sRGB view would encode those twice.
            view_formats: if format.is_srgb() {
                vec![format.remove_srgb_suffix()]
            } else {
                vec![]
            },
        };
        if size.width > 0 && size.height > 0 {
            surface.configure(&device, &config);
        }
        Ok(Self {
            instance,
            surface,
            device,
            queue,
            config,
            present_modes: caps.present_modes,
            renderer,
            reconfigure: false,
            frame_timer: None,
            device_lost,
            display,
        })
    }
    fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.config.width = size.width;
        self.config.height = size.height;
        let _span = crate::frame_trace::span("display reconfigure");
        self.surface.configure(&self.device, &self.config);
        self.reconfigure = false;
    }
}

struct DisplayChange {
    /// None when the platform changed the mode itself (Alt+Enter).
    request: Option<RequestId>,
    expected: PhysicalSize<u32>,
    deadline: Instant,
    old_size: PhysicalSize<u32>,
    old_fullscreen: bool,
    old_vsync: bool,
}

fn set_mode(window: &Window, fullscreen: bool, size: PhysicalSize<u32>) {
    if fullscreen {
        window.set_fullscreen(Some(Fullscreen::Borderless(window.current_monitor())));
    } else {
        window.set_fullscreen(None);
        // A maximized window ignores size requests.
        window.set_maximized(false);
        let _ = window.request_inner_size(size);
        // A game launched fullscreen has no earlier window spot to return
        // to; keep the whole window on its monitor.
        if let Some(m) = window.current_monitor()
            && let Ok(pos) = window.outer_position()
        {
            let (mp, ms, os) = (m.position(), m.size(), window.outer_size());
            let inside = pos.x >= mp.x
                && pos.y >= mp.y
                && pos.x + os.width as i32 <= mp.x + ms.width as i32
                && pos.y + os.height as i32 <= mp.y + ms.height as i32;
            if !inside {
                window.set_outer_position(PhysicalPosition::new(
                    mp.x + (ms.width as i32 - os.width as i32).max(0) / 2,
                    mp.y + (ms.height as i32 - os.height as i32).max(0) / 2,
                ));
            }
        }
    }
}

/// Window frame and caption around the client area, as v20 subtracted them
/// from the desktop (`getWindowFrameSize`, `getWindowCaptionHeight`).
fn decorations(window: &Window) -> (u32, u32) {
    let outer = window.outer_size();
    let inner = window.inner_size();
    if window.fullscreen().is_none()
        && !window.is_maximized()
        && outer.width > inner.width
        && outer.height > inner.height
    {
        (outer.width - inner.width, outer.height - inner.height)
    } else {
        let s = window.scale_factor();
        ((16.0 * s).round() as u32, (39.0 * s).round() as u32)
    }
}

fn display_modes(window: &Window) -> Option<DisplayModes> {
    let monitor = window.current_monitor()?;
    let native = monitor.size();
    let deco = decorations(window);
    let desk = (
        native.width.saturating_sub(deco.0),
        native.height.saturating_sub(deco.1),
    );
    let modes = monitor
        .video_modes()
        .map(|m| (m.size().width, m.size().height));
    Some(DisplayModes {
        native: (native.width, native.height),
        windowed: windowed_sizes(modes, desk),
    })
}

/// Reported and common window sizes strictly inside the desktop minus the
/// window frame, at least 640 x 480.
pub fn windowed_sizes(
    modes: impl IntoIterator<Item = (u32, u32)>,
    desk: (u32, u32),
) -> Vec<(u32, u32)> {
    let mut list: Vec<_> = modes
        .into_iter()
        .chain(
            bri_ui::screens::options::COMMON_WINDOWED_SIZES
                .iter()
                .copied(),
        )
        .filter(|&(w, h)| w >= 640 && h >= 480 && w < desk.0 && h < desk.1)
        .collect();
    list.sort_unstable();
    list.dedup();
    list
}

/// Whether a window size fits inside some listed windowed size.
fn fits(windowed: &[(u32, u32)], (w, h): (u32, u32)) -> bool {
    windowed.is_empty() || windowed.iter().any(|&(mw, mh)| w <= mw && h <= mh)
}

struct Runner {
    config: PlatformConfig,
    /// Recent GPU device losses, to stop retrying a GPU that keeps failing.
    gpu_losses: Vec<Instant>,
    /// `BRI_RECORD_INPUT=<file>`: every input and tick, for replay tests.
    recorder: Option<crate::playback::Recorder>,
    gamepads: crate::gamepad::Gamepads,
    window: Option<Arc<Window>>,
    graphics: Option<Graphics>,
    focused: bool,
    occluded: bool,
    grabbed: bool,
    regrab: bool,
    /// Re-assert the cursor clip without moving the cursor (once a second
    /// while playing).
    reclip: bool,
    next_regrab: Instant,
    grab_retry: GrabRetry,
    /// Raw mouse motion since it was last handed to the interface: it goes
    /// once per frame, or before any other input so order holds.
    mouse_delta: Option<(f64, f64)>,
    focus_click: FocusClick,
    ime_allowed: bool,
    composing: bool,
    mods: Modifiers,
    cursor: PhysicalPosition<f64>,
    wheel_pixels: f64,
    last_tick: Instant,
    next_tick: Instant,
    /// When the next capped frame is due (unused without a cap).
    next_frame: Instant,
    display: Option<DisplayChange>,
    modes: Option<DisplayModes>,
    /// Last client size while windowed and not maximized.
    windowed: PhysicalSize<u32>,
    error: Option<anyhow::Error>,
    screenshot: Option<(Shot, bool)>,
    screenshots: Screenshots,
    /// Main-thread work since the last presented frame (update and pump).
    frame_cpu: Duration,
    last_present: Option<Instant>,
    /// The frame now running was paced by the background timer at some
    /// point: the window was unfocused or hidden when it began or since.
    frame_background: bool,
    /// When the event loop went to sleep, for the frame trace's "idle".
    idle_from: Option<Instant>,
    /// When the last event handler returned, for the frame trace's "event
    /// loop": time Windows and winit spend between the game's handlers.
    left_handler: Option<Instant>,
}

/// Launch only from an explicitly requested interactive execution path. This
/// function blocks until the native window closes; headless clients need not use it.
pub fn run(config: PlatformConfig) -> Result<()> {
    if config.size.0 < 640 || config.size.1 < 480 {
        bail!("Native client requires at least 640 x 480 pixels");
    }
    let now = Instant::now();
    let windowed = PhysicalSize::new(config.size.0, config.size.1);
    let mut runner = Runner {
        gpu_losses: Vec::new(),
        gamepads: crate::gamepad::Gamepads::new(),
        recorder: std::env::var_os("BRI_RECORD_INPUT").and_then(|path| {
            crate::playback::Recorder::create(std::path::Path::new(&path))
                .map_err(|error| bri_console::warn(format!("{error:#}")))
                .ok()
        }),
        config,
        window: None,
        graphics: None,
        focused: false,
        occluded: false,
        grabbed: false,
        regrab: false,
        reclip: false,
        next_regrab: now,
        grab_retry: GrabRetry::default(),
        mouse_delta: None,
        focus_click: FocusClick::default(),
        ime_allowed: false,
        composing: false,
        mods: Modifiers::NONE,
        cursor: PhysicalPosition::new(0.0, 0.0),
        wheel_pixels: 0.0,
        last_tick: now,
        next_tick: now,
        next_frame: now,
        display: None,
        modes: None,
        windowed,
        error: None,
        screenshot: None,
        screenshots: Screenshots::default(),
        frame_cpu: Duration::ZERO,
        last_present: None,
        frame_background: true,
        idle_from: None,
        left_handler: None,
    };
    crate::winit_log::install();
    // How long the loop ran before failing decides whether a failure is
    // startup (retry another backend) or mid-session (the game was running).
    let started = Instant::now();
    let event_loop = EventLoop::new().context("creating the native event loop")?;
    if let Err(error) = event_loop
        .run_app(&mut runner)
        .context("running the native event loop")
    {
        return Err(LoopFailure {
            source: error,
            ran_for: started.elapsed(),
        }
        .into());
    }
    if let Some(e) = runner.error {
        return Err(LoopFailure {
            source: e,
            ran_for: started.elapsed(),
        }
        .into());
    }
    Ok(())
}

impl Runner {
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        self.error = Some(error);
        event_loop.exit();
    }
    fn input(&mut self, event: InputEvent) {
        self.flush_mouse();
        self.deliver(event);
    }
    fn deliver(&mut self, event: InputEvent) {
        let _span = crate::frame_trace::span("input");
        if let Some(recorder) = &mut self.recorder {
            recorder.event(event);
        }
        self.config.app.ui_mut().handle_input(event);
    }
    /// Hand the raw mouse motion gathered since the last call to the
    /// interface as one delta.
    fn flush_mouse(&mut self) {
        if let Some((dx, dy)) = self.mouse_delta.take() {
            self.deliver(InputEvent::MouseDelta {
                dx: dx as f32,
                dy: dy as f32,
            });
        }
    }
    /// A handler starts: what passed since the last one returned was spent
    /// in the event loop, not in the game.
    fn enter_handler(&mut self) {
        if let Some(from) = self.left_handler.take() {
            crate::frame_trace::add("event loop", from.elapsed());
        }
    }
    fn leave_handler(&mut self) {
        self.left_handler = Some(Instant::now());
    }
    fn focused_text(&self) -> bool {
        self.config.app.ui().takes_text()
    }
    /// Clipboard shortcuts for the entry lines. Ctrl/Cmd+V pastes into
    /// whatever text box has focus, as v20's engine did in every field; we
    /// read the OS text and type it in through the ordinary character path,
    /// so no Enter can slip through and the field's length cap still applies.
    /// Ctrl/Cmd+C copies that line's selection (Shift+arrows or a mouse drag)
    /// when there is one, else the whole focused line (or the console's log
    /// when its entry is empty). Ctrl/Cmd+X cuts: it copies exactly what
    /// Ctrl/Cmd+C would and removes that text from the focused line.
    fn clipboard(&mut self, key: Key, mods: Modifiers) -> bool {
        let top = self.config.app.ui().top_id();
        if !(mods.ctrl || mods.cmd) || mods.alt {
            return false;
        }
        match key {
            Key::Letter('v') if self.focused_text() => {
                match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                    Ok(text) => {
                        for ch in pasted_entry_chars(&text) {
                            // The ordinary input path also records the actual pasted
                            // characters for deterministic input replays.
                            self.input(InputEvent::Char(ch));
                        }
                    }
                    Err(error) => bri_console::warn(format!("Could not paste: {error}")),
                }
                true
            }
            Key::Letter('c') => match self.copy_text(top) {
                Some(text) => {
                    if let Err(error) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text))
                    {
                        bri_console::warn(format!("Could not copy: {error}"));
                    }
                    true
                }
                None => false,
            },
            Key::Letter('x') if self.focused_text() => {
                // Cut takes only the focused field's own text, never the
                // console log that Ctrl+C falls back to.
                let text = {
                    let ui = self.config.app.ui();
                    ui.focused_edit_selection()
                        .or_else(|| ui.focused_edit_text())
                };
                let Some(text) = text else {
                    return false;
                };
                if !text.is_empty() {
                    cut_into_clipboard(
                        text,
                        |text| arboard::Clipboard::new().and_then(|mut c| c.set_text(text)),
                        || {
                            self.config.app.ui_mut().cut_focused_edit();
                        },
                    );
                }
                true
            }
            _ => false,
        }
    }
    /// What Ctrl/Cmd+C copies (and Ctrl/Cmd+X copies before removing it):
    /// the focused line's selection (Shift+arrows or a mouse drag) when there
    /// is one, else the console's entry line (or its log when the entry is
    /// empty), else the focused entry line of any screen, as in v20.
    fn copy_text(&self, top: bri_ui::screens::ScreenId) -> Option<String> {
        if let Some(selection) = self.config.app.ui().focused_edit_selection() {
            return Some(selection);
        }
        if top == bri_ui::screens::ScreenId::Console {
            return self.config.app.ui().console_copy_text();
        }
        if !self.focused_text() {
            return None;
        }
        self.config.app.ui().focused_edit_text()
    }
    fn sync_cursor(&mut self) -> Result<()> {
        let _span = crate::frame_trace::span("cursor");
        let Some(window) = &self.window else {
            return Ok(());
        };
        let size = window.inner_size();
        let minimized =
            window.is_minimized().unwrap_or(false) || size.width == 0 || size.height == 0;
        let grab = self.focused && !minimized && !self.config.app.ui().cursor_visible();
        let now = Instant::now();
        if grab && (!self.grabbed || self.regrab) && self.grab_retry.ready(now) {
            // Windows locks the cursor wherever it sits, which after Alt+Tab
            // or a taskbar restore is outside the client area, and the OS
            // drops the clip on activation changes. Like v20's
            // setMouseClipping on WM_ACTIVATE, park it inside and re-clip.
            let _ =
                window.set_cursor_position(PhysicalPosition::new(size.width / 2, size.height / 2));
            match window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
            {
                Ok(()) => {
                    self.grabbed = true;
                    self.grab_retry.succeeded();
                }
                // X11 refuses a pointer grab while another client holds one
                // (the window manager mapping or focusing the window, a
                // launcher) or before the window is viewable. Play on with
                // a free cursor and try again shortly.
                Err(e) => {
                    self.grabbed = false;
                    if self.grab_retry.failed(now) {
                        bri_console::warn(format!(
                            "Could not capture the gameplay cursor, retrying: {e}"
                        ));
                    }
                }
            }
        } else if grab && self.grabbed && self.reclip {
            // Re-clipping alone restores a clip Windows dropped: winit calls
            // ClipCursor only when the clip differs, and the clip pulls the
            // cursor inside it. Moving the cursor as well, every second, was
            // a system-wide input call for nothing. A refused clip grabs
            // afresh, through the retry above.
            if window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
                .is_err()
            {
                self.grabbed = false;
            }
        } else if !grab && self.grabbed {
            if let Err(e) = window.set_cursor_grab(CursorGrabMode::None) {
                bri_console::warn(format!("Could not release the gameplay cursor: {e}"));
            }
            self.grabbed = false;
            self.grab_retry.succeeded();
        }
        self.regrab = false;
        self.reclip = false;
        window.set_cursor_visible(!grab);
        let ime = self.focused && self.focused_text();
        if ime != self.ime_allowed {
            window.set_ime_allowed(ime);
            self.ime_allowed = ime;
            if !ime {
                self.composing = false;
            }
        }
        if ime {
            let ui = self.config.app.ui();
            if let Some(screen) = ui.screen(ui.top_id())
                && let Some(n) = screen.view().text_node()
            {
                let r = screen.view().node(n).rect;
                let scale = ui.scale();
                window.set_ime_cursor_area(
                    PhysicalPosition::new(
                        (r.x as f32 * scale) as i32,
                        ((r.y + r.h) as f32 * scale) as i32,
                    ),
                    PhysicalSize::new((r.w as f32 * scale).max(1.0) as u32, 1),
                );
            }
        }
        Ok(())
    }
    fn resize(&mut self, size: PhysicalSize<u32>) {
        if let Some(g) = &mut self.graphics {
            g.resize(size);
        }
        if size.width > 0 && size.height > 0 {
            let scale = self.config.app.ui().host_scale();
            self.config
                .app
                .ui_mut()
                .resize((size.width, size.height), scale);
        }
    }
    fn reject_display(&mut self, request: RequestId, reason: String) {
        self.config.app.ui_mut().apply(UiUpdate::ActionResult {
            id: request,
            result: Err(reason),
        });
    }
    fn start_display(
        &mut self,
        request: RequestId,
        resolution: (u32, u32),
        fullscreen: bool,
        vsync: bool,
    ) -> Result<()> {
        if self.display.is_some() {
            bail!("A display change is already pending");
        }
        if resolution.0 < 640 || resolution.1 < 480 {
            bail!("Resolution must be at least 640 x 480");
        }
        let window = self.window.as_ref().context("The window is suspended")?;
        let graphics = self
            .graphics
            .as_mut()
            .context("The GPU surface is suspended")?;
        let limit = graphics.device.limits().max_texture_dimension_2d;
        if resolution.0 > limit || resolution.1 > limit {
            bail!("Requested resolution exceeds the GPU's {limit}-pixel texture limit");
        }
        let mode = present_mode(vsync, &graphics.present_modes)?;
        let target = if fullscreen {
            window
                .current_monitor()
                .context("No current monitor is available")?
                .size()
        } else {
            PhysicalSize::new(resolution.0, resolution.1)
        };
        let old_vsync = self.config.vsync;
        self.config.vsync = vsync;
        graphics.config.present_mode = mode;
        graphics.reconfigure = true;
        self.change_mode(Some(request), fullscreen, target, old_vsync);
        Ok(())
    }
    /// Fullscreen is always borderless on the window's monitor: no display
    /// mode switch, so Alt+Tab and focus changes stay clean. Windowed sizes
    /// are client-area pixels, applied after leaving fullscreen or maximized.
    fn change_mode(
        &mut self,
        request: Option<RequestId>,
        fullscreen: bool,
        target: PhysicalSize<u32>,
        old_vsync: bool,
    ) {
        let Some(window) = &self.window else {
            return;
        };
        self.display = Some(DisplayChange {
            request,
            expected: target,
            deadline: Instant::now() + Duration::from_secs(5),
            old_size: window.inner_size(),
            old_fullscreen: window.fullscreen().is_some(),
            old_vsync,
        });
        set_mode(window, fullscreen, target);
        self.regrab = true;
        self.finish_display();
    }
    fn finish_display(&mut self) {
        let Some(change) = self.display.as_ref() else {
            return;
        };
        let Some(window) = self.window.clone() else {
            return;
        };
        let actual = window.inner_size();
        if actual == change.expected && self.graphics.is_some() {
            let change = self.display.take().unwrap();
            self.config.size = (actual.width, actual.height);
            self.config.fullscreen = window.fullscreen().is_some();
            self.resize(actual);
            let update = match change.request {
                Some(id) => UiUpdate::ActionResult { id, result: Ok(()) },
                None => UiUpdate::DisplayChanged {
                    resolution: self.config.size,
                    fullscreen: self.config.fullscreen,
                },
            };
            self.config.app.ui_mut().apply(update);
        } else if Instant::now() >= change.deadline {
            let change = self.display.take().unwrap();
            self.config.vsync = change.old_vsync;
            set_mode(&window, change.old_fullscreen, change.old_size);
            if let Some(g) = &mut self.graphics
                && let Ok(mode) = present_mode(change.old_vsync, &g.present_modes)
            {
                g.config.present_mode = mode;
                g.reconfigure = true;
            }
            self.resize(window.inner_size());
            if let Some(id) = change.request {
                self.reject_display(
                    id,
                    "The requested resolution was not observed; reverting to the previous display settings.".into(),
                );
            }
        }
    }
    /// Alt+Enter (v20's toggleFullScreen): swap between borderless fullscreen
    /// and the last windowed size, and remember the result as Options does.
    fn toggle_fullscreen(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        if self.display.is_some() {
            return;
        }
        let vsync = self.config.vsync;
        if window.fullscreen().is_some() {
            let size = self.windowed_size();
            self.change_mode(None, false, size, vsync);
        } else if let Some(monitor) = window.current_monitor() {
            self.change_mode(None, true, monitor.size(), vsync);
        }
    }
    /// The size to leave fullscreen at: the last window size if it still fits
    /// on this monitor, else the largest listed size up to 1280 x 720.
    fn windowed_size(&self) -> PhysicalSize<u32> {
        let size = self.windowed;
        match &self.modes {
            Some(m) if !fits(&m.windowed, (size.width, size.height)) => m
                .windowed
                .iter()
                .rev()
                .find(|&&(w, h)| w <= 1280 && h <= 720)
                .or(m.windowed.last())
                .map_or(size, |&(w, h)| PhysicalSize::new(w, h)),
            _ => size,
        }
    }
    /// Tell the UI what this monitor can show; called when the window is
    /// created and whenever it changes monitor or scale.
    fn report_modes(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let Some(modes) = display_modes(window) else {
            return;
        };
        if self.modes.as_ref() != Some(&modes) {
            self.modes = Some(modes.clone());
            self.config
                .app
                .ui_mut()
                .apply(UiUpdate::DisplayModes(modes));
        }
    }
    fn pump(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let _span = crate::frame_trace::span("commands");
        // Acknowledgments may produce persistence actions. Bound re-entrant
        // pumping so a faulty app cannot starve native window events forever.
        for _ in 0..8 {
            let commands = self.config.app.pump()?;
            if commands.is_empty() {
                break;
            }
            for command in commands {
                match command {
                    PlatformCommand::Quit => event_loop.exit(),
                    PlatformCommand::ApplyDisplay {
                        request,
                        resolution,
                        fullscreen,
                        vsync,
                    } => {
                        if let Err(e) = self.start_display(request, resolution, fullscreen, vsync) {
                            self.reject_display(request, e.to_string());
                        }
                    }
                    PlatformCommand::ToggleFullscreen => self.toggle_fullscreen(),
                    PlatformCommand::FrameLimit(fps) => self.config.max_fps = fps,
                    PlatformCommand::Screenshot { path, hud } => {
                        self.screenshot = Some((Shot { path, fit: None }, hud));
                    }
                }
            }
        }
        self.sync_cursor()
    }
    /// A lost GPU device (driver reset or update, TDR, eGPU unplug) rebuilds
    /// the renderer the way a resume does instead of ending the game. Losing
    /// it again and again means the GPU cannot run the game: then it fails.
    fn recover_gpu(&mut self, reason: String) -> Result<()> {
        let now = Instant::now();
        self.gpu_losses
            .retain(|lost| now.duration_since(*lost) < Duration::from_secs(60));
        self.gpu_losses.push(now);
        anyhow::ensure!(
            self.gpu_losses.len() <= 3,
            "The GPU device was lost repeatedly: {reason}"
        );
        bri_console::warn(format!(
            "GPU device lost ({reason}); restarting the renderer."
        ));
        crate::frame_trace::note("GPU device lost");
        let (Some(window), Some(lost)) = (self.window.clone(), self.graphics.take()) else {
            return Ok(());
        };
        let display = lost.display.clone();
        self.config.app.gpu_lost();
        self.config.app.gpu_stopped();
        drop(lost);
        let gpu = Graphics::new(window.clone(), self.config.vsync, display, None)?;
        self.config.app.gpu_ready(
            &gpu.device,
            &gpu.queue,
            gpu.config.format.remove_srgb_suffix(),
        )?;
        self.graphics = Some(gpu);
        self.resize(window.inner_size());
        Ok(())
    }
    fn render(&mut self) -> Result<()> {
        let Some(window) = &self.window else {
            return Ok(());
        };
        let size = window.inner_size();
        if self.occluded || size.width == 0 || size.height == 0 {
            return Ok(());
        }
        let Some(g) = &mut self.graphics else {
            return Ok(());
        };
        if let Some(reason) = g.device_lost.lock().ok().and_then(|mut error| error.take()) {
            return self.recover_gpu(reason);
        }
        // Resized can trail the real size (restore, DPI, fullscreen toggles);
        // never present a swapchain that disagrees with the window.
        if g.reconfigure || (g.config.width, g.config.height) != (size.width, size.height) {
            g.resize(size);
        }
        let timing = self.config.app.wants_frame_timing();
        let acquiring = Instant::now();
        let acquire_span = crate::frame_trace::span("acquire");
        let surface = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                g.reconfigure = true;
                frame
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                g.resize(size);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                g.surface = g
                    .instance
                    .create_surface(window.clone())
                    .context("recreating a lost native surface")?;
                g.resize(size);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                bail!("GPU validation failed while acquiring the native surface")
            }
        };
        drop(acquire_span);
        let acquired = Instant::now();
        let format = g.config.format.remove_srgb_suffix();
        let target = surface.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });
        let mut encoder = g
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bri-client frame"),
            });
        if !timing {
            g.frame_timer = None;
        }
        let timer = if timing {
            let (device, queue) = (&g.device, &g.queue);
            g.frame_timer
                .get_or_insert_with(|| crate::perf::GpuFrameTimer::new(device, queue))
                .as_mut()
        } else {
            None
        };
        if let Some(timer) = timer {
            timer.begin(&mut encoder);
        }
        let draw_span = crate::frame_trace::span("draw");
        let scene = self.config.app.render_scene(&mut RenderContext {
            device: &g.device,
            queue: &g.queue,
            encoder: &mut encoder,
            target: &target,
            format,
            size: (size.width, size.height),
            ui_renderer: &mut g.renderer,
        })?;
        drop(draw_span);
        let interface_span = crate::frame_trace::span("interface draw");
        let screenshot = self.screenshot.take();
        let scene_capture = match &screenshot {
            Some((shot, false)) => Some((
                shot.clone(),
                capture_copy(&g.device, &mut encoder, &surface.texture, g.config.format)?,
            )),
            _ => None,
        };
        let ui = self.config.app.ui();
        g.renderer.render(
            &g.device,
            &g.queue,
            &mut encoder,
            &target,
            format,
            (size.width, size.height),
            ui.scale(),
            &ui.core.pack,
            &ui.draw(),
            (!scene).then_some(wgpu::Color {
                r: 0.12,
                g: 0.12,
                b: 0.15,
                a: 1.0,
            }),
        );
        let hud_capture = match &screenshot {
            Some((shot, true)) => Some((
                shot.clone(),
                capture_copy(&g.device, &mut encoder, &surface.texture, g.config.format)?,
            )),
            _ => None,
        };
        if let Some(Some(timer)) = &mut g.frame_timer {
            timer.end(&mut encoder);
        }
        drop(interface_span);
        let submit_span = crate::frame_trace::span("submit");
        if let Some((shot, capture)) = scene_capture.or(hud_capture) {
            self.screenshots.copied(shot, capture);
        }
        g.queue.submit([encoder.finish()]);
        if self.last_present.is_none() {
            crate::perf::startup::mark("first frame drawn");
        }
        self.screenshots.submitted(&g.queue);
        for text in self.screenshots.poll(&g.device) {
            self.config
                .app
                .ui_mut()
                .apply(bri_ui::api::UiUpdate::BottomPrint {
                    text,
                    seconds: 3.0,
                    hide_bar: false,
                });
        }
        drop(submit_span);
        window.pre_present_notify();
        let presenting = Instant::now();
        let present_span = crate::frame_trace::span("present");
        g.queue.present(surface);
        drop(present_span);
        let now = Instant::now();
        let frame = self
            .last_present
            .replace(now)
            .map(|at| now.duration_since(at));
        let cpu = std::mem::take(&mut self.frame_cpu);
        if timing && let Some(frame) = frame {
            let gpu = match &mut g.frame_timer {
                Some(Some(timer)) => timer.collect(&g.device),
                _ => None,
            };
            self.config.app.frame_timed(crate::perf::FrameTiming {
                frame,
                cpu: cpu + presenting.duration_since(acquired),
                wait: acquired.duration_since(acquiring) + now.duration_since(presenting),
                gpu,
            });
        }
        Ok(())
    }
}

/// A frame copy queued in the frame's own encoder.
pub(crate) struct Capture {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    row: u32,
    bgra: bool,
}
pub(crate) fn capture_copy(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    format: wgpu::TextureFormat,
) -> Result<Capture> {
    anyhow::ensure!(
        texture.usage().contains(wgpu::TextureUsages::COPY_SRC),
        "This display backend cannot read back frames"
    );
    let (width, height) = (texture.width(), texture.height());
    let row = (width * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("screenshot readback"),
        size: u64::from(row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    Ok(Capture {
        buffer,
        width,
        height,
        row,
        bgra: matches!(
            format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ),
    })
}
/// Screenshots in flight. A frame that takes one only queues a copy; the
/// readback is polled on later frames and the image is encoded and written
/// on a worker thread, so taking a screenshot never stalls the game.
///
/// A readback buffer may only be mapped once the encoder copying into it is
/// submitted: a submit using a buffer with a map pending is a wgpu
/// validation error. So a copy waits in `copied` until [`Self::submitted`]
/// says its frame went to the GPU.
#[derive(Default)]
pub(crate) struct Screenshots {
    copied: Vec<(Shot, Capture)>,
    reading: Vec<Reading>,
    /// Handed to a writer thread and not yet reported back.
    writing: usize,
    written: Option<(
        std::sync::mpsc::Sender<Written>,
        std::sync::mpsc::Receiver<Written>,
    )>,
}
/// Where a screenshot goes, in the format its extension names. `fit`
/// scales it down to that size and writes it quietly: a save's picture,
/// not a player's shot.
#[derive(Clone)]
pub(crate) struct Shot {
    pub path: std::path::PathBuf,
    pub fit: Option<[u32; 2]>,
}
/// A screenshot and whether writing it succeeded.
type Written = (Shot, Result<()>);
struct Reading {
    shot: Shot,
    capture: Capture,
    mapped: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    /// Set once the GPU has finished the submission holding the copy.
    copied: Arc<std::sync::atomic::AtomicBool>,
    /// When a poll first saw the copy finished.
    since: Option<Instant>,
}
/// How long a readback may stay unmapped after the GPU has finished its
/// copy before the screenshot fails. The GPU's own time is not limited: a
/// software adapter can take many seconds over a frame, and a GPU that
/// stops altogether is lost, which fails the mapping with an error.
const SCREENSHOT_READBACK_LIMIT: Duration = Duration::from_secs(5);
impl Screenshots {
    /// Whether any screenshot is still being copied, read back or written.
    #[cfg(test)]
    pub(crate) fn busy(&self) -> bool {
        !self.copied.is_empty() || !self.reading.is_empty() || self.writing > 0
    }
    /// A copy queued in a frame's encoder, not yet submitted.
    pub(crate) fn copied(&mut self, shot: Shot, capture: Capture) {
        self.copied.push((shot, capture));
    }
    /// Every encoder holding a copy so far has been submitted to `queue`:
    /// start reading those copies back.
    pub(crate) fn submitted(&mut self, queue: &wgpu::Queue) {
        if self.copied.is_empty() {
            return;
        }
        let copied = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = copied.clone();
        queue.on_submitted_work_done(move || {
            done.store(true, std::sync::atomic::Ordering::Release);
        });
        for (shot, capture) in std::mem::take(&mut self.copied) {
            self.start(shot, capture, copied.clone());
        }
    }
    fn start(&mut self, shot: Shot, capture: Capture, copied: Arc<std::sync::atomic::AtomicBool>) {
        let (tx, mapped) = std::sync::mpsc::channel();
        capture
            .buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        self.reading.push(Reading {
            shot,
            capture,
            mapped,
            copied,
            since: None,
        });
    }
    /// A failed screenshot: news for a player's shot; for a save's picture,
    /// which is written quietly, a console warning.
    fn failed(shot: &Shot, error: impl std::fmt::Display, messages: &mut Vec<String>) {
        if shot.fit.is_some() {
            bri_console::warn(format!(
                "Save picture {} failed: {error}",
                shot.path.display()
            ));
        } else {
            messages.push(format!("Screenshot failed: {error}"));
        }
    }
    /// Hand finished readbacks to writer threads and return the messages
    /// for screenshots written or failed since the last call. Never blocks.
    pub(crate) fn poll(&mut self, device: &wgpu::Device) -> Vec<String> {
        let mut messages = Vec::new();
        if !self.reading.is_empty() {
            let _ = device.poll(wgpu::PollType::Poll);
            let (done, _) = self.written.get_or_insert_with(std::sync::mpsc::channel);
            let mut waiting = Vec::new();
            for mut reading in self.reading.drain(..) {
                if reading.since.is_none()
                    && reading.copied.load(std::sync::atomic::Ordering::Acquire)
                {
                    reading.since = Some(Instant::now());
                }
                match reading.mapped.try_recv() {
                    Ok(Ok(())) => {
                        let done = done.clone();
                        let Reading { shot, capture, .. } = reading;
                        let failed_shot = shot.clone();
                        let spawned = std::thread::Builder::new().name("screenshot".into()).spawn(
                            move || {
                                let result = capture.write(&shot.path, shot.fit);
                                let _ = done.send((shot, result));
                            },
                        );
                        match spawned {
                            Ok(_) => self.writing += 1,
                            Err(error) => Self::failed(&failed_shot, error, &mut messages),
                        }
                    }
                    Ok(Err(error)) => Self::failed(
                        &reading.shot,
                        format_args!("screenshot readback: {error}"),
                        &mut messages,
                    ),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        Self::failed(&reading.shot, "the GPU dropped the readback", &mut messages)
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty)
                        if reading
                            .since
                            .is_some_and(|since| since.elapsed() >= SCREENSHOT_READBACK_LIMIT) =>
                    {
                        Self::failed(
                            &reading.shot,
                            "the copy finished but its readback never mapped",
                            &mut messages,
                        )
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => waiting.push(reading),
                }
            }
            self.reading = waiting;
        }
        if let Some((_, written)) = &self.written {
            while let Ok((shot, result)) = written.try_recv() {
                self.writing -= 1;
                match result {
                    // A save's picture is part of saving, not news.
                    Ok(()) if shot.fit.is_some() => {}
                    Ok(()) => messages.push(format!(
                        "Screenshot saved: {}",
                        shot.path
                            .file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into())
                    )),
                    Err(error) if shot.fit.is_some() => bri_console::warn(format!(
                        "Save picture {} failed: {error:#}",
                        shot.path.display()
                    )),
                    Err(error) => messages.push(format!("Screenshot failed: {error:#}")),
                }
            }
        }
        messages
    }
}
impl Capture {
    /// Convert a mapped readback and write it, scaled to fit `fit` if given.
    fn write(self, path: &std::path::Path, fit: Option<[u32; 2]>) -> Result<()> {
        let mapped = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|e| anyhow::anyhow!("screenshot readback: {e:?}"))?;
        let mut pixels = Vec::with_capacity((self.width * self.height * 4) as usize);
        for line in mapped.chunks_exact(self.row as usize) {
            for p in line[..self.width as usize * 4].chunks_exact(4) {
                if self.bgra {
                    pixels.extend_from_slice(&[p[2], p[1], p[0], 255]);
                } else {
                    pixels.extend_from_slice(&[p[0], p[1], p[2], 255]);
                }
            }
        }
        drop(mapped);
        self.buffer.unmap();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let frame = image::RgbaImage::from_raw(self.width, self.height, pixels)
            .context("screenshot size")?;
        let frame = image::DynamicImage::ImageRgba8(frame);
        let frame = if let Some([w, h]) = fit
            && (frame.width() > w || frame.height() > h)
        {
            frame.resize(w, h, image::imageops::FilterType::Triangle)
        } else {
            frame
        };
        write_capture_image(&frame, path)
    }
}

/// Runs on the screenshot writer, never on the render/input thread.
fn write_capture_image(frame: &image::DynamicImage, path: &std::path::Path) -> Result<()> {
    let jpeg = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg")
    });
    if jpeg {
        let mut writer = std::io::BufWriter::new(std::fs::File::create(path)?);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 95)
            .encode_image(&frame.to_rgb8())?;
        std::io::Write::flush(&mut writer)?;
    } else {
        frame.save(path)?;
    }
    Ok(())
}

impl Runner {
    fn handle_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self.window.as_ref().is_none_or(|w| w.id() != window_id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.config.app.close_requested() {
                    event_loop.exit();
                }
            }
            WindowEvent::Resized(size) => {
                crate::frame_trace::note("window resized");
                self.regrab = true;
                if let Some(w) = &self.window
                    && w.fullscreen().is_none()
                    && !w.is_maximized()
                    && w.is_minimized() != Some(true)
                    && size.width > 0
                    && size.height > 0
                {
                    self.windowed = size;
                }
                self.resize(size)
            }
            WindowEvent::Moved(_) => {
                crate::frame_trace::note("window moved");
                self.regrab = true;
                self.report_modes();
            }
            WindowEvent::ScaleFactorChanged {
                mut inner_size_writer,
                ..
            } => {
                self.regrab = true;
                if let Some(w) = &self.window {
                    // Resolutions are physical pixels: a DPI change keeps the
                    // chosen size rather than growing the window with it.
                    if w.fullscreen().is_none() && !w.is_maximized() {
                        let _ = inner_size_writer.request_inner_size(w.inner_size());
                    }
                    self.resize(w.inner_size());
                }
                self.report_modes();
            }
            WindowEvent::Occluded(hidden) => {
                crate::frame_trace::note(if hidden {
                    "window hidden"
                } else {
                    "window shown"
                });
                self.frame_background |= hidden;
                self.regrab |= !hidden;
                self.occluded = hidden
            }
            WindowEvent::Focused(focused) => {
                crate::frame_trace::note(if focused {
                    "window focused"
                } else {
                    "window lost focus"
                });
                self.frame_background |= !focused;
                self.focused = focused;
                self.config.app.focus_changed(focused);
                self.regrab = true;
                if focused {
                    self.focus_click.gained(Instant::now());
                } else {
                    self.focus_click = FocusClick::default();
                    self.input(InputEvent::FocusLost);
                    self.mods = Modifiers::NONE;
                    self.composing = false;
                    self.wheel_pixels = 0.0;
                }
            }
            WindowEvent::ModifiersChanged(mods) => self.mods = translate_modifiers(mods.state()),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                if self.focused {
                    self.input(InputEvent::MouseMove {
                        x: position.x as f32,
                        y: position.y as f32,
                    });
                }
            }
            WindowEvent::MouseInput { state, button, .. } if self.focused => {
                let pressed = state == ElementState::Pressed;
                let capturing = !self.config.app.ui().cursor_visible();
                if let Some(button) = translate_button(button)
                    && !self
                        .focus_click
                        .filter(button, pressed, Instant::now(), capturing)
                {
                    let (x, y) = (self.cursor.x as f32, self.cursor.y as f32);
                    self.input(if pressed {
                        InputEvent::MouseDown { button, x, y }
                    } else {
                        InputEvent::MouseUp { button, x, y }
                    });
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.focused => {
                let scale = self.window.as_ref().map_or(1.0, |w| w.scale_factor());
                let steps = wheel_delta_steps(&mut self.wheel_pixels, delta, scale);
                if steps.is_finite() && steps != 0.0 {
                    self.input(InputEvent::Wheel { delta: steps });
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if self.focused => {
                let down = event.state == ElementState::Pressed;
                let typing = self.focused_text();
                if !(is_synthetic || down && self.composing) {
                    if let PhysicalKey::Code(code) = event.physical_key
                        && let Some(key) =
                            translate_key(code, self.config.app.ui().config().platform)
                        && !(down && !event.repeat && self.clipboard(key, self.mods))
                    {
                        self.input(if down {
                            InputEvent::KeyDown {
                                key,
                                mods: self.mods,
                                repeat: event.repeat,
                            }
                        } else {
                            InputEvent::KeyUp {
                                key,
                                mods: self.mods,
                            }
                        });
                    }
                    if down
                        && typing
                        && self.focused_text()
                        && !self.composing
                        && let Some(text) = event.text
                    {
                        for ch in committed_chars(&text, self.mods) {
                            self.input(InputEvent::Char(ch));
                        }
                    }
                } else if !down
                    && let PhysicalKey::Code(code) = event.physical_key
                    && let Some(key) = translate_key(code, self.config.app.ui().config().platform)
                {
                    self.input(InputEvent::KeyUp {
                        key,
                        mods: self.mods,
                    });
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                self.composing = !text.is_empty() || cursor.is_some()
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.composing = false;
                if self.focused && self.focused_text() {
                    for ch in text.chars().filter(|c| !c.is_control()) {
                        self.input(InputEvent::Char(ch));
                    }
                }
            }
            WindowEvent::Ime(Ime::Disabled) => self.composing = false,
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.render() {
                    self.fail(event_loop, e);
                    return;
                }
            }
            _ => {}
        }
        self.finish_display();
        if let Err(e) = self.pump(event_loop) {
            self.fail(event_loop, e);
        }
    }
}

impl ApplicationHandler for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let result = (|| -> Result<()> {
            if self.window.is_none() {
                // Hidden until its first frame is drawn: an empty window
                // shows as a blank white rectangle on Windows.
                let attributes = Window::default_attributes()
                    .with_visible(false)
                    .with_title(self.config.title.clone())
                    .with_inner_size(PhysicalSize::new(self.config.size.0, self.config.size.1))
                    .with_min_inner_size(PhysicalSize::new(640, 480));
                let window = Arc::new(
                    event_loop
                        .create_window(attributes)
                        .context("creating the native client window")?,
                );
                crate::perf::startup::mark("window created");
                self.focused = window.has_focus();
                self.window = Some(window);
                self.report_modes();
                // Saved prefs may name a size this monitor cannot show, or an
                // exclusive fullscreen mode from before fullscreen went
                // borderless; start in the nearest mode and record it.
                let saved = self.config.size;
                let fits_here = self.modes.as_ref().is_none_or(|m| fits(&m.windowed, saved));
                if self.config.fullscreen || !fits_here {
                    let fullscreen = self.config.fullscreen;
                    let target = if fullscreen {
                        let window = self.window.as_ref().unwrap();
                        window.current_monitor().map(|m| m.size())
                    } else {
                        Some(self.windowed_size())
                    };
                    match target {
                        Some(t) if t == PhysicalSize::new(saved.0, saved.1) => {
                            set_mode(self.window.as_ref().unwrap(), fullscreen, t);
                        }
                        Some(t) => {
                            let vsync = self.config.vsync;
                            self.change_mode(None, fullscreen, t, vsync);
                        }
                        None => self.config.fullscreen = false,
                    }
                }
            }
            if self.graphics.is_none() {
                let gpu = Graphics::new(
                    self.window.as_ref().unwrap().clone(),
                    self.config.vsync,
                    event_loop.owned_display_handle(),
                    self.config.early_gpu.take(),
                )?;
                crate::perf::startup::mark("GPU opened");
                self.config.app.gpu_ready(
                    &gpu.device,
                    &gpu.queue,
                    gpu.config.format.remove_srgb_suffix(),
                )?;
                self.graphics = Some(gpu);
            }
            self.resize(self.window.as_ref().unwrap().inner_size());
            let window = self.window.as_ref().unwrap().clone();
            if !window.is_visible().unwrap_or(true) {
                // Draw the first frame here rather than wait for a redraw
                // (Windows sends none to a hidden window), then show it.
                self.config.app.ui_mut().update(0);
                self.pump(event_loop)?;
                self.render()?;
                // Shown only once the GPU has drawn it.
                if let Some(g) = &self.graphics {
                    let _ = g.device.poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(Duration::from_secs(1)),
                    });
                }
                window.set_visible(true);
                crate::perf::startup::mark("window shown");
            }
            self.focused = window.has_focus();
            self.regrab = true;
            self.last_tick = Instant::now();
            self.next_tick = self.last_tick;
            self.sync_cursor()?;
            Ok(())
        })();
        if let Err(e) = result {
            self.fail(event_loop, e);
        }
    }
    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.input(InputEvent::FocusLost);
        self.mods = Modifiers::NONE;
        self.focused = false;
        self.composing = false;
        if let Some(w) = &self.window {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_cursor_visible(true);
            w.set_ime_allowed(false);
        }
        self.grabbed = false;
        self.ime_allowed = false;
        if self.graphics.is_some() {
            self.config.app.gpu_stopped();
            self.graphics = None;
        }
        if let Some(change) = self.display.take() {
            self.config.vsync = change.old_vsync;
            self.config.size = (change.old_size.width, change.old_size.height);
            self.config.fullscreen = change.old_fullscreen;
            if let Some(window) = &self.window {
                set_mode(window, change.old_fullscreen, change.old_size);
            }
            if let Some(id) = change.request {
                self.reject_display(id, "Display change interrupted by suspension.".into());
            }
        }
    }
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        self.enter_handler();
        self.handle_window_event(event_loop, window_id, event);
        self.leave_handler();
    }
    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        // Raw motion arrives at the mouse's polling rate (up to 8000 a
        // second), and a stalled frame finds thousands queued: each is
        // only added up here and goes to the interface once per frame.
        if self.focused
            && self.grabbed
            && let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && dx.is_finite()
            && dy.is_finite()
        {
            self.enter_handler();
            let total = self.mouse_delta.get_or_insert((0.0, 0.0));
            total.0 += dx;
            total.1 += dy;
            self.leave_handler();
        }
    }
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, _cause: winit::event::StartCause) {
        // Asleep in the event loop: waiting for the background timer or a
        // frame cap's deadline, or for Windows to deliver events.
        if let Some(from) = self.idle_from.take() {
            crate::frame_trace::add("idle", from.elapsed());
        }
        self.leave_handler();
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.enter_handler();
        let now = Instant::now();
        // A focused, visible window renders continuously so simulation ticks
        // and camera interpolation line up with every presented frame (paced
        // by VSync). Background windows fall back to a slow timer.
        let active = self.focused && !self.occluded && self.graphics.is_some();
        // A frame cap paces the focused loop by deadline instead of VSync.
        let period = self
            .config
            .max_fps
            .filter(|_| active)
            .map(|fps| Duration::from_secs(1) / fps.max(1));
        let due = if active {
            period.is_none_or(|_| now >= self.next_frame)
        } else {
            now >= self.next_tick
        };
        if due {
            if let Some(period) = period {
                // Keep to the schedule, but never try to catch up on
                // frames missed by a long hitch.
                let next = self.next_frame + period;
                self.next_frame = if next > now { next } else { now + period };
            }
            let elapsed = now.saturating_duration_since(self.last_tick);
            self.last_tick = now;
            // The frame that just ended was paced by the background timer
            // if the window was inactive when it began or at any point since.
            let background = std::mem::replace(&mut self.frame_background, !active);
            self.config
                .app
                .frame_finished(crate::frame_trace::finish(elapsed, background));
            let working = Instant::now();
            // This frame's mouse motion turns the camera before the tick.
            if self.mouse_delta.is_some() {
                self.flush_mouse();
                if let Err(e) = self.pump(event_loop) {
                    self.fail(event_loop, e);
                    return;
                }
            }
            // Avoid minutes of UI repeat catch-up after suspension/debug pauses.
            let dt_ms = elapsed.as_millis().min(250) as u64;
            let interface_span = crate::frame_trace::span("interface");
            self.gamepads
                .poll(self.config.app.ui_mut(), dt_ms, self.focused);
            self.config.app.ui_mut().update(dt_ms);
            drop(interface_span);
            if let Some(recorder) = &mut self.recorder
                && let Err(error) = recorder.frame(elapsed)
            {
                bri_console::warn(format!("Input recording stopped: {error:#}"));
                self.recorder = None;
            }
            let update_span = crate::frame_trace::span("update");
            let ticked = self.config.app.tick(elapsed);
            drop(update_span);
            if let Err(e) = ticked {
                self.fail(event_loop, e);
                return;
            }
            self.finish_display();
            if let Err(e) = self.pump(event_loop) {
                self.fail(event_loop, e);
                return;
            }
            self.frame_cpu += working.elapsed();
            if let Some(w) = &self.window
                && !self.occluded
                && self.graphics.is_some()
            {
                w.request_redraw();
            }
            self.next_tick = now + Duration::from_millis(if self.focused { 16 } else { 50 });
        }
        // Windows can drop the clip without telling the window (another
        // app's ClipCursor, the secure desktop); re-assert it while playing.
        if self.grabbed && now >= self.next_regrab {
            self.next_regrab = now + Duration::from_secs(1);
            self.reclip = true;
            if let Err(e) = self.sync_cursor() {
                self.fail(event_loop, e);
                return;
            }
        }
        self.idle_from = Some(Instant::now());
        event_loop.set_control_flow(if period.is_some() {
            ControlFlow::WaitUntil(self.next_frame)
        } else if active {
            ControlFlow::Poll
        } else {
            ControlFlow::WaitUntil(self.next_tick)
        });
    }
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.input(InputEvent::FocusLost);
        if self.graphics.is_some() {
            self.config.app.gpu_stopped();
            self.graphics = None;
        }
    }
}

/// The click that activates the window only refocuses the game, as in v20
/// whose DirectInput mouse is acquired after WM_ACTIVATE; it must not fire a
/// tool or place a brick. Clicking into a menu still passes through.
#[derive(Default)]
struct FocusClick {
    gained: Option<Instant>,
    swallowed: [bool; 5],
}

/// A refused cursor grab waits this long before the next try.
const GRAB_RETRY: Duration = Duration::from_millis(250);

/// Paces cursor grab attempts after the OS refuses one (X11 while another
/// client holds the pointer), and warns once per run of refusals.
#[derive(Default)]
struct GrabRetry {
    /// When the next attempt may run, after a refusal.
    after: Option<Instant>,
}

impl GrabRetry {
    fn ready(&self, now: Instant) -> bool {
        self.after.is_none_or(|after| now >= after)
    }
    /// Records a refusal; true for the first of a run, which is worth a
    /// log line.
    fn failed(&mut self, now: Instant) -> bool {
        let first = self.after.is_none();
        self.after = Some(now + GRAB_RETRY);
        first
    }
    fn succeeded(&mut self) {
        self.after = None;
    }
}

/// Windows delivers the activating button-down right after WM_SETFOCUS.
const FOCUS_CLICK_WINDOW: Duration = Duration::from_millis(250);

impl FocusClick {
    fn gained(&mut self, now: Instant) {
        self.gained = Some(now);
    }
    /// Whether to drop this button event: the first press shortly after focus
    /// arrives while the game captures the mouse, and that press's release.
    fn filter(
        &mut self,
        button: MouseButton,
        pressed: bool,
        now: Instant,
        capturing: bool,
    ) -> bool {
        let i = match button {
            MouseButton::Left => 0,
            MouseButton::Right => 1,
            MouseButton::Middle => 2,
            MouseButton::Back => 3,
            MouseButton::Forward => 4,
        };
        if pressed {
            let swallow = capturing
                && self
                    .gained
                    .take()
                    .is_some_and(|t| now.saturating_duration_since(t) <= FOCUS_CLICK_WINDOW);
            self.swallowed[i] = swallow;
            swallow
        } else {
            std::mem::take(&mut self.swallowed[i])
        }
    }
}

/// UI text uses composed layout text; binds deliberately use physical positions
/// so numpad identities survive NumLock and host keyboard layout differences.
pub fn translate_key(code: KeyCode, platform: Platform) -> Option<Key> {
    use KeyCode::*;
    Some(match code {
        KeyA => Key::Letter('a'),
        KeyB => Key::Letter('b'),
        KeyC => Key::Letter('c'),
        KeyD => Key::Letter('d'),
        KeyE => Key::Letter('e'),
        KeyF => Key::Letter('f'),
        KeyG => Key::Letter('g'),
        KeyH => Key::Letter('h'),
        KeyI => Key::Letter('i'),
        KeyJ => Key::Letter('j'),
        KeyK => Key::Letter('k'),
        KeyL => Key::Letter('l'),
        KeyM => Key::Letter('m'),
        KeyN => Key::Letter('n'),
        KeyO => Key::Letter('o'),
        KeyP => Key::Letter('p'),
        KeyQ => Key::Letter('q'),
        KeyR => Key::Letter('r'),
        KeyS => Key::Letter('s'),
        KeyT => Key::Letter('t'),
        KeyU => Key::Letter('u'),
        KeyV => Key::Letter('v'),
        KeyW => Key::Letter('w'),
        KeyX => Key::Letter('x'),
        KeyY => Key::Letter('y'),
        KeyZ => Key::Letter('z'),
        Digit0 => Key::Digit(0),
        Digit1 => Key::Digit(1),
        Digit2 => Key::Digit(2),
        Digit3 => Key::Digit(3),
        Digit4 => Key::Digit(4),
        Digit5 => Key::Digit(5),
        Digit6 => Key::Digit(6),
        Digit7 => Key::Digit(7),
        Digit8 => Key::Digit(8),
        Digit9 => Key::Digit(9),
        Numpad0 => Key::Numpad(0),
        Numpad1 => Key::Numpad(1),
        Numpad2 => Key::Numpad(2),
        Numpad3 => Key::Numpad(3),
        Numpad4 => Key::Numpad(4),
        Numpad5 => Key::Numpad(5),
        Numpad6 => Key::Numpad(6),
        Numpad7 => Key::Numpad(7),
        Numpad8 => Key::Numpad(8),
        Numpad9 => Key::Numpad(9),
        F1 => Key::F(1),
        F2 => Key::F(2),
        F3 => Key::F(3),
        F4 => Key::F(4),
        F5 => Key::F(5),
        F6 => Key::F(6),
        F7 => Key::F(7),
        F8 => Key::F(8),
        F9 => Key::F(9),
        F10 => Key::F(10),
        F11 => Key::F(11),
        F12 => Key::F(12),
        F13 => Key::F(13),
        F14 => Key::F(14),
        F15 => Key::F(15),
        F16 => Key::F(16),
        F17 => Key::F(17),
        F18 => Key::F(18),
        F19 => Key::F(19),
        F20 => Key::F(20),
        F21 => Key::F(21),
        F22 => Key::F(22),
        F23 => Key::F(23),
        F24 => Key::F(24),
        Escape => Key::Escape,
        Enter => Key::Return,
        NumpadEnter => Key::NumpadEnter,
        Tab => Key::Tab,
        Space => Key::Space,
        Backspace => Key::Backspace,
        Delete => Key::Delete,
        Insert => Key::Insert,
        Home => Key::Home,
        End => Key::End,
        PageUp => Key::PageUp,
        PageDown => Key::PageDown,
        ArrowUp => Key::Up,
        ArrowDown => Key::Down,
        ArrowLeft => Key::Left,
        ArrowRight => Key::Right,
        ShiftLeft => Key::LShift,
        ShiftRight => Key::RShift,
        ControlLeft => Key::LControl,
        ControlRight => Key::RControl,
        AltLeft => {
            if platform == Platform::MacOs {
                Key::LOpt
            } else {
                Key::LAlt
            }
        }
        AltRight => {
            if platform == Platform::MacOs {
                Key::ROpt
            } else {
                Key::RAlt
            }
        }
        Backquote => Key::Tilde,
        Minus => Key::Minus,
        Equal => Key::Equals,
        BracketLeft => Key::LBracket,
        BracketRight => Key::RBracket,
        Backslash | IntlBackslash => Key::Backslash,
        Semicolon => Key::Semicolon,
        Quote => Key::Apostrophe,
        Comma => Key::Comma,
        Period => Key::Period,
        Slash => Key::Slash,
        NumpadAdd => Key::NumpadAdd,
        NumpadSubtract => Key::NumpadMinus,
        NumpadMultiply => Key::NumpadMultiply,
        NumpadDivide => Key::NumpadDivide,
        NumpadDecimal | NumpadComma => Key::NumpadDecimal,
        CapsLock => Key::CapsLock,
        PrintScreen => Key::PrintScreen,
        Pause => Key::Pause,
        _ => return None,
    })
}
pub fn translate_modifiers(state: ModifiersState) -> Modifiers {
    Modifiers {
        shift: state.shift_key(),
        ctrl: state.control_key(),
        alt: state.alt_key(),
        cmd: state.super_key(),
    }
}
fn translate_button(button: winit::event::MouseButton) -> Option<MouseButton> {
    Some(match button {
        winit::event::MouseButton::Left => MouseButton::Left,
        winit::event::MouseButton::Right => MouseButton::Right,
        winit::event::MouseButton::Middle => MouseButton::Middle,
        winit::event::MouseButton::Back => MouseButton::Back,
        winit::event::MouseButton::Forward => MouseButton::Forward,
        _ => return None,
    })
}
/// Characters a paste inserts into an entry line (console or chat): the
/// fields are single-line, so newlines and tabs become spaces; control
/// characters are dropped and the run is bounded.
/// Ctrl/Cmd+X: copy `text` first, and remove it from the field only once the
/// copy has worked. A refused copy leaves the field as it was and says so in
/// the console log, so no text is lost silently.
fn cut_into_clipboard<E: std::fmt::Display>(
    text: String,
    copy: impl FnOnce(String) -> Result<(), E>,
    remove: impl FnOnce(),
) -> bool {
    match copy(text) {
        Ok(()) => {
            remove();
            true
        }
        Err(error) => {
            bri_console::warn(format!("Could not cut, the text is still there: {error}"));
            false
        }
    }
}
fn pasted_entry_chars(text: &str) -> impl Iterator<Item = char> + '_ {
    // Paste edits the line; it never synthesizes Enter or executes commands.
    text.chars().take(4096).filter_map(|c| match c {
        '\r' | '\n' | '\t' => Some(' '),
        c if c.is_control() => None,
        c => Some(c),
    })
}

fn committed_chars(text: &str, mods: Modifiers) -> Vec<char> {
    if mods.cmd || (mods.ctrl && !mods.alt) {
        vec![]
    } else {
        text.chars().filter(|c| !c.is_control()).collect()
    }
}
fn wheel_delta_steps(acc: &mut f64, delta: MouseScrollDelta, scale_factor: f64) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(p) => {
            if !scale_factor.is_finite() || scale_factor <= 0.0 {
                return 0.0;
            }
            // winit reports physical pixels on Wayland and precise macOS
            // scrolling. Accumulate logical pixels so display density cannot
            // turn the same gesture into extra inventory/paint steps.
            pixel_wheel_steps(acc, p.y / scale_factor)
        }
    }
}
fn pixel_wheel_steps(acc: &mut f64, delta: f64) -> f32 {
    if !delta.is_finite() {
        return 0.0;
    }
    *acc = (*acc + delta).clamped(-4000.0, 4000.0);
    let steps = (*acc / 40.0).trunc().clamped(-100.0, 100.0);
    *acc -= steps * 40.0;
    steps as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_failure_is_startup_only_while_the_window_cannot_have_gone() {
        let failure = |ran_for| LoopFailure {
            source: anyhow::anyhow!("gone"),
            ran_for,
        };
        assert!(failure(Duration::ZERO).is_startup_failure());
        assert!(failure(STARTUP_FAILURE_LIMIT).is_startup_failure());
        assert!(!failure(STARTUP_FAILURE_LIMIT + Duration::from_millis(1)).is_startup_failure());
    }

    #[test]
    fn a_lost_display_connection_is_named_for_the_player() {
        let error = anyhow::Error::new(LoopFailure {
            source: anyhow::Error::new(winit::error::EventLoopError::ExitFailure(1)),
            ran_for: Duration::from_secs(42),
        });
        let text = format!("{error:#}");
        assert!(
            text.contains("the connection to the display server was lost after 42s"),
            "{text}"
        );
        // The winit detail stays in the chain for developers.
        assert!(text.contains("Exit Failure: 1"), "{text}");
    }

    #[test]
    fn a_startup_failure_keeps_its_plain_wording() {
        let error = anyhow::Error::new(LoopFailure {
            source: anyhow::Error::new(winit::error::EventLoopError::ExitFailure(1)),
            ran_for: Duration::from_secs(2),
        });
        assert!(format!("{error:#}").contains("the native event loop failed at startup"));
    }

    #[test]
    fn a_refused_copy_keeps_the_text_in_the_field() {
        let mut removed = false;
        let ok = cut_into_clipboard(
            "apples".into(),
            |_| Err::<(), _>("clipboard unavailable"),
            || removed = true,
        );
        assert!(!ok);
        assert!(!removed, "the field must keep its text when the copy fails");
    }

    #[test]
    fn a_copy_that_works_removes_the_text_once() {
        let mut copied = String::new();
        let mut removals = 0;
        let ok = cut_into_clipboard(
            "apples".into(),
            |text| {
                copied = text;
                Ok::<(), &str>(())
            },
            || removals += 1,
        );
        assert!(ok);
        assert_eq!(copied, "apples");
        assert_eq!(removals, 1);
    }

    #[test]
    fn pasted_entry_text_cannot_press_enter_and_is_bounded() {
        assert_eq!(
            pasted_entry_chars("where\r\nversion\t\0").collect::<String>(),
            "where  version "
        );
        assert_eq!(pasted_entry_chars(&"x".repeat(10000)).count(), 4096);
        assert_eq!(pasted_entry_chars("é").collect::<String>(), "é");
    }

    /// A refused grab (X11 at launch) is retried shortly instead of ending
    /// the game, with one warning per run of refusals.
    #[test]
    fn a_refused_cursor_grab_retries_after_a_pause_and_warns_once() {
        let start = Instant::now();
        let mut retry = GrabRetry::default();
        assert!(retry.ready(start));
        assert!(retry.failed(start), "the first refusal warns");
        assert!(!retry.ready(start + GRAB_RETRY / 2));
        assert!(retry.ready(start + GRAB_RETRY));
        assert!(
            !retry.failed(start + GRAB_RETRY),
            "later refusals are quiet"
        );
        assert!(!retry.ready(start + GRAB_RETRY + GRAB_RETRY / 2));
        retry.succeeded();
        assert!(retry.ready(start + GRAB_RETRY));
        assert!(
            retry.failed(start + 3 * GRAB_RETRY),
            "a new run warns again"
        );
    }

    #[test]
    fn auto_compiler_diagnostics_do_not_guess_from_dll_presence() {
        let line = dx12_shader_compiler(ShaderCompiler::AutoAccepted).unwrap();
        assert!(line.contains("Auto") && line.contains("selected internally"));
        assert!(
            dx12_shader_compiler(ShaderCompiler::DxcAccepted)
                .unwrap()
                .contains("explicit DXC")
        );
    }

    #[test]
    fn dx12_tests_dxc_unless_fxc_was_asked_for() {
        use wgpu::{Backend, Dx12Compiler};
        let dxc = Dx12Compiler::DynamicDxc {
            dxc_path: "dxcompiler.dll".into(),
        };
        for compiler in [Dx12Compiler::Auto, dxc, Dx12Compiler::StaticDxc] {
            assert_eq!(
                dx12_compiler_check(Backend::Dx12, &compiler),
                Dx12CompilerCheck::ProbeDxc,
                "{compiler:?}"
            );
            for other in [Backend::Vulkan, Backend::Metal, Backend::Gl, Backend::Noop] {
                assert_eq!(
                    dx12_compiler_check(other, &compiler),
                    Dx12CompilerCheck::NotDx12
                );
            }
        }
        assert_eq!(
            dx12_compiler_check(Backend::Dx12, &Dx12Compiler::Fxc),
            Dx12CompilerCheck::Fxc
        );
    }

    #[test]
    fn a_fallback_logs_the_verified_fxc_device() {
        assert_eq!(
            dx12_shader_compiler(ShaderCompiler::FxcFallback),
            Some("Shader compiler: FXC (initial pixel probe failed; FXC pixel probe passed)")
        );
        assert!(
            dx12_shader_compiler(ShaderCompiler::FxcRequested)
                .unwrap()
                .contains("FXC")
        );
        assert_eq!(dx12_shader_compiler(ShaderCompiler::NotDx12), None);
    }

    #[test]
    fn an_hdr_first_surface_still_uses_the_supported_sdr_view() {
        use wgpu::TextureFormat::*;
        assert_eq!(
            surface_format(&[Rgba16Float, Bgra8UnormSrgb]).unwrap(),
            Bgra8UnormSrgb
        );
        assert_eq!(
            surface_format(&[Bgra8UnormSrgb, Rgba8Unorm]).unwrap(),
            Rgba8Unorm
        );
        assert!(surface_format(&[Rgba16Float]).is_err());
    }

    /// The probe pipeline is valid WGSL and a valid pipeline: on a GPU that
    /// accepts shaders it must pass, or every DX12 player would be pushed to
    /// FXC. Runs on whatever adapter this machine has; without one there is
    /// nothing to check.
    #[test]
    fn the_shader_compiler_probe_passes_on_a_working_gpu() {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let Ok(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        else {
            return;
        };
        let Ok((device, queue)) = pollster::block_on(adapter.request_device(&Default::default()))
        else {
            return;
        };
        assert_eq!(probe_pipeline(&device, &queue), Ok(()));
    }

    #[test]
    fn screenshot_jpeg_and_png_use_their_real_formats() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let pixels = image::RgbImage::from_fn(64, 48, |x, y| {
            image::Rgb([(x * 3) as u8, (y * 4) as u8, ((x + y) * 2) as u8])
        });
        let frame = image::DynamicImage::ImageRgb8(pixels.clone());
        for name in ["capture.jpg", "capture.JPEG", "capture.png"] {
            let path = directory.path().join(name);
            write_capture_image(&frame, &path)?;
            let bytes = std::fs::read(&path)?;
            let decoded = image::load_from_memory(&bytes)?.into_rgb8();
            assert_eq!(decoded.dimensions(), pixels.dimensions());
            if name.ends_with("png") {
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
                assert_eq!(decoded, pixels, "PNG preserves exact pixels");
            } else {
                assert!(bytes.starts_with(&[0xff, 0xd8]));
                let error: u64 = decoded
                    .as_raw()
                    .iter()
                    .zip(pixels.as_raw())
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum();
                assert!(error < pixels.as_raw().len() as u64 * 3);
            }
        }
        Ok(())
    }

    /// Two captures in back-to-back frames, and a save picture copied while
    /// a player's screenshot is still being read back, the way the window
    /// and the app each keep theirs: no submit may use a buffer with a map
    /// pending (wgpu panics on that validation error), and every picture is
    /// written.
    #[test]
    #[ignore = "bounded offscreen GPU; no window"]
    fn readbacks_start_only_after_their_frame_is_submitted() -> Result<()> {
        let gpu = bri_ui::gpu::Headless::new()?;
        let dir = std::env::temp_dir().join(format!("bri-readbacks-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("readback fixture"),
            size: wgpu::Extent3d {
                width: 96,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let (mut window, mut app) = (Screenshots::default(), Screenshots::default());
        let shot = |name: &str, fit| Shot {
            path: dir.join(name),
            fit,
        };
        // Frame 1: the player's screenshot. Frame 2: another, and a save
        // picture, while the first is mapping. Frame 3 copies nothing.
        let frames: [&[(bool, Shot)]; 3] = [
            &[(false, shot("first.jpg", None))],
            &[
                (false, shot("second.png", None)),
                (true, shot("save.jpg", Some([48, 32]))),
            ],
            &[],
        ];
        for copies in frames {
            // The app reads back what it copied in the frame before.
            app.submitted(&gpu.queue);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            for (by_app, shot) in copies {
                let capture = capture_copy(&gpu.device, &mut encoder, &texture, format)?;
                let owner = if *by_app { &mut app } else { &mut window };
                owner.copied(shot.clone(), capture);
            }
            gpu.queue.submit([encoder.finish()]);
            window.submitted(&gpu.queue);
            window.poll(&gpu.device);
            app.poll(&gpu.device);
        }
        // Hang-only deadline; the loop ends as soon as all three are written.
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut saved = 0;
        while window.busy() || app.busy() {
            anyhow::ensure!(Instant::now() < deadline, "readbacks never finished");
            for message in window.poll(&gpu.device) {
                anyhow::ensure!(message.starts_with("Screenshot saved"), "{message}");
                saved += 1;
            }
            let quiet = app.poll(&gpu.device);
            anyhow::ensure!(
                quiet.is_empty(),
                "a save picture is written quietly: {quiet:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(saved, 2);
        let save = image::open(dir.join("save.jpg"))?;
        assert_eq!((save.width(), save.height()), (48, 32), "scaled to fit");
        for name in ["first.jpg", "second.png"] {
            assert_eq!(image::open(dir.join(name))?.width(), 96);
        }
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
    #[test]
    fn windowed_sizes_fit_inside_the_desktop_like_v20() {
        // A 1920 x 1080 monitor with a 16 x 39 window frame.
        let modes = [
            (640, 480),
            (1920, 1080),
            (1280, 720),
            (1280, 720),
            (1600, 900),
            (1501, 901),
            (1904, 1000),
            (320, 200),
        ];
        let list = windowed_sizes(modes, (1904, 1041));
        assert!(
            list.contains(&(640, 480))
                && list.contains(&(1280, 720))
                && list.contains(&(1600, 900))
        );
        assert!(
            list.contains(&(1501, 901)),
            "nonstandard reported modes remain available"
        );
        assert!(!list.contains(&(1904, 1000)) && !list.contains(&(320, 200)));
        assert!(
            list.windows(2).all(|w| w[0] < w[1]),
            "sizes are sorted and unique"
        );
        assert!(fits(&list, (1280, 720)));
        assert!(fits(&list, (1000, 700)));
        assert!(!fits(&list, (1920, 1080)));
        assert!(fits(&[], (1920, 1080)));
    }
    #[test]
    fn common_window_sizes_do_not_depend_on_exclusive_monitor_modes() {
        let list = windowed_sizes([(1920, 1080), (1280, 720)], (1904, 1041));
        for size in [(1280, 1024), (1440, 960), (1440, 900), (1680, 720)] {
            assert!(list.contains(&size), "missing usable window size {size:?}");
        }
        let large = windowed_sizes([(2560, 1600)], (2544, 1561));
        assert!(large.contains(&(2048, 1536)), "QXGA fits this desktop");
        assert!(list.iter().all(|&(w, h)| w < 1904 && h < 1041));
    }
    #[test]
    fn activating_click_only_refocuses_the_game() {
        let t = Instant::now();
        let soon = t + Duration::from_millis(5);
        let mut f = FocusClick::default();
        f.gained(t);
        assert!(f.filter(MouseButton::Left, true, soon, true));
        assert!(f.filter(MouseButton::Left, false, soon, true));
        // Later clicks fire normally.
        assert!(!f.filter(MouseButton::Left, true, soon, true));
        assert!(!f.filter(MouseButton::Left, false, soon, true));
        // Alt+Tab back, then a deliberate click later, is not swallowed.
        f.gained(t);
        let late = t + FOCUS_CLICK_WINDOW + Duration::from_millis(1);
        assert!(!f.filter(MouseButton::Right, true, late, true));
        assert!(!f.filter(MouseButton::Right, false, late, true));
        // Clicking into a menu keeps the click.
        f.gained(t);
        assert!(!f.filter(MouseButton::Left, true, soon, false));
        assert!(!f.filter(MouseButton::Left, false, soon, false));
    }
    #[test]
    fn physical_key_mapping_preserves_numpad_and_platform_option() {
        assert_eq!(
            translate_key(KeyCode::Numpad8, Platform::Windows),
            Some(Key::Numpad(8))
        );
        assert_eq!(
            translate_key(KeyCode::Digit8, Platform::Windows),
            Some(Key::Digit(8))
        );
        assert_eq!(
            translate_key(KeyCode::AltLeft, Platform::MacOs),
            Some(Key::LOpt)
        );
        assert_eq!(
            translate_key(KeyCode::AltLeft, Platform::Linux),
            Some(Key::LAlt)
        );
        assert_eq!(
            translate_key(KeyCode::F24, Platform::Windows),
            Some(Key::F(24))
        );
        assert_eq!(translate_key(KeyCode::SuperLeft, Platform::Windows), None);
    }
    #[test]
    fn text_composition_filters_controls_shortcuts_but_allows_altgr() {
        assert_eq!(
            committed_chars("é好\r\n\t", Modifiers::NONE),
            vec!['é', '好']
        );
        assert!(
            committed_chars(
                "c",
                Modifiers {
                    ctrl: true,
                    ..Modifiers::NONE
                }
            )
            .is_empty()
        );
        assert_eq!(
            committed_chars(
                "@",
                Modifiers {
                    ctrl: true,
                    alt: true,
                    ..Modifiers::NONE
                }
            ),
            vec!['@']
        );
        assert_eq!(
            translate_modifiers(ModifiersState::SHIFT | ModifiersState::SUPER),
            Modifiers {
                shift: true,
                cmd: true,
                ..Modifiers::NONE
            }
        );
    }
    #[test]
    fn pixel_scroll_gestures_are_independent_of_display_density() {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let mut acc = 0.0;
            // Both the pinned Wayland and macOS adapters scale logical pixels
            // to physical pixels before emitting this exact winit event type.
            for _ in 0..4 {
                let pixel = winit::dpi::LogicalPosition::new(0.0, 40.0).to_physical(scale);
                assert_eq!(
                    wheel_delta_steps(&mut acc, MouseScrollDelta::PixelDelta(pixel), scale),
                    1.0,
                    "one logical gesture at display scale {scale}"
                );
            }
        }
    }
    #[test]
    fn pixel_scroll_keeps_fractional_units_across_density_changes_and_line_units() {
        let pixel = |logical, scale| {
            MouseScrollDelta::PixelDelta(
                winit::dpi::LogicalPosition::new(0.0, logical).to_physical(scale),
            )
        };
        let mut acc = 0.0;
        assert_eq!(wheel_delta_steps(&mut acc, pixel(12.0, 1.0), 1.0), 0.0);
        assert_eq!(wheel_delta_steps(&mut acc, pixel(28.0, 2.0), 2.0), 1.0);
        assert_eq!(acc, 0.0);
        assert_eq!(wheel_delta_steps(&mut acc, pixel(-20.0, 1.5), 1.5), 0.0);
        assert_eq!(wheel_delta_steps(&mut acc, pixel(-20.0, 2.0), 2.0), -1.0);
        assert_eq!(acc, 0.0);
        for scale in [1.0, 1.5, 2.0] {
            for line in [-2.0, -0.25, 0.25, 1.0] {
                assert_eq!(
                    wheel_delta_steps(&mut acc, MouseScrollDelta::LineDelta(0.0, line), scale),
                    line
                );
            }
        }
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(wheel_delta_steps(&mut acc, pixel(40.0, 1.0), scale), 0.0);
            assert_eq!(acc, 0.0);
        }
    }
    #[test]
    fn pixel_scroll_reaches_adjacent_paint_swatch_at_display_and_ui_scales() {
        use bri_ui::{
            api::{BindInput, ConnectionState, PaintDivision, Settings, UiUpdate},
            binds::Platform,
            models::hud::Outbox,
            ui::{Ui, UiConfig},
        };
        for display_scale in [1.0, 1.5, 2.0] {
            for ui_scale in [1.0, 1.5, 2.0] {
                let mut ui = Ui::new(
                    bri_ui::testing::screens_pack(),
                    UiConfig {
                        size: (1280, 960),
                        scale: Some(ui_scale),
                        platform: Platform::Linux,
                    },
                    Settings::default(),
                );
                ui.apply(UiUpdate::Connection(ConnectionState::InGame {
                    server_name: "Pixel paint wheel".into(),
                    max_players: 1,
                    local: true,
                    single_player: true,
                    admin: true,
                }));
                ui.core.binds.bind(BindInput::Wheel, "scrollInventory");
                ui.apply(UiUpdate::Colorset(vec![
                    PaintDivision {
                        name: "Warm".into(),
                        colors: vec![[1.0; 4]; 8],
                    },
                    PaintDivision {
                        name: "Cool".into(),
                        colors: vec![[0.5; 4]; 8],
                    },
                ]));
                ui.core.hud.use_spray_can(&mut Outbox::default());
                let row = ui.core.hud.paint_row;
                let before = ui.core.hud.paint_swatch;
                let count = ui.core.hud.paint_rows[row];
                let pixel = winit::dpi::LogicalPosition::new(0.0, 40.0).to_physical(display_scale);
                let steps =
                    wheel_delta_steps(&mut 0.0, MouseScrollDelta::PixelDelta(pixel), display_scale);
                ui.handle_input(InputEvent::Wheel { delta: steps });
                assert_eq!(ui.core.hud.paint_row, row);
                assert_eq!(
                    ui.core.hud.paint_swatch,
                    (before + count - 1) % count,
                    "display scale {display_scale}, UI scale {ui_scale}"
                );
            }
        }
    }
    #[test]
    fn high_resolution_wheel_accumulates_and_invalid_deltas_do_not_poison() {
        let mut acc = 0.0;
        assert_eq!(pixel_wheel_steps(&mut acc, 12.0), 0.0);
        assert_eq!(pixel_wheel_steps(&mut acc, 28.0), 1.0);
        assert_eq!(pixel_wheel_steps(&mut acc, f64::NAN), 0.0);
        assert_eq!(pixel_wheel_steps(&mut acc, -80.0), -2.0);
        assert_eq!(acc, 0.0);
    }
    #[test]
    fn unsupported_no_vsync_is_explicit() {
        assert!(present_mode(false, &[wgpu::PresentMode::Fifo]).is_err());
        assert_eq!(
            present_mode(true, &[wgpu::PresentMode::Fifo]).unwrap(),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            present_mode(
                false,
                &[wgpu::PresentMode::Fifo, wgpu::PresentMode::Immediate]
            )
            .unwrap(),
            wgpu::PresentMode::Immediate
        );
    }
}
