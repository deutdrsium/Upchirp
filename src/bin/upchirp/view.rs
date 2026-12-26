use super::*;
use std::{
    sync::{Arc, Weak},
    thread,
};
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    Direct3D::D3D_DRIVER_TYPE_HARDWARE,
    Direct3D11::*,
    Dxgi::{Common::*, *},
};

#[cfg(test)]
mod tests;
#[path = "ui/mod.rs"]
pub mod ui;

thread_local! {
    static IDLE: Cell<Option<(Instant, Weak<ID3D11Device>)>> = const { Cell::new(None) };
    static RELEASE: Cell<Option<thread::JoinHandle<()>>> = const { Cell::new(None) };
    static INVALID: Cell<bool> = const { Cell::new(false) };
}

fn wake_release() {
    if let Some(worker) = RELEASE.take() {
        worker.thread().unpark();
        RELEASE.set(Some(worker));
    }
}

pub fn invalidate() {
    INVALID.set(true);
    IDLE.take();
    wake_release();
}

pub fn shutdown() {
    invalidate();
    if let Some(worker) = RELEASE.take() {
        let _ = worker.join();
    }
}

fn clear(device: &ID3D11Device) -> Result<()> {
    unsafe {
        let context = device.GetImmediateContext()?;
        context.ClearState();
        context.Flush();
        device.GetDeviceRemovedReason()
    }
}

pub fn release(shot: Shot) {
    let device = shot.view.device();
    drop(shot);
    let Ok(device) = device else { return };
    if clear(&device).is_err() || INVALID.get() {
        return;
    }
    let deadline = Instant::now() + Duration::from_millis(1500);
    let device = Arc::new(device);
    let weak = Arc::downgrade(&device);
    if let Ok(worker) = thread::Builder::new().spawn(move || {
        thread::park_timeout(deadline.saturating_duration_since(Instant::now()));
        drop(device);
    }) {
        RELEASE.set(Some(worker));
        IDLE.set(Some((deadline, weak)));
    }
}

pub struct View {
    target: ID2D1RenderTarget,
    chain: IDXGISwapChain1,
    images: Vec<(ID2D1Bitmap, D2D_RECT_F)>,
    pub ui: ui::State,
    painter: ui::Painter,
    bounds: RECT,
}

fn local(r: RECT, b: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: (r.left - b.left) as f32,
        top: (r.top - b.top) as f32,
        right: (r.right - b.left) as f32,
        bottom: (r.bottom - b.top) as f32,
    }
}

impl View {
    pub fn device(&self) -> Result<ID3D11Device> {
        unsafe { self.chain.GetDevice() }
    }

    pub fn new(hwnd: HWND, bounds: RECT, screens: &[Image]) -> Result<Self> {
        INVALID.set(false);
        let device = IDLE
            .take()
            .filter(|(deadline, _)| Instant::now() < *deadline)
            .and_then(|(_, weak)| weak.upgrade());
        wake_release();
        if let Some(device) = device {
            if let Ok(view) = Self::create(hwnd, bounds, screens, &device, true) {
                return Ok(view);
            }
            let _ = clear(&device);
        }
        unsafe {
            let mut device = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let device = device.ok_or(E_FAIL)?;
            Self::create(hwnd, bounds, screens, &device, false).inspect_err(|_| {
                let _ = clear(&device);
            })
        }
    }

    fn create(
        hwnd: HWND,
        bounds: RECT,
        screens: &[Image],
        device: &ID3D11Device,
        reused: bool,
    ) -> Result<Self> {
        let (w, h) = dimensions(bounds)?;
        unsafe {
            let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            if reused {
                device.GetDeviceRemovedReason()?;
                if !factory.IsCurrent().as_bool()
                    || factory.EnumAdapters(0)?.GetDesc()?.AdapterLuid
                        != adapter.GetDesc()?.AdapterLuid
                {
                    return Err(E_FAIL.into());
                }
            }
            let format = DXGI_FORMAT_B8G8R8A8_UNORM;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w as u32,
                Height: h as u32,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                ..Default::default()
            };
            let chain = factory.CreateSwapChainForHwnd(device, hwnd, &desc, None, None)?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let pixel_format = D2D1_PIXEL_FORMAT {
                format,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            };
            let surface: IDXGISurface = chain.GetBuffer(0)?;
            let target = d2d.CreateDxgiSurfaceRenderTarget(
                &surface,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: pixel_format,
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                },
            )?;
            let mut images = Vec::new();
            for screen in screens {
                let (w, h) = dimensions(screen.bounds)?;
                if screen.pixels.len() != w * h * 4 {
                    return Err(E_INVALIDARG.into());
                }
                let image = target.CreateBitmap(
                    D2D_SIZE_U {
                        width: w as u32,
                        height: h as u32,
                    },
                    Some(screen.pixels.as_ptr().cast()),
                    w as u32 * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: pixel_format,
                        dpiX: 96.,
                        dpiY: 96.,
                    },
                )?;
                images.push((image, local(screen.bounds, bounds)));
            }
            let painter = ui::Painter::new(&target)?;
            Ok(Self {
                target,
                chain,
                images,
                ui: ui::State::default(),
                painter,
                bounds,
            })
        }
    }

    pub fn draw(&self, selection: Option<RECT>) -> Result<()> {
        self.draw_with(selection, |_| Ok(()))
    }

    pub fn draw_with(
        &self,
        selection: Option<RECT>,
        content: impl FnOnce(&ID2D1RenderTarget) -> Result<()>,
    ) -> Result<()> {
        unsafe {
            let t = &self.target;
            t.BeginDraw();
            t.Clear(Some(&D2D1_COLOR_F {
                a: 1.,
                ..Default::default()
            }));
            for (bitmap, r) in &self.images {
                t.DrawBitmap(
                    bitmap,
                    Some(r),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    None,
                );
            }
            let result = self.overlay(selection, content);
            t.EndDraw(None, None)?;
            result?;
            // Present queues the result. It does not timestamp scan-out.
            self.chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    pub fn layout(&self, selection: RECT) -> (ui::Layout, u32) {
        use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
        unsafe {
            let monitor = if self.ui.phase == ui::Phase::Dragging {
                MonitorFromPoint(self.ui.pointer, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromRect(&selection, MONITOR_DEFAULTTONEAREST)
            };
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let bounds = if GetMonitorInfoW(monitor, &mut info).as_bool() {
                info.rcMonitor
            } else {
                self.bounds
            };
            let (mut dpi, mut y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
            (self.ui.layout(selection, bounds, dpi), dpi)
        }
    }

    fn overlay(
        &self,
        selection: Option<RECT>,
        content: impl FnOnce(&ID2D1RenderTarget) -> Result<()>,
    ) -> Result<()> {
        let (layout, dpi) = selection.map(|r| self.layout(r)).unwrap_or_default();
        self.painter.dim(
            &self.ui,
            local(self.bounds, self.bounds),
            selection.map(|r| local(r, self.bounds)),
            dpi,
        );
        content(&self.target)?;
        if let Some(r) = selection {
            self.painter
                .foreground(&self.ui, r, self.bounds, dpi, &layout, &self.images)?;
        }
        Ok(())
    }
}
