//! YUV to RGBA.
//!
//! A phone's decoder hands back the picture in a YUV layout, not RGB, because
//! that is what the video is stored in and what the screen wants. egui wants
//! RGBA, so this is the one place that converts, and it is plain arithmetic on
//! bytes so it can be tested on a laptop.

/// The layouts MediaCodec produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Y, then U, then V, each a full plane of `stride x height` (I420).
    Planar,
    /// Y, then interleaved UV, one plane of `stride x height / 2` (NV12).
    SemiPlanar,
}

/// Android's `color-format` values that this backend understands.
pub fn layout_of(color_format: i32) -> Option<Layout> {
    match color_format {
        // COLOR_FormatYUV420Planar / PackedPlanar.
        19 | 20 => Some(Layout::Planar),
        // COLOR_FormatYUV420SemiPlanar / PackedSemiPlanar.
        21 | 39 => Some(Layout::SemiPlanar),
        // COLOR_FormatYUV420Flexible: the device picks the arrangement, and on
        // every phone this has been seen on it is NV12.
        2_135_033_992 => Some(Layout::SemiPlanar),
        _ => None,
    }
}

/// Convert one frame of `width x height` to RGBA.
///
/// `stride` and `slice_height` come from the decoder and are usually larger
/// than the picture: the extra columns and rows are padding and must be skipped
/// rather than shown as a smear along the right edge.
pub fn to_rgba(
    layout: Layout,
    data: &[u8],
    width: usize,
    height: usize,
    stride: usize,
    slice_height: usize,
    out: &mut Vec<u8>,
) {
    let stride = stride.max(width);
    let slice_height = slice_height.max(height);
    let luma_len = stride * slice_height;
    // The picture itself has to be there; the chroma planes are read with a
    // bounds check and fall back to neutral, so a short tail cannot panic.
    if data.len() < luma_len {
        return;
    }
    let chroma_stride = stride;

    out.clear();
    out.reserve(width * height * 4);

    for y in 0..height {
        let luma_row = y * stride;
        let chroma_row = y / 2;
        for x in 0..width {
            let luma = f32::from(data[luma_row + x]);
            let (u, v) = match layout {
                Layout::Planar => {
                    let plane = luma_len + chroma_row * (chroma_stride / 2) + x / 2;
                    let u = data.get(plane).copied().unwrap_or(128);
                    let v = data
                        .get(plane + luma_len / 4)
                        .copied()
                        .unwrap_or(128);
                    (u, v)
                }
                Layout::SemiPlanar => {
                    let plane = luma_len + chroma_row * chroma_stride + (x / 2) * 2;
                    let u = data.get(plane).copied().unwrap_or(128);
                    let v = data.get(plane + 1).copied().unwrap_or(128);
                    (u, v)
                }
            };
            let (r, g, b) = yuv_to_rgb(luma, u, v);
            out.extend_from_slice(&[r, g, b, 255]);
        }
    }
}

/// One pixel: the BT.601 conversion every Android decoder assumes.
fn yuv_to_rgb(y: f32, u: u8, v: u8) -> (u8, u8, u8) {
    let u = f32::from(u) - 128.0;
    let v = f32::from(v) - 128.0;
    let r = y + 1.402 * v;
    let g = y - 0.344_136 * u - 0.714_136 * v;
    let b = y + 1.772 * u;
    (clamp(r), clamp(g), clamp(b))
}

fn clamp(value: f32) -> u8 {
    value.clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grey_frame_comes_out_grey() {
        // 2x2, stride 2, slice height 2: all luma 128, chroma 128 = mid grey.
        let mut data = vec![128u8; 4];
        data.extend_from_slice(&[128, 128]);
        let mut out = Vec::new();
        to_rgba(Layout::Planar, &data, 2, 2, 2, 2, &mut out);
        assert_eq!(out.len(), 2 * 2 * 4);
        for pixel in out.chunks_exact(4) {
            assert_eq!(pixel, [128, 128, 128, 255]);
        }
    }

    #[test]
    fn padding_on_the_right_is_not_shown() {
        // 2 wide, stride 4: the last two columns of every row are junk.
        let mut data = vec![128u8; 4 * 2];
        data[2] = 255; // padding luma, must never reach the output
        data[3] = 255;
        data.extend_from_slice(&[128, 128, 128, 128]);
        let mut out = Vec::new();
        to_rgba(Layout::Planar, &data, 2, 2, 4, 2, &mut out);
        assert_eq!(out.len(), 2 * 2 * 4);
        for pixel in out.chunks_exact(4) {
            assert_eq!(pixel, [128, 128, 128, 255]);
        }
    }

    #[test]
    fn semi_planar_reads_the_interleaved_chroma() {
        // 2x2 NV12: luma 4 bytes, then U,V for one chroma row.
        let data = vec![80u8, 80, 80, 80, 90, 200];
        let mut out = Vec::new();
        to_rgba(Layout::SemiPlanar, &data, 2, 2, 2, 2, &mut out);
        assert_eq!(out.len(), 16);
        // The same colour for all four pixels, and not grey: chroma was read.
        assert_ne!(&out[0..3], &[80, 80, 80]);
        assert_eq!(&out[0..4], &out[12..16]);
    }

    #[test]
    fn an_unknown_layout_is_refused_rather_than_guessed() {
        assert_eq!(layout_of(21), Some(Layout::SemiPlanar));
        assert_eq!(layout_of(19), Some(Layout::Planar));
        assert_eq!(layout_of(7), None);
    }
}
