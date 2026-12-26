use super::*;

fn output(m: Monitor) -> Result<(IDXGIAdapter1, IDXGIOutput)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for a in 0.. {
            let adapter = factory.EnumAdapters1(a)?;
            for i in 0.. {
                let out = match adapter.EnumOutputs(i) {
                    Ok(out) => out,
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(e) => return Err(e),
                };
                let info = out.GetDesc()?;
                if info.AttachedToDesktop.as_bool()
                    && info.Monitor == m.handle
                    && info.DesktopCoordinates == m.bounds
                {
                    return Ok((adapter, out));
                }
            }
        }
        unreachable!()
    }
}

fn ticks() -> Result<i64> {
    unsafe {
        let mut n = 0;
        QueryPerformanceCounter(&mut n)?;
        Ok(n)
    }
}

impl Capture {
    // WGC requires a WinRT apartment on the calling thread.
    pub fn open(monitor: Monitor, method: Method) -> Result<Self> {
        let (w, h) = size(monitor.bounds)?;
        if matches!(method, Method::Gdi) {
            return Ok(Self {
                monitor,
                source: Source::Gdi,
            });
        }
        unsafe {
            let (adapter, out) = output(monitor)?;
            let (mut device, mut ctx) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
            let device = device.ok_or(E_FAIL)?;
            let ctx = ctx.ok_or(E_FAIL)?;
            let source = if matches!(method, Method::Duplication) {
                Source::Dup(out.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?, ctx)
            } else {
                if !GraphicsCaptureSession::IsSupported()? {
                    return Err(E_NOTIMPL.into());
                }
                let item: GraphicsCaptureItem =
                    factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?
                        .CreateForMonitor(monitor.handle)?;
                let s = item.Size()?;
                if (s.Width as u32, s.Height as u32) != (w, h) {
                    return Err(E_INVALIDARG.into());
                }
                let d: IDirect3DDevice =
                    CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
                let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                    &d,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    s,
                )?;
                let session = pool.CreateCaptureSession(&item)?;
                let _ = session.SetIsCursorCaptureEnabled(false);
                session.StartCapture()?;
                Source::Wgc(session, pool, ctx)
            };
            Ok(Self { monitor, source })
        }
    }

    // None denotes a deadline miss. Never return a queued pre-request GPU frame.
    pub fn capture(&mut self, timeout: Duration) -> Result<Option<Frame>> {
        let start = Instant::now();
        let bounds = self.monitor.bounds;
        let deadline = start.checked_add(timeout).ok_or(E_INVALIDARG)?;
        let frame = match &self.source {
            Source::Gdi => gdi(bounds, start)?,
            Source::Dup(dup, ctx) => unsafe {
                let since = ticks()?;
                loop {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return Ok(None);
                    }
                    let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                    let mut resource = None;
                    match dup.AcquireNextFrame(
                        remaining.as_millis().clamp(1, u32::MAX as u128 - 1) as u32,
                        &mut info,
                        &mut resource,
                    ) {
                        Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
                        other => other?,
                    }
                    if info.LastPresentTime < since || info.AccumulatedFrames == 0 {
                        dup.ReleaseFrame()?;
                        continue;
                    }
                    let result = (|| {
                        let texture = resource.ok_or(E_FAIL)?.cast::<ID3D11Texture2D>()?;
                        snapshot(
                            ctx,
                            &texture,
                            bounds,
                            dup.GetDesc().Rotation,
                            start,
                            deadline,
                        )
                    })();
                    dup.ReleaseFrame()?;
                    return result;
                }
            },
            Source::Wgc(_, pool, ctx) => unsafe {
                let mut hz = 0;
                QueryPerformanceFrequency(&mut hz)?;
                let since = ticks()? as i128 * 10_000_000 / hz as i128;
                loop {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                    let frame = match pool.TryGetNextFrame() {
                        Ok(f) => f,
                        Err(e) if e.code() == S_OK || e.code() == E_POINTER => {
                            std::thread::sleep(Duration::from_micros(500));
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    if frame.SystemRelativeTime()?.Duration as i128 <= since {
                        frame.Close()?;
                        continue;
                    }
                    let s = frame.ContentSize()?;
                    if (s.Width as u32, s.Height as u32) != size(bounds)? {
                        return Err(E_INVALIDARG.into());
                    }
                    let texture = frame
                        .Surface()?
                        .cast::<IDirect3DDxgiInterfaceAccess>()?
                        .GetInterface::<ID3D11Texture2D>()?;
                    let result = snapshot(
                        ctx,
                        &texture,
                        bounds,
                        DXGI_MODE_ROTATION_IDENTITY,
                        start,
                        deadline,
                    );
                    frame.Close()?;
                    return result;
                }
            },
        };
        Ok((Instant::now() <= deadline).then_some(frame))
    }
}

fn snapshot(
    ctx: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
    bounds: RECT,
    rotation: DXGI_MODE_ROTATION,
    start: Instant,
    deadline: Instant,
) -> Result<Option<Frame>> {
    unsafe {
        let (w, h) = size(bounds)?;
        let (w, h) = match rotation {
            DXGI_MODE_ROTATION_ROTATE90 | DXGI_MODE_ROTATION_ROTATE270 => (h, w),
            DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_ROTATE180 => (w, h),
            _ => return Err(E_NOTIMPL.into()),
        };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut desc);
        if (desc.Width, desc.Height, desc.Format) != (w, h, DXGI_FORMAT_B8G8R8A8_UNORM) {
            return Err(E_INVALIDARG.into());
        }
        let device = ctx.GetDevice()?;
        let owned = allocate(&device, w, h, false)?;
        let mut query = None;
        device.CreateQuery(
            &D3D11_QUERY_DESC {
                Query: D3D11_QUERY_EVENT,
                MiscFlags: 0,
            },
            Some(&mut query),
        )?;
        let query = query.ok_or(E_FAIL)?;
        ctx.CopyResource(&owned, texture);
        ctx.End(&query);
        ctx.Flush();
        let submitted = start.elapsed();
        loop {
            // windows-rs folds S_FALSE into Ok. Only the event payload signals completion.
            let mut done = 0u32;
            ctx.GetData(
                &query,
                Some((&mut done as *mut u32).cast()),
                4,
                D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
            )?;
            if Instant::now() > deadline {
                return Ok(None);
            }
            if done != 0 {
                break;
            }
            std::thread::yield_now();
        }
        Ok(Some(Frame {
            bounds,
            image: Image::Gpu(owned, ctx.clone(), rotation),
            submitted,
            ready: start.elapsed(),
        }))
    }
}
