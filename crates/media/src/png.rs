//! PNG reading and writing, with the zlib inflater it needs. Reading handles every colour type and bit
//! depth except interlaced images; writing uses stored blocks (valid, lossless, not small) `[A]`.

use crate::contract::{MediaError, Raster};

fn decode_err(msg: &str) -> MediaError {
    MediaError::Decode(msg.to_string())
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
    count: u32,
}

impl<'a> Bits<'a> {
    fn need(&mut self, n: u32) -> Result<(), MediaError> {
        while self.count < n {
            let b = *self.data.get(self.pos).ok_or_else(|| decode_err("truncated deflate data"))?;
            self.pos += 1;
            self.bit |= u32::from(b) << self.count;
            self.count += 8;
        }
        Ok(())
    }

    fn take(&mut self, n: u32) -> Result<u32, MediaError> {
        if n == 0 {
            return Ok(0);
        }
        self.need(n)?;
        let v = self.bit & ((1u32 << n) - 1);
        self.bit >>= n;
        self.count -= n;
        Ok(v)
    }

    fn align(&mut self) {
        self.bit = 0;
        self.count = 0;
    }
}

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Huffman {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[usize::from(l)] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0u16; 16];
        for i in 1..16 {
            offsets[i] = offsets[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[usize::from(offsets[usize::from(l)])] = sym as u16;
                offsets[usize::from(l)] += 1;
            }
        }
        Huffman { counts, symbols }
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, MediaError> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= bits.take(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(decode_err("bad Huffman code"))
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];

fn inflate_codes(bits: &mut Bits<'_>, out: &mut Vec<u8>, lit: &Huffman, dist: &Huffman) -> Result<(), MediaError> {
    loop {
        let sym = lit.decode(bits)?;
        match sym {
            0..=255 => out.push(sym as u8),
            256 => return Ok(()),
            257..=285 => {
                let i = usize::from(sym - 257);
                let len = usize::from(LEN_BASE[i]) + bits.take(u32::from(LEN_EXTRA[i]))? as usize;
                let d = usize::from(dist.decode(bits)?);
                if d >= 30 {
                    return Err(decode_err("bad distance code"));
                }
                let distance = usize::from(DIST_BASE[d]) + bits.take(u32::from(DIST_EXTRA[d]))? as usize;
                if distance > out.len() {
                    return Err(decode_err("distance too far back"));
                }
                for _ in 0..len {
                    out.push(out[out.len() - distance]);
                }
            }
            _ => return Err(decode_err("bad literal code")),
        }
        if out.len() > 1 << 30 {
            return Err(decode_err("the image is too large"));
        }
    }
}

/// Inflate a raw deflate stream.
fn inflate(data: &[u8]) -> Result<Vec<u8>, MediaError> {
    let mut bits = Bits {
        data,
        pos: 0,
        bit: 0,
        count: 0,
    };
    let mut out = Vec::new();
    loop {
        let last = bits.take(1)?;
        match bits.take(2)? {
            0 => {
                bits.align();
                let p = bits.pos;
                let header = data.get(p..p + 4).ok_or_else(|| decode_err("truncated stored block"))?;
                let len = usize::from(u16::from_le_bytes([header[0], header[1]]));
                let body = data.get(p + 4..p + 4 + len).ok_or_else(|| decode_err("truncated stored block"))?;
                out.extend_from_slice(body);
                bits.pos = p + 4 + len;
            }
            1 => {
                let mut l = [0u8; 288];
                for (i, v) in l.iter_mut().enumerate() {
                    *v = match i {
                        0..=143 => 8,
                        144..=255 => 9,
                        256..=279 => 7,
                        _ => 8,
                    };
                }
                inflate_codes(&mut bits, &mut out, &Huffman::new(&l), &Huffman::new(&[5u8; 30]))?;
            }
            2 => {
                let nlen = bits.take(5)? as usize + 257;
                let ndist = bits.take(5)? as usize + 1;
                let ncode = bits.take(4)? as usize + 4;
                const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                let mut cl = [0u8; 19];
                for &o in ORDER.iter().take(ncode) {
                    cl[o] = bits.take(3)? as u8;
                }
                let clh = Huffman::new(&cl);
                let mut lengths = vec![0u8; nlen + ndist];
                let mut i = 0;
                while i < nlen + ndist {
                    let sym = clh.decode(&mut bits)?;
                    if sym < 16 {
                        lengths[i] = sym as u8;
                        i += 1;
                    } else {
                        let (value, repeat) = match sym {
                            16 => {
                                if i == 0 {
                                    return Err(decode_err("bad repeat"));
                                }
                                (lengths[i - 1], 3 + bits.take(2)? as usize)
                            }
                            17 => (0, 3 + bits.take(3)? as usize),
                            _ => (0, 11 + bits.take(7)? as usize),
                        };
                        if i + repeat > nlen + ndist {
                            return Err(decode_err("bad repeat"));
                        }
                        for _ in 0..repeat {
                            lengths[i] = value;
                            i += 1;
                        }
                    }
                }
                let lit = Huffman::new(&lengths[..nlen]);
                let dist = Huffman::new(&lengths[nlen..]);
                inflate_codes(&mut bits, &mut out, &lit, &dist)?;
            }
            _ => return Err(decode_err("bad block type")),
        }
        if last == 1 {
            return Ok(out);
        }
    }
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Size from the IHDR of a PNG, without decoding.
pub(crate) fn header_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    Some((
        u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
        u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
    ))
}

/// Decode a PNG to RGBA.
pub(crate) fn decode(bytes: &[u8]) -> Result<Raster, MediaError> {
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(decode_err("not a PNG"));
    }
    let mut pos = 8;
    let mut header: Option<(u32, u32, u8, u8, u8)> = None;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let body = bytes
            .get(pos + 8..pos + 8 + len)
            .ok_or_else(|| decode_err("truncated chunk"))?;
        match kind {
            b"IHDR" => {
                if body.len() < 13 {
                    return Err(decode_err("short IHDR"));
                }
                if body[12] != 0 {
                    return Err(MediaError::Unsupported("interlaced PNG".to_string()));
                }
                header = Some((
                    u32::from_be_bytes([body[0], body[1], body[2], body[3]]),
                    u32::from_be_bytes([body[4], body[5], body[6], body[7]]),
                    body[8],
                    body[9],
                    body[12],
                ));
            }
            b"PLTE" => palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    let (w, h, depth, color, _) = header.ok_or_else(|| decode_err("no IHDR chunk"))?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 400_000_000 {
        return Err(decode_err("bad image size"));
    }
    let channels: usize = match color {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Err(decode_err("bad colour type")),
    };
    if !matches!(depth, 1 | 2 | 4 | 8 | 16) {
        return Err(decode_err("bad bit depth"));
    }
    if idat.len() < 6 {
        return Err(decode_err("no image data"));
    }
    let raw = inflate(&idat[2..])?;
    let bits_per_pixel = channels * usize::from(depth);
    let stride = (w as usize * bits_per_pixel).div_ceil(8);
    let bpp = bits_per_pixel.div_ceil(8).max(1);
    if raw.len() < h as usize * (stride + 1) {
        return Err(decode_err("not enough image data"));
    }
    // Undo the filters row by row.
    let mut rows: Vec<u8> = vec![0; h as usize * stride];
    for y in 0..h as usize {
        let filter = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        for x in 0..stride {
            let a = if x >= bpp { rows[y * stride + x - bpp] } else { 0 };
            let b = if y > 0 { rows[(y - 1) * stride + x] } else { 0 };
            let c = if y > 0 && x >= bpp { rows[(y - 1) * stride + x - bpp] } else { 0 };
            rows[y * stride + x] = src[x].wrapping_add(match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return Err(decode_err("bad filter type")),
            });
        }
    }
    // Samples to RGBA.
    let sample = |row: &[u8], index: usize| -> u16 {
        match depth {
            8 => u16::from(row[index]),
            16 => u16::from(row[index * 2]) << 8 | u16::from(row[index * 2 + 1]),
            d => {
                let per = 8 / usize::from(d);
                let byte = row[index / per];
                let shift = 8 - usize::from(d) * (index % per + 1);
                u16::from((byte >> shift) & ((1u8 << d) - 1))
            }
        }
    };
    let scale8 = |v: u16| -> u8 {
        match depth {
            16 => (v >> 8) as u8,
            8 => v as u8,
            d => (u32::from(v) * 255 / ((1u32 << d) - 1)) as u8,
        }
    };
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h as usize {
        let row = &rows[y * stride..(y + 1) * stride];
        for x in 0..w as usize {
            let px: [u8; 4] = match color {
                0 => {
                    let g = scale8(sample(row, x));
                    let alpha = if trns.len() >= 2 && u16::from_be_bytes([trns[0], trns[1]]) == sample(row, x) { 0 } else { 255 };
                    [g, g, g, alpha]
                }
                2 => [
                    scale8(sample(row, x * 3)),
                    scale8(sample(row, x * 3 + 1)),
                    scale8(sample(row, x * 3 + 2)),
                    255,
                ],
                3 => {
                    let i = usize::from(sample(row, x));
                    let c = palette.get(i).ok_or_else(|| decode_err("palette index out of range"))?;
                    [c[0], c[1], c[2], trns.get(i).copied().unwrap_or(255)]
                }
                4 => {
                    let g = scale8(sample(row, x * 2));
                    [g, g, g, scale8(sample(row, x * 2 + 1))]
                }
                _ => [
                    scale8(sample(row, x * 4)),
                    scale8(sample(row, x * 4 + 1)),
                    scale8(sample(row, x * 4 + 2)),
                    scale8(sample(row, x * 4 + 3)),
                ],
            };
            rgba.extend_from_slice(&px);
        }
    }
    Raster::new(w, h, rgba).ok_or_else(|| decode_err("size mismatch"))
}

fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    for (n, slot) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *slot = c;
    }
    table
}

fn crc32(table: &[u32; 256], parts: &[&[u8]]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for p in parts {
        for &b in *p {
            c = table[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
        }
    }
    c ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, table: &[u32; 256], kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out.extend_from_slice(&crc32(table, &[kind, body]).to_be_bytes());
}

/// Encode a raster as a PNG: grey if every pixel is grey and opaque, RGB if opaque, else RGBA.
pub(crate) fn encode(raster: &Raster) -> Vec<u8> {
    let opaque = raster.rgba.chunks_exact(4).all(|p| p[3] == 255);
    let grey = opaque && raster.rgba.chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2]);
    let (color, channels): (u8, usize) = if grey {
        (0, 1)
    } else if opaque {
        (2, 3)
    } else {
        (6, 4)
    };
    let mut scan: Vec<u8> = Vec::with_capacity(raster.height as usize * (raster.width as usize * channels + 1));
    for y in 0..raster.height as usize {
        scan.push(0);
        for x in 0..raster.width as usize {
            let i = (y * raster.width as usize + x) * 4;
            match color {
                0 => scan.push(raster.rgba[i]),
                2 => scan.extend_from_slice(&raster.rgba[i..i + 3]),
                _ => scan.extend_from_slice(&raster.rgba[i..i + 4]),
            }
        }
    }
    let mut z: Vec<u8> = vec![0x78, 0x01];
    let mut chunks = scan.chunks(65_535).peekable();
    if chunks.peek().is_none() {
        z.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(c) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    z.extend_from_slice(&adler32(&scan).to_be_bytes());
    let table = crc_table();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&raster.width.to_be_bytes());
    ihdr.extend_from_slice(&raster.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, color, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, &table, b"IHDR", &ihdr);
    chunk(&mut out, &table, b"IDAT", &z);
    chunk(&mut out, &table, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raster_survives_encode_and_decode() {
        for r in [
            Raster::from_fn(5, 3, |x, y| [(x * 40) as u8, (y * 70) as u8, 9, 255]),
            Raster::from_fn(4, 4, |x, y| [((x + y) * 30) as u8; 4]),
            Raster::from_fn(3, 3, |x, _| {
                let v = x as u8 * 50;
                [v, v, v, 255]
            }),
        ] {
            let png = encode(&r);
            assert_eq!(header_size(&png), Some((r.width, r.height)));
            assert_eq!(decode(&png).expect("decodes"), r);
        }
    }

    #[test]
    fn garbage_is_a_decode_error() {
        assert!(matches!(decode(b"\x89PNG\r\n\x1a\ngarbage garbage"), Err(MediaError::Decode(_))));
        assert!(matches!(decode(b"nope"), Err(MediaError::Decode(_))));
    }

    #[test]
    fn inflate_reads_a_fixed_block() {
        // "a" compressed with fixed Huffman codes.
        assert_eq!(inflate(&[0x4B, 0x04, 0x00]).expect("inflates"), b"a");
    }
}
