//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck/Native/ClipFormats.cs. Copyright the BrimDeck authors; modified for Ridge.

use std::collections::HashSet;
use std::path::PathBuf;

/// Self-contained registered rich formats kept per clipboard entry, in source order.
/// Links to live OLE objects, file operations, and private handles are excluded.
pub const RICH_FORMAT_NAMES: &[&str] = &[
    "HTML Format",
    "Rich Text Format",
    "Rich Text Format Without Objects",
    "Biff12",
    "Biff8",
    "Biff5",
    "XML Spreadsheet",
    "Csv",
];

pub const MAX_RICH_ENTRY_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_RICH_TOTAL_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichFormat {
    pub name: &'static str,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteItem<'a> {
    Registered(&'static str, &'a [u8]),
    UnicodeText(&'a str),
}

/// Returns the canonical format name if `name` is an allowed self-contained rich format.
pub fn allowed_format_name(name: &str) -> Option<&'static str> {
    RICH_FORMAT_NAMES.iter().copied().find(|&allowed| allowed.eq_ignore_ascii_case(name))
}

/// True for structured document/spreadsheet formats (RTF/Excel/CSV) where a copied URL cell should stay text.
pub fn is_document_rich_format(name: &str) -> bool {
    allowed_format_name(name).is_some_and(|n| n != "HTML Format")
}

pub fn total_format_bytes(formats: &[RichFormat]) -> usize {
    formats.iter().map(|f| f.data.len()).sum()
}

/// Filters `source_ordered` formats to the allowlist, preserves source order, deduplicates by canonical name,
/// and drops all rich formats if their combined size exceeds `per_entry_cap`.
pub fn select_rich_formats(source_ordered: Vec<(String, Vec<u8>)>, per_entry_cap: usize) -> Vec<RichFormat> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut total = 0usize;

    for (raw_name, data) in source_ordered {
        if data.is_empty() {
            continue;
        }
        let Some(name) = allowed_format_name(&raw_name) else {
            continue;
        };
        if !seen.insert(name) {
            continue;
        }
        let Some(next_total) = total.checked_add(data.len()) else {
            return Vec::new();
        };
        if next_total > per_entry_cap {
            return Vec::new();
        }
        total = next_total;
        out.push(RichFormat { name, data });
    }
    out
}

/// Builds the ordered list of clipboard writes: registered rich formats in source order, with `CF_UNICODETEXT` last.
/// When `plain` is true (or `formats` is empty), only `CF_UNICODETEXT` is written.
pub fn build_write_plan<'a>(formats: &'a [RichFormat], text: &'a str, plain: bool) -> Vec<WriteItem<'a>> {
    let mut plan = Vec::with_capacity(if plain { 1 } else { formats.len() + 1 });
    if !plain {
        for f in formats {
            plan.push(WriteItem::Registered(f.name, &f.data));
        }
    }
    plan.push(WriteItem::UnicodeText(text));
    plan
}

/// Decodes a `CF_UNICODETEXT` byte buffer (UTF-16LE up to the first NUL terminator).
pub fn parse_unicode_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(windows)]
fn decode_ansi_path(bytes: &[u8]) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};

    let len = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None) };
    if len > 0 {
        let mut wide = vec![0u16; len as usize];
        let written = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut wide)) };
        if written > 0 {
            return PathBuf::from(OsString::from_wide(&wide[..written as usize]));
        }
    }
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

#[cfg(not(windows))]
fn decode_ansi_path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// Parses a Win32 `CF_HDROP` `DROPFILES` buffer into file paths (supports both UTF-16 `fWide` and ANSI).
pub fn parse_dropfiles(bytes: &[u8]) -> Vec<PathBuf> {
    if bytes.len() < 20 {
        return Vec::new();
    }
    let p_files = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let f_wide = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) != 0;
    if p_files >= bytes.len() {
        return Vec::new();
    }
    let payload = &bytes[p_files..];
    let mut paths = Vec::new();
    if f_wide {
        let units: Vec<u16> = payload.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        for slice in units.split(|&u| u == 0) {
            if slice.is_empty() {
                break;
            }
            paths.push(PathBuf::from(String::from_utf16_lossy(slice)));
        }
    } else {
        for slice in payload.split(|&b| b == 0) {
            if slice.is_empty() {
                break;
            }
            paths.push(decode_ansi_path(slice));
        }
    }
    paths
}

/// Encodes file paths into a Win32 `CF_HDROP` `DROPFILES` buffer (`fWide = 1`, UTF-16LE double-NUL).
pub fn encode_dropfiles(paths: &[PathBuf]) -> Vec<u8> {
    let mut out = vec![0u8; 20];
    out[0..4].copy_from_slice(&20u32.to_le_bytes()); // pFiles
    out[16..20].copy_from_slice(&1u32.to_le_bytes()); // fWide = 1
    for path in paths {
        for u in path.as_os_str().to_string_lossy().encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Encodes top-down RGBA pixels into a `CF_DIBV5` (`BITMAPV5HEADER` 32-bpp BGRA `BI_BITFIELDS` bottom-up) buffer
/// so transparency (alpha) is preserved when pasting.
pub fn encode_dibv5_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let row_bytes = (width as usize).checked_mul(4)?;
    let pixel_bytes = row_bytes.checked_mul(height as usize)?;
    if rgba.len() != pixel_bytes {
        return None;
    }
    let header_size = 124usize; // BITMAPV5HEADER
    let total = header_size.checked_add(pixel_bytes)?;
    let mut dib = Vec::with_capacity(total);
    dib.extend_from_slice(&(header_size as u32).to_le_bytes()); // bV5Size
    dib.extend_from_slice(&(width as i32).to_le_bytes()); // bV5Width
    dib.extend_from_slice(&(height as i32).to_le_bytes()); // bV5Height (positive = bottom-up)
    dib.extend_from_slice(&1u16.to_le_bytes()); // bV5Planes
    dib.extend_from_slice(&32u16.to_le_bytes()); // bV5BitCount
    dib.extend_from_slice(&3u32.to_le_bytes()); // bV5Compression = BI_BITFIELDS
    dib.extend_from_slice(&(pixel_bytes as u32).to_le_bytes()); // bV5SizeImage
    dib.extend_from_slice(&[0u8; 16]); // XPelsPerMeter, YPelsPerMeter, ClrUsed, ClrImportant
    dib.extend_from_slice(&0x00FF_0000u32.to_le_bytes()); // bV5RedMask
    dib.extend_from_slice(&0x0000_FF00u32.to_le_bytes()); // bV5GreenMask
    dib.extend_from_slice(&0x0000_00FFu32.to_le_bytes()); // bV5BlueMask
    dib.extend_from_slice(&0xFF00_0000u32.to_le_bytes()); // bV5AlphaMask
    dib.extend_from_slice(&0x7352_4742u32.to_le_bytes()); // bV5CSType = LCS_sRGB ("BGRs")
    dib.extend_from_slice(&[0u8; 36]); // bV5Endpoints
    dib.extend_from_slice(&0u32.to_le_bytes()); // bV5GammaRed
    dib.extend_from_slice(&0u32.to_le_bytes()); // bV5GammaGreen
    dib.extend_from_slice(&0u32.to_le_bytes()); // bV5GammaBlue
    dib.extend_from_slice(&4u32.to_le_bytes()); // bV5Intent = LCS_GM_IMAGES
    dib.extend_from_slice(&[0u8; 12]); // bV5ProfileData, bV5ProfileSize, bV5Reserved
    debug_assert_eq!(dib.len(), header_size);
    for y in (0..height as usize).rev() {
        let row = &rgba[y * row_bytes..(y + 1) * row_bytes];
        for px in row.chunks_exact(4) {
            dib.extend_from_slice(&[px[2], px[1], px[0], px[3]]); // RGBA -> BGRA
        }
    }
    Some(dib)
}

/// Wraps a `CF_DIB` / `CF_DIBV5` buffer with a 14-byte `BITMAPFILEHEADER` so `image` can decode it as BMP.
pub fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]);
    if header_size < 40 || (header_size as usize) > dib.len() {
        return None;
    }
    let bpp = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]);

    let palette_entries = if clr_used > 0 {
        clr_used as usize
    } else if bpp <= 8 {
        1usize << bpp
    } else {
        0
    };
    // BI_BITFIELDS (3) on BITMAPINFOHEADER (size 40) appends three 4-byte color masks after the header.
    let masks = if header_size == 40 && compression == 3 { 12usize } else { 0 };
    let off_bits = 14usize + header_size as usize + masks + palette_entries * 4;
    if off_bits > 14 + dib.len() {
        return None;
    }
    let file_size = 14u32.checked_add(dib.len() as u32)?;

    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&(off_bits as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

#[cfg(windows)]
pub struct RegisteredRich {
    pairs: Vec<(u32, &'static str)>,
    png_id: u32,
}

#[cfg(windows)]
impl RegisteredRich {
    pub fn register() -> Self {
        use windows::core::HSTRING;
        use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
        let pairs = RICH_FORMAT_NAMES
            .iter()
            .filter_map(|&name| {
                let id = unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) };
                (id != 0).then_some((id, name))
            })
            .collect();
        let png_id = unsafe { RegisterClipboardFormatW(&HSTRING::from("PNG")) };
        Self { pairs, png_id }
    }

    pub fn name_for(&self, id: u32) -> Option<&'static str> {
        self.pairs.iter().find_map(|&(fid, name)| (fid == id).then_some(name))
    }

    pub fn id_for(&self, name: &str) -> Option<u32> {
        self.pairs.iter().find_map(|&(fid, fname)| (fname == name).then_some(fid))
    }

    pub fn png_id(&self) -> u32 {
        self.png_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_only_allowed_formats_in_source_order_with_text_last() {
        let input = vec![
            ("ObjectLink".into(), vec![1, 2]),
            ("HTML Format".into(), b"<b>hi</b>".to_vec()),
            ("Embed Source".into(), vec![3, 4]),
            ("Rich Text Format".into(), b"{\\rtf1 hi}".to_vec()),
            ("Preferred DropEffect".into(), vec![4]),
            ("Csv".into(), b"a,b".to_vec()),
            ("HTML Format".into(), b"duplicate".to_vec()),
        ];

        let selected = select_rich_formats(input, MAX_RICH_ENTRY_BYTES);
        assert_eq!(
            selected.iter().map(|f| f.name).collect::<Vec<_>>(),
            vec!["HTML Format", "Rich Text Format", "Csv"]
        );

        let plan = build_write_plan(&selected, "hi", false);
        assert_eq!(
            plan,
            vec![
                WriteItem::Registered("HTML Format", b"<b>hi</b>"),
                WriteItem::Registered("Rich Text Format", b"{\\rtf1 hi}"),
                WriteItem::Registered("Csv", b"a,b"),
                WriteItem::UnicodeText("hi"),
            ]
        );

        let plain_plan = build_write_plan(&selected, "hi", true);
        assert_eq!(plain_plan, vec![WriteItem::UnicodeText("hi")]);
    }

    #[test]
    fn drops_rich_formats_when_per_entry_cap_is_exceeded() {
        let input = vec![
            ("HTML Format".into(), vec![1; 600]),
            ("Rich Text Format".into(), vec![2; 500]),
        ];
        assert!(select_rich_formats(input, 1024).is_empty());
    }

    #[test]
    fn parses_dropfiles_wide_and_unicode_text() {
        let text_bytes: Vec<u8> = "hello\0world".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(parse_unicode_text(&text_bytes), "hello");

        let mut drop = vec![0u8; 20];
        drop[0..4].copy_from_slice(&20u32.to_le_bytes());
        drop[16..20].copy_from_slice(&1u32.to_le_bytes()); // fWide = 1
        for u in "C:\\a.txt\0C:\\b.txt\0\0".encode_utf16() {
            drop.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(parse_dropfiles(&drop), vec![PathBuf::from("C:\\a.txt"), PathBuf::from("C:\\b.txt")]);
        let encoded = encode_dropfiles(&[PathBuf::from("C:\\a.txt"), PathBuf::from("C:\\b.txt")]);
        assert_eq!(parse_dropfiles(&encoded), vec![PathBuf::from("C:\\a.txt"), PathBuf::from("C:\\b.txt")]);
    }

    #[test]
    fn encode_dibv5_rgba_preserves_alpha_through_dib_to_bmp() {
        let rgba = vec![
            10, 20, 30, 0, 40, 50, 60, 128,
            70, 80, 90, 200, 100, 110, 120, 255,
        ];
        let dib = encode_dibv5_rgba(2, 2, &rgba).unwrap();
        let bmp = dib_to_bmp(&dib).unwrap();
        let decoded = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 2));
        assert_eq!(decoded.into_raw(), rgba);
    }

    #[cfg(windows)]
    #[test]
    fn parses_ansi_dropfiles_using_system_codepage() {
        use windows::Win32::Globalization::{WideCharToMultiByte, CP_ACP};

        let sample = "C:\\folder\\file.txt";
        let wide: Vec<u16> = sample.encode_utf16().collect();
        let needed = unsafe { WideCharToMultiByte(CP_ACP, 0, &wide, None, None, None) };
        assert!(needed > 0);
        let mut ansi = vec![0u8; needed as usize];
        let written = unsafe { WideCharToMultiByte(CP_ACP, 0, &wide, Some(&mut ansi), None, None) };
        assert_eq!(written, needed);

        let mut drop = vec![0u8; 20];
        drop[0..4].copy_from_slice(&20u32.to_le_bytes());
        drop[16..20].copy_from_slice(&0u32.to_le_bytes()); // fWide = 0
        drop.extend_from_slice(&ansi);
        drop.push(0);
        drop.push(0);
        assert_eq!(parse_dropfiles(&drop), vec![PathBuf::from(sample)]);
    }
}
