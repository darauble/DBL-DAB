//! Slideshow pictures (JPEG or PNG) to RGB rows for ShellSDR's pictures.

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// A picture: width, height and RGB bytes (3 per pixel).
pub struct Rgb {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

pub fn decode(mime: &str, bytes: &[u8]) -> Result<Rgb, String> {
    match mime {
        "image/jpeg" => jpeg(bytes),
        "image/png" => png(bytes),
        m => Err(format!("{m} pictures are not shown")),
    }
}

fn jpeg(bytes: &[u8]) -> Result<Rgb, String> {
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut d = JpegDecoder::new_with_options(bytes, opts);
    let data = d.decode().map_err(|e| format!("JPEG: {e:?}"))?;
    let info = d.info().ok_or("JPEG: no size")?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    if data.len() != (w * h * 3) as usize {
        return Err("JPEG: not RGB".into());
    }
    Ok(Rgb { width: w, height: h, data })
}

fn png(bytes: &[u8]) -> Result<Rgb, String> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().map_err(|e| format!("PNG: {e}"))?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).map_err(|e| format!("PNG: {e}"))?;
    let px = &buf[..info.buffer_size()];
    let data: Vec<u8> = match info.color_type {
        png::ColorType::Rgb => px.to_vec(),
        png::ColorType::Rgba => px.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g]).collect(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).flat_map(|p| [p[0], p[0], p[0]]).collect(),
        png::ColorType::Indexed => return Err("PNG: palette not expanded".into()),
    };
    Ok(Rgb { width: info.width, height: info.height, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_png_comes_out_as_rgb() {
        let mut v = Vec::new();
        {
            let mut e = png::Encoder::new(&mut v, 2, 1);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            let mut w = e.write_header().unwrap();
            w.write_image_data(&[255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        }
        let p = decode("image/png", &v).unwrap();
        assert_eq!((p.width, p.height), (2, 1));
        assert_eq!(p.data, vec![255, 0, 0, 0, 0, 255]);
        assert!(decode("image/gif", &v).is_err());
    }
}
