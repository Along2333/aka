//! Native Windows GDI screen and window-rect capture encoded as scaled PNG data URLs.
//! Uses `StretchBlt` (HALFTONE) to keep captures compact for multimodal LLM input.
use std::ffi::c_void;

const SM_CXSCREEN: i32 = 0;
const SM_CYSCREEN: i32 = 1;
const SRCCOPY: u32 = 0x00CC_0020;
const HALFTONE: i32 = 4;
const BI_RGB: u32 = 0;
const DIB_RGB_COLORS: u32 = 0;

#[repr(C)]
struct BitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

#[link(name = "user32")]
extern "system" {
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetDC(hwnd: *mut c_void) -> *mut c_void;
    fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn CreateCompatibleBitmap(hdc: *mut c_void, cx: i32, cy: i32) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
    fn DeleteObject(ho: *mut c_void) -> i32;
    fn SetStretchBltMode(hdc: *mut c_void, mode: i32) -> i32;
    fn StretchBlt(
        hdc_dest: *mut c_void,
        x_dest: i32,
        y_dest: i32,
        w_dest: i32,
        h_dest: i32,
        hdc_src: *mut c_void,
        x_src: i32,
        y_src: i32,
        w_src: i32,
        h_src: i32,
        rop: u32,
    ) -> i32;
    fn GetDIBits(
        hdc: *mut c_void,
        hbm: *mut c_void,
        start: u32,
        lines: u32,
        bits: *mut c_void,
        bmi: *mut BitmapInfo,
        usage: u32,
    ) -> i32;
}

pub fn encode_rgb_png_data_url(width: u32, height: u32, rgb: &[u8]) -> Result<String, String> {
    let mut png_bytes = Vec::with_capacity((width * height) as usize / 3);
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("png_header_failed: {e}"))?;
        writer
            .write_image_data(rgb)
            .map_err(|e| format!("png_encode_failed: {e}"))?;
    }
    Ok(format!("data:image/png;base64,{}", crate::b64_encode(&png_bytes)))
}

pub fn capture_rect_png_data_url(
    x: i32,
    y: i32,
    src_w: i32,
    src_h: i32,
    max_w: i32,
) -> Result<(u32, u32, String), String> {
    if src_w <= 1 || src_h <= 1 {
        return Err("invalid_capture_dimensions".into());
    }
    let (dst_w, dst_h) = if src_w > max_w {
        let h = ((src_h as f64) * (max_w as f64) / (src_w as f64)).round() as i32;
        (max_w, h.max(1))
    } else {
        (src_w, src_h)
    };

    let bgra = unsafe {
        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return Err("get_dc_failed".into());
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err("create_dc_failed".into());
        }
        let bmp = CreateCompatibleBitmap(screen_dc, dst_w, dst_h);
        if bmp.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err("create_bitmap_failed".into());
        }
        let old = SelectObject(mem_dc, bmp);
        SetStretchBltMode(mem_dc, HALFTONE);
        let blt_ok = StretchBlt(
            mem_dc, 0, 0, dst_w, dst_h, screen_dc, x, y, src_w, src_h, SRCCOPY,
        );

        let mut bmi = BitmapInfo {
            header: BitmapInfoHeader {
                bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                bi_width: dst_w,
                bi_height: -dst_h, // top-down DIB
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: BI_RGB,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            colors: [0],
        };
        let mut buf = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
        let lines = if blt_ok != 0 {
            GetDIBits(
                mem_dc,
                bmp,
                0,
                dst_h as u32,
                buf.as_mut_ptr() as *mut c_void,
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        SelectObject(mem_dc, old);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);

        if blt_ok == 0 || lines == 0 {
            return Err("capture_bits_failed".into());
        }
        buf
    };

    let mut rgb = Vec::with_capacity((dst_w as usize) * (dst_h as usize) * 3);
    for px in bgra.chunks_exact(4) {
        rgb.push(px[2]); // R
        rgb.push(px[1]); // G
        rgb.push(px[0]); // B
    }
    let url = encode_rgb_png_data_url(dst_w as u32, dst_h as u32, &rgb)?;
    Ok((dst_w as u32, dst_h as u32, url))
}

pub fn capture_primary_screen(max_w: i32) -> Result<(u32, u32, String), String> {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    capture_rect_png_data_url(0, 0, w, h, max_w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_rgb_png_produces_valid_data_url() {
        let rgb = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        let url = encode_rgb_png_data_url(2, 2, &rgb).unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
        assert!(url.len() > 60);
    }
}
