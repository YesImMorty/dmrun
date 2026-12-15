//! Bound PNG metadata and scanline inflation before decoding a bitmap.

use std::borrow::Cow;

use anyhow::{ensure, Context, Result};
use flate2::{Decompress, FlushDecompress, Status};

use super::{Metadata, MAX_PNG_BYTES, MAX_PNG_DIMENSION, MAX_PNG_METADATA};

const MAX_PIXELS: usize = 64 << 20;

pub(super) fn inspect(bytes: &[u8], check_pixels: bool) -> Result<(usize, usize, Metadata)> {
    ensure!(bytes.len() <= MAX_PNG_BYTES, "PNG file too large");
    let (width, height) = lodepng::Decoder::new().inspect(bytes)?;
    ensure!(
        width > 0
            && height > 0
            && width <= MAX_PNG_DIMENSION
            && height <= MAX_PNG_DIMENSION
            && width <= MAX_PIXELS / height,
        "invalid PNG dimensions"
    );
    let mut remaining = MAX_PNG_METADATA;
    ensure!(
        bytes[26..28] == [0, 0],
        "invalid PNG compression or filter method"
    );
    let mut packed_pixels: Cow<'_, [u8]> = Cow::Borrowed(&[]);
    let mut saw_pixels = false;
    let mut desc = None;
    let mut palette = false;
    let mut ended = false;
    // inspect() checked the signature and IHDR. Check all remaining chunks.
    for chunk in lodepng::ChunksIter::new(&bytes[33..]) {
        let chunk = chunk?;
        ensure!(!ended && chunk.check_crc(), "invalid PNG chunk");
        let data = chunk.data();
        let name = chunk.name();
        match &name {
            b"PLTE" => {
                ensure!(
                    !palette
                        && !saw_pixels
                        && (3..=768).contains(&data.len())
                        && data.len() % 3 == 0,
                    "invalid PNG palette"
                );
                palette = true;
            }
            b"IDAT" => {
                saw_pixels = true;
                if check_pixels {
                    if packed_pixels.is_empty() {
                        packed_pixels = Cow::Borrowed(data);
                    } else {
                        packed_pixels.to_mut().extend_from_slice(data);
                    }
                }
            }
            b"IEND" => {
                ensure!(data.is_empty(), "invalid PNG end");
                ended = true;
            }
            b"zTXt" | b"iCCP" | b"iTXt" | b"tEXt" => {
                // Account for uncompressed keys, language tags and text, even
                // when the particular field is ignored by the DMI reader.
                let (key, value) = split_nul(data)?;
                ensure!((1..=79).contains(&key.len()), "invalid PNG keyword");
                let compressed = match &name {
                    b"zTXt" | b"iCCP" => Some(
                        value
                            .strip_prefix(&[0])
                            .context("invalid PNG compression")?,
                    ),
                    b"iTXt" => {
                        ensure!(
                            value.len() >= 2 && value[0] <= 1 && value[1] == 0,
                            "invalid PNG text flags"
                        );
                        let (_, translated) = split_nul(&value[2..])?;
                        let (_, text) = split_nul(translated)?;
                        (value[0] == 1).then_some(text)
                    }
                    _ => None,
                };
                let header_len = data.len() - compressed.map_or(0, |s| s.len());
                remaining = remaining
                    .checked_sub(header_len)
                    .context("PNG metadata too large")?;
                let dmi = key == b"Description"
                    && matches!(&name, b"tEXt" | b"zTXt")
                    && desc.is_none();
                if let Some(packed) = compressed {
                    let mut text = dmi.then(Vec::new);
                    remaining -= inflate_metadata(packed, remaining, text.as_mut())?;
                    if let Some(text) = text {
                        desc = Some(Cow::Owned(text));
                    }
                } else if dmi {
                    desc = Some(Cow::Borrowed(value));
                }
            }
            other => ensure!(other[0].is_ascii_lowercase(), "unknown critical PNG chunk"),
        }
    }
    ensure!(
        ended && (bytes[25] != 3 || palette),
        "missing PNG end or palette"
    );
    ensure!(saw_pixels, "missing PNG pixel data");
    let pixels = || validate_scanlines(width, height, &bytes[24..29], &packed_pixels);
    let description = || -> Result<Metadata> {
        match desc.as_deref() {
            Some(text) => Ok(Metadata::meta_from_str(std::str::from_utf8(text)?)?),
            None => {
                let mut meta = Metadata::meta_from_str("")?;
                (meta.width, meta.height) = (width as u32, height as u32);
                Ok(meta)
            }
        }
    };
    // Large animated sheets have independent scanline and state streams.
    // Finish both validations before allocating a bitmap, with the same
    // error precedence as the serial path for small or metadata-only reads.
    let meta = if check_pixels && packed_pixels.len() >= 32 * 1024
        && desc.as_ref().is_some_and(|d| d.len() >= 4096) {
        let (valid, meta) = rayon::join(pixels, description);
        valid?;
        meta?
    } else {
        if check_pixels { pixels()?; }
        description()?
    };
    Ok((width, height, meta))
}

fn inflate_metadata(packed: &[u8], limit: usize, text: Option<&mut Vec<u8>>) -> Result<usize> {
    // Reuse the zlib workspace across independent sheets on this worker.
    // Reset before every stream, including after a rejected previous chunk.
    thread_local! {
        static DECODER: std::cell::RefCell<Decompress> = std::cell::RefCell::new(Decompress::new(true));
    }
    DECODER.with_borrow_mut(|decoder| {
        decoder.reset(true);
        inflate_stream(decoder, packed, limit, text)
    })
}

fn inflate_stream(
    decoder: &mut Decompress,
    packed: &[u8],
    limit: usize,
    mut text: Option<&mut Vec<u8>>,
) -> Result<usize> {
    let mut buf = [0; 8192];
    loop {
        let input = decoder.total_in() as usize;
        let output = decoder.total_out() as usize;
        // Permit one overflow byte to distinguish an exact fit from a
        // longer stream. The decoder never grows the output Vec itself.
        let budget = limit - output + 1;
        let status = if let Some(text) = text.as_deref_mut() {
            if text.len() == text.capacity() {
                let grow = if output == 0 { (packed.len() * 8).clamp(1024, 8192) } else { output };
                text.reserve_exact(grow.min(budget));
            }
            decoder.decompress_vec(&packed[input..], text, FlushDecompress::None)?
        } else {
            let count = buf.len().min(budget);
            decoder.decompress(&packed[input..], &mut buf[..count], FlushDecompress::None)?
        };
        let end = decoder.total_out() as usize;
        ensure!(end <= limit, "inflated PNG metadata too large");
        if status == Status::StreamEnd {
            ensure!(
                decoder.total_in() as usize == packed.len(),
                "trailing PNG metadata data"
            );
            return Ok(end);
        }
        ensure!(
            end != output || decoder.total_in() as usize != input,
            "truncated PNG metadata"
        );
    }
}

/// Validate batches of complete filtered rows without materializing the image. All sample bytes are
/// valid filter inputs; expanding them into RGBA would cost 144 MiB just for
/// Nova's 6144 x 6144 station explosion. Adam7 starts a new row in each pass.
fn validate_scanlines(width: usize, height: usize, format: &[u8], packed: &[u8]) -> Result<()> {
    let channels = match format[1] {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => anyhow::bail!("invalid PNG color type"),
    };
    let bpp = channels * format[0] as usize;
    let passes: &[(usize, usize, usize, usize)] = if format[4] == 0 {
        &[(0, 0, 1, 1)]
    } else {
        &[
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ]
    };
    let mut z = Decompress::new(true);
    let mut batch = Vec::new();
    for &(x, y, dx, dy) in passes {
        if x >= width || y >= height {
            continue;
        }
        let len = 1 + ((width - x).div_ceil(dx) * bpp).div_ceil(8);
        let rows_per_batch = ((64 * 1024) / len).max(1);
        let mut rows_left = (height - y).div_ceil(dy);
        batch.resize(len * rows_left.min(rows_per_batch), 0);
        while rows_left > 0 {
            let rows = rows_left.min(rows_per_batch);
            let bytes = &mut batch[..rows * len];
            let mut filled = 0;
            while filled < bytes.len() {
                let input = z.total_in() as usize;
                let output = z.total_out();
                z.decompress(
                    &packed[input..],
                    &mut bytes[filled..],
                    FlushDecompress::None,
                )?;
                let n = (z.total_out() - output) as usize;
                ensure!(
                    n > 0 || z.total_in() as usize > input,
                    "truncated PNG scanline"
                );
                filled += n;
            }
            ensure!(
                bytes.chunks_exact(len).all(|row| row[0] <= 4),
                "invalid PNG row filter"
            );
            rows_left -= rows;
        }
    }
    let expected = z.total_out();
    let status = z.decompress(
        &packed[z.total_in() as usize..],
        &mut [0; 1],
        FlushDecompress::Finish,
    )?;
    ensure!(
        status == Status::StreamEnd
            && z.total_out() == expected
            && z.total_in() as usize == packed.len(),
        "invalid PNG pixel stream length"
    );
    Ok(())
}

fn split_nul(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let end = bytes
        .iter()
        .position(|&b| b == 0)
        .context("unterminated PNG field")?;
    Ok((&bytes[..end], &bytes[end + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn compressed_metadata_requires_a_complete_stream_within_budget() {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Compression::fast());
        z.write_all(b"Description").unwrap();
        let packed = z.finish().unwrap();
        let mut text = Vec::new();
        assert_eq!(inflate_metadata(&packed, 11, Some(&mut text)).unwrap(), 11);
        assert_eq!(text, b"Description");
        assert!(inflate_metadata(&packed, 10, None).is_err());
        assert!(inflate_metadata(&packed[..packed.len() - 1], 11, None).is_err());
    }

    #[test]
    fn scanline_batches_check_filters_at_boundaries_and_in_partial_batches() {
        use flate2::write::ZlibEncoder;
        let compress = |raw: &[u8]| {
            let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
            z.write_all(raw).unwrap();
            z.finish().unwrap()
        };
        let width = 256;
        let height = 135;
        let stride = 1 + width * 4;
        let mut raw = vec![0xff; height * stride];
        for (i, row) in raw.chunks_exact_mut(stride).enumerate() {
            row[0] = (i % 5) as u8;
        }
        let validate =
            |raw: &[u8]| validate_scanlines(width, height, &[8, 6, 0, 0, 0], &compress(raw));
        validate(&raw).unwrap();
        for i in [62, 63, 125, 126, height - 1] {
            raw[i * stride] = 5;
            assert!(validate(&raw).is_err());
            raw[i * stride] = 0;
        }
        assert!(validate(&raw[..raw.len() - 1]).is_err());
        raw.push(0);
        assert!(validate(&raw).is_err());

        // Each Adam7 pass has its own row stride and final short batch.
        let mut encoder = lodepng::Encoder::new();
        encoder.info_png_mut().interlace_method = 1;
        let pixels: Vec<_> = (0..width * height)
            .map(|n| lodepng::RGBA::new(n as u8, (n >> 8) as u8, 0, 255))
            .collect();
        let interlaced = encoder.encode(&pixels, width, height).unwrap();
        assert_eq!(interlaced[28], 1);
        inspect(&interlaced, true).unwrap();
    }

    #[test]
    fn scanlines_check_adam7_filters_and_exact_zlib_end() {
        // A 3x3 grayscale8 image has rows in passes 1, 4, 5, 6 and 7.
        let raw = [0, 2, 1, 1, 2, 0, 1, 3, 4, 4, 4, 0, 2, 3, 4];
        let encode = |data: &[u8]| {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Compression::fast());
            z.write_all(data).unwrap();
            z.finish().unwrap()
        };
        let png_format = [8, 0, 0, 0, 1];
        let valid = encode(&raw);
        validate_scanlines(3, 3, &png_format, &valid).unwrap();
        let mut bad = raw;
        bad[7] = 5;
        for packed in [
            encode(&bad),
            encode(&raw[..14]),
            encode(&[0; 16]),
            valid[..valid.len() - 1].to_vec(),
            [&valid[..], b"trailing"].concat(),
        ] {
            assert!(validate_scanlines(3, 3, &png_format, &packed).is_err());
        }
    }
}

#[cfg(test)]
mod description_tests {
    use super::*;
    use flate2::{write::ZlibEncoder, Compression};
    use std::io::Write;

    #[test]
    fn description_inflation_grows_within_budget_and_rejects_trailing_bytes() {
        let data = vec![b'a'; 70_000];
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&data).unwrap();
        let mut packed = encoder.finish().unwrap();
        let mut text = Vec::new();
        assert_eq!(inflate_metadata(&packed, data.len(), Some(&mut text)).unwrap(), data.len());
        assert_eq!(data, text);
        assert!(inflate_metadata(&packed, data.len() - 1, Some(&mut Vec::new())).is_err());
        packed.push(0);
        assert!(inflate_metadata(&packed, data.len(), Some(&mut Vec::new())).is_err());
    }

    #[test]
    fn plain_and_compressed_descriptions_agree_and_crc_is_checked() {
        let desc = b"# BEGIN DMI\nversion = 4.0\nwidth = 1\nheight = 1\nstate = \"icon\"\n# END DMI\n";
        let mut z = ZlibEncoder::new(b"Description\0\0".to_vec(), Compression::fast());
        z.write_all(desc).unwrap();
        let plain = [b"Description\0".as_slice(), desc].concat();
        for (key, data) in [(b"tEXt", plain), (b"zTXt", z.finish().unwrap())] {
            let mut encoder = lodepng::Encoder::new();
            encoder.info_png_mut().create_chunk(lodepng::ChunkPosition::IHDR, key, &data).unwrap();
            let pixel = lodepng::RGBA::new(1, 2, 3, 255);
            let mut bytes = encoder.encode(&[pixel], 1, 1).unwrap();
            let layout = Metadata::inspect_layout(&bytes).unwrap();
            assert_eq!(layout.states[0].name, "icon");
            assert_eq!(Metadata::inspect(&bytes).unwrap().2, layout);
            let at = bytes.windows(4).position(|s| s == b"IDAT").unwrap();
            bytes[at + 4] ^= 1;
            assert!(Metadata::inspect_layout(&bytes).is_err());
        }
    }
}
