//! Two presented planes as one image: the console's display puts the second
//! (the interface) over the first (the scene), each scaled to the screen.
//! Grand Theft Auto VI presents so on Series S.
//!
//! From the codec-d/cool_fox fork (641835a4, 581b0cb9). Only with
//! `VICTORY_PLANES=1` ([`on`]); else the first plane is shown alone, as before.

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{PCSTR, s};

use crate::host::Host;

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=2, b0, visibility=SHADER_VISIBILITY_PIXEL), DescriptorTable(SRV(t0, numDescriptors=2), visibility=SHADER_VISIBILITY_PIXEL), StaticSampler(s0, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP)"
// The share of the output's width the interface fills (its aspect over the
// output's, `ui_band`): 0 leaves both planes full-frame exactly as before;
// below 1 the interface is kept at its own aspect in the middle and the
// scene alone shows beside it.
// no_bars above 0: the cutscene bars the interface draws (opaque black rows
// at its top and bottom, reaching both its sides, while the middle of the
// interface is not opaque black, so fades to black stay) are left out and
// the scene shows there (`cinema_bars_off`).
cbuffer Fit : register(b0) { float ui_fit; float no_bars; };
bool opaque_black(float4 c) { return c.a > 0.98 && max(c.r, max(c.g, c.b)) < 0.02; }
Texture2D<float4> scene : register(t0);
Texture2D<float4> over : register(t1);
SamplerState smooth_ : register(s0);
struct V { float4 at : SV_Position; float2 uv : TEXCOORD0; };
[RootSignature(RS)]
V vs(uint id : SV_VertexID) {
    V v;
    v.uv = float2((id << 1) & 2, id & 2);
    v.at = float4(v.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return v;
}
[RootSignature(RS)]
float4 ps(V v) : SV_Target {
    float4 s = scene.SampleLevel(smooth_, v.uv, 0);
    float2 ouv = v.uv;
    float inside = 1.0;
    if (ui_fit > 0.0 && ui_fit < 1.0) {
        // The centred ui_fit-wide band takes the interface's whole width;
        // outside it the plane reads as absent.
        ouv.x = (v.uv.x - 0.5) / ui_fit + 0.5;
        inside = (ouv.x >= 0.0 && ouv.x <= 1.0) ? 1.0 : 0.0;
    }
    float4 o = over.SampleLevel(smooth_, ouv, 0) * inside;
    if (no_bars > 0.0 && inside > 0.0 && (ouv.y < 0.2 || ouv.y > 0.8) && opaque_black(o)) {
        float4 l = over.SampleLevel(smooth_, float2(0.003, ouv.y), 0);
        float4 r = over.SampleLevel(smooth_, float2(0.997, ouv.y), 0);
        float4 c = over.SampleLevel(smooth_, float2(0.5, 0.5), 0);
        if (opaque_black(l) && opaque_black(r) && !opaque_black(c)) {
            o = float4(0, 0, 0, 0);
        }
    }
    return float4(saturate(o.rgb + s.rgb * (1 - saturate(o.a))), 1);
}
"#;

/// Whether a second presented plane is composed over the first
/// (`VICTORY_PLANES`; on by default, `0` turns it off). It acts only when
/// the title presents a second plane (the Series S profile does; Series X
/// presents one), so the default costs nothing elsewhere.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PLANES").is_none_or(|v| v != "0"))
}

/// The aspect the interface plane is kept at on a wider output
/// (`VICTORY_UI_LETTERBOX=16x9`, or a bare ratio; `0`, unset or anything
/// unparseable: none), read once. The runner sets `16x9` with the wide
/// display patch (`VICTORY_DISPLAY_WIDE`) unless it is set. Ported from
/// Kemerd/VIctory-NVIDIA-RT 3786a805 (`compose::ui_aspect`).
pub(crate) fn ui_aspect() -> Option<f32> {
    static ASPECT: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *ASPECT.get_or_init(|| {
        let aspect = std::env::var("VICTORY_UI_LETTERBOX").ok().and_then(|v| parse_aspect(&v));
        if let Some(aspect) = aspect {
            tracing::info!(aspect, "the interface plane is kept at this aspect in the middle of a wider output (VICTORY_UI_LETTERBOX)");
        }
        aspect
    })
}

/// Whether the cutscene bars the interface draws are left out of the
/// picture (the shader's `no_bars`): `VICTORY_CINEMA_BARS=1` keeps them,
/// `0` leaves them out on any output; unset, they are left out when the
/// interface is kept in a band (`banded`: 21:9 with `VICTORY_UI_LETTERBOX`),
/// where they stopped at the band's sides with the scene beside them (the
/// user's screenshot of 2026-12-05 04:30). Read once.
pub(crate) fn cinema_bars_off(banded: bool) -> bool {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        let asked = parse_bars(std::env::var("VICTORY_CINEMA_BARS").ok().as_deref());
        tracing::info!(?asked, "cutscene bars: Some(true) kept, Some(false) left out, None left out only in the 21:9 band (VICTORY_CINEMA_BARS)");
        asked
    });
    bars_off(asked, banded)
}

/// `VICTORY_CINEMA_BARS`: `1` keep (Some(true)), `0` leave out (Some(false)),
/// anything else as unset.
fn parse_bars(v: Option<&str>) -> Option<bool> {
    match v.map(str::trim) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

fn bars_off(asked: Option<bool>, banded: bool) -> bool {
    match asked {
        Some(keep) => !keep,
        None => banded,
    }
}

/// `16x9` or a bare ratio; a zero, negative, NaN or infinite one is none.
fn parse_aspect(v: &str) -> Option<f32> {
    let v = v.trim();
    let aspect = match v.split_once(['x', 'X']) {
        Some((w, h)) => w.trim().parse::<f32>().ok()? / h.trim().parse::<f32>().ok()?,
        None => v.parse::<f32>().ok()?,
    };
    (aspect.is_finite() && aspect > 0.0).then_some(aspect)
}

/// The pixels of a `width` x `height` output the interface fills when it is
/// kept at its aspect: (left, band width). `None` when no aspect is asked
/// for, or the output is not wider than it.
pub(crate) fn ui_band(width: u32, height: u32) -> Option<(u32, u32)> {
    band(ui_aspect()?, width, height)
}

/// The band maths on its own (rounded to whole pixels, centred); an output
/// no wider than the band has nothing to keep apart.
fn band(aspect: f32, width: u32, height: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 || !aspect.is_finite() || aspect <= 0.0 {
        return None;
    }
    let band = ((height as f32 * aspect).round() as u32).max(1);
    if band >= width {
        return None;
    }
    Some(((width - band) / 2, band))
}

/// The shader's `ui_fit` for an output: the band's share of the width, 0
/// (the original path) without one.
fn fit(band: Option<(u32, u32)>, width: u32) -> f32 {
    band.map_or(0.0, |(_, band)| band as f32 / width as f32)
}

pub(crate) struct Composer {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    views: Vec<ID3D12DescriptorHeap>,
    step: u32,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Composer {}
// SAFETY: as above.
unsafe impl Sync for Composer {}

fn compile(entry: PCSTR, target: PCSTR) -> windows::core::Result<ID3DBlob> {
    let mut code: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; the out pointer is
    // ours.
    unsafe {
        D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("compose"),
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            None,
        )?;
    }
    code.ok_or_else(windows::core::Error::empty)
}

impl Composer {
    pub(crate) fn new(host: &Host, format: DXGI_FORMAT) -> windows::core::Result<Self> {
        let (vs, ps) = (
            compile(s!("vs"), s!("vs_5_1"))?,
            compile(s!("ps"), s!("ps_5_1"))?,
        );
        // SAFETY: the blobs' own bytes, alive through the calls.
        unsafe {
            let bytes = |b: &ID3DBlob| {
                std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())
            };
            let device = &host.device;
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes(&vs))?;
            let code = |b: &ID3DBlob| D3D12_SHADER_BYTECODE {
                pShaderBytecode: b.GetBufferPointer(),
                BytecodeLength: b.GetBufferSize(),
            };
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                VS: code(&vs),
                PS: code(&ps),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                ..Default::default()
            };
            desc.RTVFormats[0] = format;
            desc.BlendState.RenderTarget[0].RenderTargetWriteMask =
                D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let pso = device.CreateGraphicsPipelineState(&desc)?;
            Ok(Composer {
                root,
                pso,
                views: Vec::new(),
                step: device
                    .GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV),
            })
        }
    }

    /// Each presenter command-list slot owns its own pair of SRVs. The swap
    /// chain may have several outstanding presents; the slot is selected by
    /// the completion fence, and its descriptors are only overwritten on reuse.
    pub(crate) fn record(
        &mut self,
        host: &Host,
        slot: usize,
        list: &ID3D12GraphicsCommandList,
        planes: [(&ID3D12Resource, DXGI_FORMAT); 2],
        back: &ID3D12Resource,
        (width, height): (u32, u32),
    ) -> windows::core::Result<()> {
        // The interface's band on this output (`VICTORY_UI_LETTERBOX`), 0
        // to leave the shader on its original path.
        let fit = fit(ui_band(width, height), width);
        self.record_fitted(host, slot, list, planes, back, (width, height), fit)
    }

    /// [`Self::record`] with the interface's share of the width given.
    #[allow(clippy::too_many_arguments)]
    fn record_fitted(
        &mut self,
        host: &Host,
        slot: usize,
        list: &ID3D12GraphicsCommandList,
        planes: [(&ID3D12Resource, DXGI_FORMAT); 2],
        back: &ID3D12Resource,
        (width, height): (u32, u32),
        fit: f32,
    ) -> windows::core::Result<()> {
        while self.views.len() <= slot {
            let heap = unsafe {
                host.device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: 2,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })?
            };
            self.views.push(heap);
        }
        let views = &self.views[slot];
        // SAFETY: an open list; the views are made in slots no frame in flight
        // reads; live textures.
        unsafe {
            let (cpu, gpu) = (
                views.GetCPUDescriptorHandleForHeapStart(),
                views.GetGPUDescriptorHandleForHeapStart(),
            );
            for (i, plane) in planes.iter().enumerate() {
                let at = D3D12_CPU_DESCRIPTOR_HANDLE {
                    ptr: cpu.ptr + (i * self.step as usize),
                };
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: plane.1,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV {
                            MipLevels: 1,
                            ..Default::default()
                        },
                    },
                };
                host.device
                    .CreateShaderResourceView(Some(plane.0), Some(&desc), at);
            }
            let rtv = host.rtv(Some(back), None);
            list.OMSetRenderTargets(1, Some(&rtv), false, None);
            list.SetDescriptorHeaps(&[Some(views.clone())]);
            list.SetGraphicsRootSignature(&self.root);
            list.SetPipelineState(&self.pso);
            list.SetGraphicsRoot32BitConstant(0, fit.to_bits(), 0);
            let no_bars: f32 = if cinema_bars_off(fit > 0.0) { 1.0 } else { 0.0 };
            list.SetGraphicsRoot32BitConstant(0, no_bars.to_bits(), 1);
            list.SetGraphicsRootDescriptorTable(1, gpu);
            list.IASetPrimitiveTopology(
                windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            );
            list.RSSetViewports(&[D3D12_VIEWPORT {
                Width: width as f32,
                Height: height as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]);
            list.RSSetScissorRects(&[windows::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            }]);
            list.DrawInstanced(3, 1, 0, 0);
        }
        Ok(())
    }
}

/// Select a legal float-sampled view of a display plane, preserving a typed
/// resource's format. Typeless resources use the corresponding display type.
pub(crate) fn view(d: &D3D12_RESOURCE_DESC) -> Option<DXGI_FORMAT> {
    if d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || d.DepthOrArraySize != 1
        || d.SampleDesc.Count != 1
        || d.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
    {
        return None;
    }
    match d.Format.0 {
        9 => Some(DXGI_FORMAT_R16G16B16A16_FLOAT),
        23 => Some(DXGI_FORMAT_R10G10B10A2_UNORM),
        27 => Some(DXGI_FORMAT_R8G8B8A8_UNORM),
        90 => Some(DXGI_FORMAT_B8G8R8A8_UNORM),
        10 | 11 | 13 | 24 | 26 | 28 | 29 | 31 | 67 | 87 | 91 => Some(d.Format),
        _ => None,
    }
}

#[cfg(all(test, feature = "diagnostics"))]
mod tests {
    use super::*;

    #[test]
    fn composes_scaled_premultiplied_plane_on_gpu() {
        let Some(host) = crate::host::host() else {
            eprintln!("skipping display-plane readback: no D3D12 device");
            return;
        };
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let mut compositor = Composer::new(host, format).unwrap();
        let list = host.new_list().unwrap();
        let texture = |width: u64| -> ID3D12Resource {
            let mut resource = None;
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: width,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            unsafe {
                host.device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES {
                            Type: D3D12_HEAP_TYPE_DEFAULT,
                            ..Default::default()
                        },
                        D3D12_HEAP_FLAG_NONE,
                        &desc,
                        D3D12_RESOURCE_STATE_RENDER_TARGET,
                        None,
                        &mut resource,
                    )
                    .unwrap()
            };
            resource.unwrap()
        };
        // A half-red base at one resolution. The overlay at output resolution
        // contains transparent, half-opaque green and fully opaque blue pixels.
        let base = texture(1);
        let overlay = texture(3);
        let output = texture(3);
        let target = D3D12_RESOURCE_STATE_RENDER_TARGET;
        let read = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        let cmds = &list.list;
        unsafe {
            cmds.ClearRenderTargetView(host.rtv(Some(&base), None), &[0.5, 0.0, 0.0, 1.0], None);
            let overlay_rtv = host.rtv(Some(&overlay), None);
            let colors = [
                [0.0, 0.0, 0.0, 0.0],
                [0.0, 0.5, 0.0, 0.5],
                [0.0, 0.0, 1.0, 1.0],
            ];
            for (i, color) in colors.iter().enumerate() {
                let rect = windows::Win32::Foundation::RECT {
                    left: i as i32,
                    right: i as i32 + 1,
                    top: 0,
                    bottom: 1,
                };
                cmds.ClearRenderTargetView(overlay_rtv, color, Some(&[rect]));
            }
            cmds.ResourceBarrier(&[
                crate::host::transition(&base, target, read),
                crate::host::transition(&overlay, target, read),
            ]);
            compositor
                .record(
                    host,
                    0,
                    cmds,
                    [(&base, format), (&overlay, format)],
                    &output,
                    (3, 1),
                )
                .unwrap();
            cmds.ResourceBarrier(&[crate::host::transition(
                &output,
                target,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            let (buffer, footprint) =
                crate::capture::read_back(&host.device, cmds, &output).unwrap();
            list.close();
            host.execute(&[&list]);
            host.device.GetDeviceRemovedReason().unwrap();
            let mut mapped = std::ptr::null_mut();
            buffer.Map(0, None, Some(&mut mapped)).unwrap();
            let start = mapped.cast::<u8>().add(footprint.Offset as usize);
            let pixels: [u8; 12] = std::slice::from_raw_parts(start, 12).try_into().unwrap();
            buffer.Unmap(0, None);
            for (actual, expected) in pixels
                .iter()
                .zip([128, 0, 0, 255, 64, 128, 0, 255, 0, 0, 255, 255])
            {
                assert!(
                    actual.abs_diff(expected) <= 1,
                    "unexpected composite {pixels:?}"
                );
            }
            eprintln!("D3D12 display-plane readback RGBA: {pixels:?}");
        }
    }

    /// The wide display's band: on a 4x1 output with `ui_fit` 0.5 the
    /// interface (opaque blue) fills the middle two pixels and the scene
    /// (half red) alone the outer two.
    #[test]
    fn keeps_the_interface_in_the_middle_band_on_gpu() {
        let Some(host) = crate::host::host() else {
            eprintln!("skipping display-plane band readback: no D3D12 device");
            return;
        };
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let mut compositor = Composer::new(host, format).unwrap();
        let list = host.new_list().unwrap();
        let texture = |width: u64| -> ID3D12Resource {
            let mut resource = None;
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: width,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            unsafe {
                host.device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &desc,
                        D3D12_RESOURCE_STATE_RENDER_TARGET,
                        None,
                        &mut resource,
                    )
                    .unwrap()
            };
            resource.unwrap()
        };
        let (base, overlay, output) = (texture(1), texture(2), texture(4));
        let target = D3D12_RESOURCE_STATE_RENDER_TARGET;
        let read = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        let cmds = &list.list;
        unsafe {
            cmds.ClearRenderTargetView(host.rtv(Some(&base), None), &[0.5, 0.0, 0.0, 1.0], None);
            cmds.ClearRenderTargetView(host.rtv(Some(&overlay), None), &[0.0, 0.0, 1.0, 1.0], None);
            cmds.ResourceBarrier(&[
                crate::host::transition(&base, target, read),
                crate::host::transition(&overlay, target, read),
            ]);
            compositor
                .record_fitted(host, 0, cmds, [(&base, format), (&overlay, format)], &output, (4, 1), 0.5)
                .unwrap();
            cmds.ResourceBarrier(&[crate::host::transition(&output, target, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            let (buffer, footprint) = crate::capture::read_back(&host.device, cmds, &output).unwrap();
            list.close();
            host.execute(&[&list]);
            host.device.GetDeviceRemovedReason().unwrap();
            let mut mapped = std::ptr::null_mut();
            buffer.Map(0, None, Some(&mut mapped)).unwrap();
            let start = mapped.cast::<u8>().add(footprint.Offset as usize);
            let pixels: [u8; 16] = std::slice::from_raw_parts(start, 16).try_into().unwrap();
            buffer.Unmap(0, None);
            let red = [128, 0, 0, 255];
            let blue = [0, 0, 255, 255];
            let expected: Vec<u8> = [red, blue, blue, red].concat();
            for (actual, expected) in pixels.iter().zip(expected) {
                assert!(actual.abs_diff(expected) <= 1, "unexpected band composite {pixels:?}");
            }
            eprintln!("D3D12 display-plane band readback RGBA: {pixels:?}");
        }
    }
}

#[cfg(test)]
mod band_tests {
    use super::{band, bars_off, fit, parse_aspect, parse_bars};

    const WIDE: f32 = 16.0 / 9.0;

    #[test]
    fn centres_the_interface_on_a_wider_output() {
        assert_eq!(band(WIDE, 3440, 1440), Some((440, 2560)));
        assert_eq!(band(WIDE, 5120, 1440), Some((1280, 2560)));
        assert!((fit(band(WIDE, 3440, 1440), 3440) - 2560.0 / 3440.0).abs() < 1e-6);
    }

    #[test]
    fn leaves_a_16_9_output_alone() {
        assert_eq!(band(WIDE, 2560, 1440), None);
        assert_eq!(band(WIDE, 1920, 1440), None);
        assert_eq!(fit(band(WIDE, 2560, 1440), 2560), 0.0);
        assert_eq!(fit(None, 3440), 0.0);
    }

    #[test]
    fn the_cutscene_bars_go_in_the_band_unless_asked() {
        assert_eq!(parse_bars(None), None);
        assert_eq!(parse_bars(Some(" 1 ")), Some(true));
        assert_eq!(parse_bars(Some("0")), Some(false));
        assert_eq!(parse_bars(Some("yes")), None);
        assert!(bars_off(None, true));
        assert!(!bars_off(None, false));
        assert!(!bars_off(Some(true), true));
        assert!(bars_off(Some(false), false));
    }

    #[test]
    fn reads_the_letterbox_switch() {
        assert_eq!(parse_aspect("16x9"), Some(WIDE));
        assert_eq!(parse_aspect(" 16 X 9 "), Some(WIDE));
        assert_eq!(parse_aspect("1.7778"), Some(1.7778));
        for none in ["0", "", "-1", "16x0", "nan", "wide"] {
            assert_eq!(parse_aspect(none), None, "{none}");
        }
        assert_eq!(band(0.0, 3440, 1440), None);
        assert_eq!(band(f32::NAN, 3440, 1440), None);
        assert_eq!(band(WIDE, 0, 1440), None);
    }
}
