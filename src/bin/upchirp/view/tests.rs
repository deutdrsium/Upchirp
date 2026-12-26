use super::*;

#[test]
fn hidden_burst_pixels_expiry_and_invalidation() -> Result<()> {
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            32,
            32,
            None,
            None,
            None,
            None,
        )?
    };
    let bounds = RECT {
        right: 32,
        bottom: 32,
        ..Default::default()
    };
    let frame = |channel: usize| -> Result<Shot> {
        let mut pixel = [0, 0, 0, 255];
        pixel[channel] = 255;
        let screens = vec![Image {
            bounds,
            pixels: pixel.repeat(32 * 32),
        }];
        let view = View::new(hwnd, bounds, &screens)?;
        view.draw_with(None, |target| unsafe {
            target.Flush(None, None)?;
            let src: ID3D11Texture2D = view.chain.GetBuffer(0)?;
            let device = view.device()?;
            let context = device.GetImmediateContext()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&mut desc);
            assert_eq!((desc.Width, desc.Height), (32, 32));
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.unwrap();
            context.CopyResource(&staging, &src);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let fresh = (0..32).all(|y| {
                let row = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                std::slice::from_raw_parts(row.cast::<[u8; 4]>(), 32)
                    .iter()
                    .all(|p| p[channel] > p[2 - channel])
            });
            context.Unmap(&staging, 0);
            assert!(fresh);
            Ok(())
        })?;
        Ok(Shot {
            screens,
            bounds,
            view,
            motion: false,
            settling: None,
            pressed: None,
            drag: None,
            windows: Vec::new(),
            picking: false,
            alt: false,
            selected: None,
            #[cfg(feature = "annotate")]
            editor: None,
            #[cfg(feature = "ocr")]
            review: None,
        })
    };
    for channel in [0, 2, 0, 2] {
        release(frame(channel)?);
    }
    let (deadline, weak) = IDLE.take().unwrap();
    RELEASE.take().unwrap().join().unwrap();
    assert!(weak.upgrade().is_none());
    IDLE.set(Some((deadline, weak)));
    let next = frame(0)?;
    let old_device = next.view.device()?;
    release(next);
    let (_, weak) = IDLE.take().unwrap();
    IDLE.set(Some((Instant::now(), weak)));
    let fresh = frame(2)?;
    assert_ne!(old_device, fresh.view.device()?);
    drop(old_device);
    release(fresh);
    let bad = Image {
        bounds,
        pixels: Vec::new(),
    };
    assert!(View::new(hwnd, bounds, &[bad]).is_err());
    assert!(IDLE.take().is_none());
    release(frame(2)?);
    let pending = IDLE.take().unwrap();
    let weak = pending.1.clone();
    IDLE.set(Some(pending));
    invalidate();
    assert!(IDLE.take().is_none());
    shutdown();
    assert!(weak.upgrade().is_none());
    assert!(RELEASE.take().is_none());
    unsafe { DestroyWindow(hwnd) }
}
