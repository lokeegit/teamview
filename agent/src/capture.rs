//! Screen capture with DXGI Desktop Duplication, converted to I420 (optionally downscaled)
//! for the H.264 encoder.

use anyhow::{Context, Result, anyhow, bail};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

/// Description of a monitor in virtual-desktop coordinates (physical pixels).
#[derive(Clone, Copy, Debug)]
pub struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

pub struct Capturer {
    _device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    dup: IDXGIOutputDuplication,
    staging: ID3D11Texture2D,
    pub monitor: MonitorRect,
}

/// Find the output that contains the virtual-desktop origin (the primary monitor).
fn find_primary() -> Result<(IDXGIAdapter1, IDXGIOutput1, RECT)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut fallback = None;
        let mut ai = 0;
        while let Ok(adapter) = factory.EnumAdapters1(ai) {
            let mut oi = 0;
            while let Ok(output) = adapter.EnumOutputs(oi) {
                let desc = output.GetDesc()?;
                if desc.AttachedToDesktop.as_bool() {
                    let r = desc.DesktopCoordinates;
                    let o1: IDXGIOutput1 = output.cast()?;
                    if r.left == 0 && r.top == 0 {
                        return Ok((adapter, o1, r));
                    }
                    if fallback.is_none() {
                        fallback = Some((adapter.clone(), o1, r));
                    }
                }
                oi += 1;
            }
            ai += 1;
        }
        fallback.ok_or_else(|| anyhow!("no monitor attached to the desktop"))
    }
}

impl Capturer {
    pub fn new() -> Result<Self> {
        unsafe {
            let (adapter, output, r) = find_primary()?;
            let mut device: Option<ID3D11Device> = None;
            let mut ctx: Option<ID3D11DeviceContext> = None;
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
            )
            .context("D3D11CreateDevice")?;
            let device = device.ok_or_else(|| anyhow!("no d3d device"))?;
            let ctx = ctx.ok_or_else(|| anyhow!("no d3d context"))?;
            let dup = output
                .DuplicateOutput(&device)
                .context("DuplicateOutput (is another app using desktop duplication, or is the session locked/secure desktop?)")?;
            let dd = dup.GetDesc();
            let (w, h) = (dd.ModeDesc.Width, dd.ModeDesc.Height);
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            Ok(Self {
                _device: device,
                ctx,
                dup,
                staging: staging.ok_or_else(|| anyhow!("no staging texture"))?,
                monitor: MonitorRect {
                    left: r.left,
                    top: r.top,
                    width: w as i32,
                    height: h as i32,
                },
            })
        }
    }

    /// Wait up to `timeout_ms` for a new frame. Returns Ok(true) if `out` was updated.
    /// Returns Err on ACCESS_LOST (mode change, desktop switch); the caller should recreate.
    pub fn next_frame(&mut self, timeout_ms: u32, out: &mut I420Frame) -> Result<bool> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res: Option<IDXGIResource> = None;
            if let Err(e) = self.dup.AcquireNextFrame(timeout_ms, &mut info, &mut res) {
                if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(false);
                }
                if e.code() == DXGI_ERROR_ACCESS_LOST {
                    bail!("desktop duplication access lost");
                }
                return Err(e.into());
            }
            // Pointer-only updates have LastPresentTime == 0: the image did not change.
            let changed = info.LastPresentTime != 0;
            if changed {
                if let Some(res) = res.as_ref() {
                    let tex: ID3D11Texture2D = res.cast()?;
                    self.ctx.CopyResource(&self.staging, &tex);
                }
            }
            self.dup.ReleaseFrame()?;
            if !changed {
                return Ok(false);
            }
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            let src = std::slice::from_raw_parts(
                mapped.pData as *const u8,
                pitch * self.monitor.height as usize,
            );
            out.fill_from_bgra(src, self.monitor.width as usize, self.monitor.height as usize, pitch);
            self.ctx.Unmap(&self.staging, 0);
            Ok(true)
        }
    }
}

/// Planar YUV 4:2:0 frame (BT.601 limited range), the native input of the encoder.
pub struct I420Frame {
    pub width: usize,
    pub height: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    xmap: Vec<usize>,
    ymap: Vec<usize>,
    src_dims: (usize, usize),
}

/// Pick output dimensions: keep aspect, fit within max_w x max_h, round to even.
pub fn scaled_dims(sw: usize, sh: usize, max_w: usize, max_h: usize) -> (usize, usize) {
    let scale = (max_w as f64 / sw as f64).min(max_h as f64 / sh as f64).min(1.0);
    let w = ((sw as f64 * scale) as usize) & !1;
    let h = ((sh as f64 * scale) as usize) & !1;
    (w.max(2), h.max(2))
}

impl I420Frame {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            y: vec![16; width * height],
            u: vec![128; width * height / 4],
            v: vec![128; width * height / 4],
            xmap: vec![],
            ymap: vec![],
            src_dims: (0, 0),
        }
    }

    fn ensure_maps(&mut self, sw: usize, sh: usize) {
        if self.src_dims == (sw, sh) {
            return;
        }
        self.src_dims = (sw, sh);
        // Map each destination pixel to the source pixel at its centre (nearest neighbour).
        self.xmap = (0..self.width)
            .map(|x| (((2 * x + 1) * sw) / (2 * self.width)).min(sw - 1) * 4)
            .collect();
        self.ymap = (0..self.height)
            .map(|y| (((2 * y + 1) * sh) / (2 * self.height)).min(sh - 1))
            .collect();
    }

    pub fn fill_from_bgra(&mut self, src: &[u8], sw: usize, sh: usize, pitch: usize) {
        self.ensure_maps(sw, sh);
        let w = self.width;
        let cw = w / 2;
        for cy in 0..self.height / 2 {
            let r0 = &src[self.ymap[2 * cy] * pitch..];
            let r1 = &src[self.ymap[2 * cy + 1] * pitch..];
            let (y0, rest) = self.y[2 * cy * w..].split_at_mut(w);
            let y1 = &mut rest[..w];
            let urow = &mut self.u[cy * cw..(cy + 1) * cw];
            let vrow = &mut self.v[cy * cw..(cy + 1) * cw];
            for cx in 0..cw {
                let (mut rs, mut gs, mut bs) = (0i32, 0i32, 0i32);
                for (dx, xo) in [(0usize, self.xmap[2 * cx]), (1, self.xmap[2 * cx + 1])] {
                    for (row, yrow) in [(r0, &mut *y0), (r1, &mut *y1)] {
                        let b = row[xo] as i32;
                        let g = row[xo + 1] as i32;
                        let r = row[xo + 2] as i32;
                        yrow[2 * cx + dx] = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
                        rs += r;
                        gs += g;
                        bs += b;
                    }
                }
                let (r, g, b) = (rs >> 2, gs >> 2, bs >> 2);
                urow[cx] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
                vrow[cx] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
            }
        }
    }
}
