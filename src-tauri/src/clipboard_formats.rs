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
            paths.push(PathBuf::from(String::from_utf8_lossy(slice).into_owned()));
        }
    }
    paths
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
        Self { pairs }
    }

    pub fn name_for(&self, id: u32) -> Option<&'static str> {
        self.pairs.iter().find_map(|&(fid, name)| (fid == id).then_some(name))
    }

    pub fn id_for(&self, name: &str) -> Option<u32> {
        self.pairs.iter().find_map(|&(fid, fname)| (fname == name).then_some(fid))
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
    }
}
