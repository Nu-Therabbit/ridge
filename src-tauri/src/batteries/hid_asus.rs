//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (Asus), src/BrimDeck.Core/Brands/AsusStrixGo.cs and
//! src/BrimDeck/Native/HidBatteries.cs. Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{
    by_device, hid_device_key, transact, DeviceKind, Found, HidChannel, HidCollectionInfo, HidIo,
    Pass,
};
use std::time::Duration;

const VENDOR: u16 = 0x0b05;
const OMNI: u16 = 0x1ace;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Mouse,
    Keyboard,
    Headset,
}

#[derive(Clone, Copy)]
struct Model {
    product: u16,
    name: &'static str,
    family: Family,
    interface: i8,
    report_id: u8,
    steps: bool,
    level_at: usize,
    collection: i8,
    buds: bool,
}

const CATALOG: &[Model] = &[
    Model {
        product: 0x18E5,
        name: "ROG Chakram",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x18E3,
        name: "ROG Chakram",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1960,
        name: "ROG Keris Wireless",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x195E,
        name: "ROG Keris Wireless",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A59,
        name: "ROG Keris Wireless EVA Edition",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A57,
        name: "ROG Keris Wireless EVA Edition",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1908,
        name: "ROG Pugio II",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1906,
        name: "ROG Pugio II",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1949,
        name: "ROG Strix Impact II Wireless",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1947,
        name: "ROG Strix Impact II Wireless",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x18A0,
        name: "ROG Gladius II Wireless",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: true,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x18B4,
        name: "ROG Strix Carry",
        family: Family::Mouse,
        interface: 1,
        report_id: 0,
        steps: true,
        level_at: 7,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A72,
        name: "ROG Gladius III Aimpoint",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A70,
        name: "ROG Gladius III Aimpoint",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B0C,
        name: "ROG Gladius III Aimpoint EVA-02",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B0A,
        name: "ROG Gladius III Aimpoint EVA-02",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x197F,
        name: "ROG Gladius III Wireless",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x197D,
        name: "ROG Gladius III Wireless",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A1A,
        name: "ROG Chakram X",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A18,
        name: "ROG Chakram X",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A94,
        name: "ROG Harpe Ace Aim Lab Edition",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A92,
        name: "ROG Harpe Ace Aim Lab Edition",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B67,
        name: "ROG Harpe Ace Extreme",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B63,
        name: "ROG Harpe Ace Mini",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A68,
        name: "ROG Keris Wireless Aimpoint",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A66,
        name: "ROG Keris Wireless Aimpoint",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1979,
        name: "ROG Spatha X",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1977,
        name: "ROG Spatha X",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x19F4,
        name: "TUF Gaming M4 Wireless",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A8D,
        name: "TX Gaming Mouse",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1AF5,
        name: "TX Gaming Mini",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1AF3,
        name: "TX Gaming Mini",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1C57,
        name: "TUF Gaming Mini Miku",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1C56,
        name: "TUF Gaming Mini Miku",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1C5A,
        name: "TX Gaming Mouse Mini Miku",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1C69,
        name: "ROG Harpe II Ace",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1AD0,
        name: "ROG Harpe II Ace",
        family: Family::Mouse,
        interface: 2,
        report_id: 0x03,
        steps: false,
        level_at: 5,
        collection: 3,
        buds: false,
    },
    Model {
        product: 0x1B16,
        name: "ROG Keris II Ace",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1C0C,
        name: "ROG Keris II Origin",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1D4C,
        name: "ROG Keris II Origin KJP",
        family: Family::Mouse,
        interface: 0,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A24,
        name: "ASUS MD200",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1CD3,
        name: "ASUS MD301",
        family: Family::Mouse,
        interface: 3,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1CD5,
        name: "ASUS MD301",
        family: Family::Mouse,
        interface: 3,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A83,
        name: "ROG Azoth",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A85,
        name: "ROG Azoth",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B3F,
        name: "ROG Azoth Extreme",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1CEF,
        name: "ROG Azoth Extreme SE",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1C24,
        name: "ROG Azoth X",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1C25,
        name: "ROG Azoth X",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x193C,
        name: "ROG Falchion",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 11,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x193E,
        name: "ROG Falchion",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 11,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1AAE,
        name: "ROG Strix Scope II 96 Wireless",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B78,
        name: "ROG Strix Scope II 96 RX Wireless",
        family: Family::Keyboard,
        interface: 1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1AFA,
        name: "ROG Delta II",
        family: Family::Headset,
        interface: -1,
        report_id: 0xCC,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1D41,
        name: "ROG Delta II",
        family: Family::Headset,
        interface: -1,
        report_id: 0xCC,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B84,
        name: "ROG Pelta",
        family: Family::Headset,
        interface: -1,
        report_id: 0xCC,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A07,
        name: "ROG Strix Scope RX TKL Wireless",
        family: Family::Keyboard,
        interface: -1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B04,
        name: "ROG Falchion RX",
        family: Family::Keyboard,
        interface: -1,
        report_id: 0,
        steps: false,
        level_at: 11,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x196B,
        name: "ROG Claymore II",
        family: Family::Keyboard,
        interface: -1,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1AD3,
        name: "ROG Cetra SpeedNova",
        family: Family::Headset,
        interface: -1,
        report_id: 0xCC,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: true,
    },
];
const OMNI_MODELS: &[Model] = &[
    Model {
        product: 0x1B65,
        name: "ROG Harpe Ace Mini",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1C0E,
        name: "ROG Keris II Origin",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1D4E,
        name: "ROG Keris II Origin KJP",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A94,
        name: "ROG Harpe Ace Aim Lab Edition",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1AD7,
        name: "ROG Strix Impact III Wireless",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A72,
        name: "ROG Gladius III Aimpoint",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A68,
        name: "ROG Keris Wireless Aimpoint",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A6A,
        name: "ROG Keris Wireless Aimpoint",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B1A,
        name: "ROG Keris II Ace",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B18,
        name: "ROG Keris II Ace",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B68,
        name: "ROG Harpe Ace Extreme",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B69,
        name: "ROG Harpe Ace Extreme",
        family: Family::Mouse,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 5,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1A85,
        name: "ROG Azoth",
        family: Family::Keyboard,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B42,
        name: "ROG Azoth Extreme",
        family: Family::Keyboard,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1CF1,
        name: "ROG Azoth Extreme SE",
        family: Family::Keyboard,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1AB0,
        name: "ROG Strix Scope II 96 Wireless",
        family: Family::Keyboard,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B7A,
        name: "ROG Strix Scope II 96 RX Wireless",
        family: Family::Keyboard,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 6,
        collection: -1,
        buds: false,
    },
    Model {
        product: 0x1B06,
        name: "ROG Falchion RX Low Profile",
        family: Family::Keyboard,
        interface: 2,
        report_id: 0,
        steps: false,
        level_at: 11,
        collection: -1,
        buds: false,
    },
];
/// Each receiver and its mouse's cable (BrimDeck's Asus.Pairs).
pub(super) const PAIRS: &[(u16, u16)] = &[
    (0x18E5, 0x18E3),
    (0x1960, 0x195E),
    (0x1A59, 0x1A57),
    (0x1908, 0x1906),
    (0x1949, 0x1947),
    (0x1A72, 0x1A70),
    (0x1B0C, 0x1B0A),
    (0x197F, 0x197D),
    (0x1A1A, 0x1A18),
    (0x1A94, 0x1A92),
    (0x1A68, 0x1A66),
    (0x1979, 0x1977),
    (0x1AF5, 0x1AF3),
    (0x1C57, 0x1C56),
    (0x1AD0, 0x1C69),
    (0x1CD3, 0x1CD5),
];

fn collection_number(col: &HidCollectionInfo) -> Option<u8> {
    let path = col.path.to_ascii_lowercase();
    let at = path.find("&col")? + 4;
    u8::from_str_radix(path.get(at..at + 2)?, 16).ok()
}

fn vendor_page(page: u16) -> bool {
    page >= 0xff00 || page & 0xff == 0xff
}

fn matches(model: Model, col: &HidCollectionInfo) -> bool {
    col.output_len >= 64
        && (model.interface < 0 || col.interface() == Some(model.interface as u8))
        && (model.collection < 0 || collection_number(col) == Some(model.collection as u8))
        && (model.family != Family::Mouse || model.interface != 0 || col.usage_page >= 0xff00)
        && (model.family != Family::Headset
            || col.usage_page == 0xff00
            || model.buds && col.usage_page == 0x00ff)
        && (model.family != Family::Keyboard || model.interface >= 0 || vendor_page(col.usage_page))
}

fn frame(col: &HidCollectionInfo, model: Model, command: u8) -> Vec<u8> {
    let mut r = vec![0; col.output_len];
    r[..3].copy_from_slice(&[model.report_id, 0x12, command]);
    r
}

fn command(model: Model) -> u8 {
    if model.family == Family::Keyboard {
        1
    } else {
        7
    }
}

/// Some(None) is a firmware refusal or sleeping mouse. It stops retries.
fn reply(model: Model, r: &[u8]) -> Option<Option<(u8, Option<bool>)>> {
    if r.len() < 12 || r[0] != model.report_id {
        return None;
    }
    if (r[1], r[2]) == (0xff, 0xaa) || r[1..4] == [0, 0, 0] {
        return Some(None);
    }
    if r[1] != 0x12 || r[2] != command(model) {
        return None;
    }
    let raw = r[model.level_at];
    let level = if model.buds && r[7] <= 100 {
        raw.min(r[7])
    } else {
        raw
    };
    let read = match model.family {
        Family::Mouse if raw == 0 && r[10] == 0 => None,
        Family::Mouse if model.steps => (raw <= 4).then(|| (raw * 25, Some(r[10] != 0))),
        Family::Mouse => (raw <= 100).then_some((raw, Some(r[10] != 0))),
        Family::Keyboard => (raw <= 100).then_some((raw, Some(r[9] == 1))),
        Family::Headset => (raw <= 100).then_some((level, None)),
    };
    Some(read)
}

fn ask(
    channel: &mut dyn HidChannel,
    col: &HidCollectionInfo,
    model: Model,
) -> Option<(u8, Option<bool>)> {
    let request = frame(col, model, command(model));
    let mut answer = None;
    for _ in 0..3 {
        answer = transact(channel, &request, Duration::from_millis(300), |r| {
            reply(model, r)
        });
        if answer.is_some() {
            break;
        }
    }
    let (percent, mut charging) = answer.flatten()?;
    if model.family == Family::Headset {
        charging = transact(
            channel,
            &frame(col, model, 8),
            Duration::from_millis(300),
            |r| {
                (r.len() >= 6 && r[..3] == [model.report_id, 0x12, 8]).then(|| {
                    if model.buds {
                        r[5] & 3 != 0
                    } else {
                        r[5] == 1
                    }
                })
            },
        );
    }
    Some((percent, charging))
}

fn kind(model: Model) -> DeviceKind {
    match model.family {
        Family::Keyboard => DeviceKind::Keyboard,
        Family::Mouse => DeviceKind::Mouse,
        Family::Headset => DeviceKind::Headphones,
    }
}

fn paired(r: &[u8]) -> Option<Vec<Model>> {
    if r.len() < 5 || r[..3] != [1, 0xa0, 0] {
        return None;
    }
    let mut models = Vec::new();
    for entry in r[5..].chunks_exact(4).take(r[3] as usize) {
        let p = u16::from_le_bytes([entry[0], entry[1]]);
        if p == 0 {
            break;
        }
        if let Some(model) = OMNI_MODELS.iter().find(|m| m.product == p) {
            let id = entry[2];
            if (1..16).contains(&id) {
                models.push(Model {
                    report_id: id,
                    collection: id as i8,
                    ..*model
                });
            }
        }
    }
    Some(models)
}

fn poll_omni(cols: &[&HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass, device: &str) {
    let Some(table) = cols.iter().find(|c| {
        c.interface() == Some(2) && collection_number(c) == Some(1) && c.output_len >= 64
    }) else {
        return;
    };
    let mut request = vec![0; table.output_len];
    request[..2].copy_from_slice(&[1, 0xa0]);
    let Some(mut channel) = io.open(&[table], true) else {
        return;
    };
    let Some(models) = transact(
        channel.as_mut(),
        &request,
        Duration::from_millis(700),
        paired,
    ) else {
        return;
    };
    drop(channel);
    for model in models {
        let Some(col) = cols.iter().find(|c| matches(model, c)) else {
            continue;
        };
        let source = format!("asus-omni:{device}:{}:{}", model.product, model.report_id);
        if pass.reuse_if_idle(io, &source, col) { continue; }
        let answer = io
            .open(&[col], true)
            .and_then(|mut c| ask(c.as_mut(), col, model));
        if let Some((percent, charging)) = answer {
            let slot = format!("{device}:{}", model.report_id);
            pass.answered(
                source,
                col,
                Found {
                    key: hid_device_key(VENDOR, model.product, &slot),
                    name: model.name.into(),
                    kind: kind(model),
                    container: None,
                    percent: Some(percent),
                    charging,
                },
            );
        } else {
            pass.silent(source, col, None);
        }
    }
}

fn strix(col: &HidCollectionInfo, io: &dyn HidIo) -> Option<(u8, Option<bool>)> {
    let cable = col.product_id == 0x18d7;
    let mut channel = io.open(&[col], false)?;
    let mut request = vec![0; 64];
    request[..10].copy_from_slice(&[0xff, 8, 0, 0xfd, 4, 0x12, 0xf1, 3, 0x52, 1]);
    if !channel.set_feature(&request) {
        return None;
    }
    io.sleep(Duration::from_millis(35));
    let r = channel.get_feature(0xff, col.feature_len)?;
    if r.len() < 13 || r[0] != 0xff || r[1] != 0x1b {
        return None;
    }
    let mut mv = u16::from_le_bytes([r[11], r[12]]);
    if !(3000..=4500).contains(&mv) {
        return None;
    }
    if r[9] == 0x0a && mv < 4100 {
        mv -= 160;
    }
    let percent = if mv >= 4096 {
        100
    } else if mv >= 3800 {
        75
    } else if mv >= 3700 {
        50
    } else if mv >= 3500 {
        25
    } else {
        10
    };
    Some((percent, Some(cable || r[9] == 0x0a)))
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device, cols) in by_device(collections, |c| c.vendor_id == VENDOR) {
        if pass.claimed(&device) {
            continue;
        }
        if cols.iter().any(|c| c.product_id == OMNI) {
            poll_omni(&cols, io, pass, &device);
            continue;
        }
        let source = format!("asus:{device}");
        // A device on several collections is one device: told silent once, after none of them answered, so the first
        // silent collection's remembered level is not replaced by the next one's empty entry.
        let mut silent_on = None;
        let mut answered = false;
        for col in cols {
            if pass.reuse_if_idle(io, &source, col) {
                answered = true;
                break;
            }
            let (name, category, answer, product) = if matches!(col.product_id, 0x18d6 | 0x18d7)
                && vendor_page(col.usage_page)
                && col.feature_len >= 64
            {
                (
                    "ROG Strix Go 2.4",
                    DeviceKind::Headphones,
                    strix(col, io),
                    0x18d6,
                )
            } else {
                let Some(model) = CATALOG
                    .iter()
                    .find(|m| m.product == col.product_id && matches(**m, col))
                    .copied()
                else {
                    continue;
                };
                let product = PAIRS
                    .iter()
                    .find(|(_, cable)| *cable == model.product)
                    .map_or(model.product, |(receiver, _)| *receiver);
                (
                    model.name,
                    kind(model),
                    io.open(&[col], true)
                        .and_then(|mut c| ask(c.as_mut(), col, model)),
                    product,
                )
            };
            if let Some((percent, charging)) = answer {
                answered = true;
                pass.answered(
                    source.clone(),
                    col,
                    Found {
                        key: col.key_for_product(product),
                        name: col.name_or(name),
                        kind: category,
                        container: col.container,
                        percent: Some(percent),
                        charging,
                    },
                );
                break;
            }
            silent_on.get_or_insert(col);
        }
        if let (false, Some(col)) = (answered, silent_on) {
            pass.silent(source, col, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::hid::fake::{collection, FakeHid, Sent};
    use super::*;
    #[test]
    fn mouse_and_keyboard_requests_are_gated_by_interface() {
        let mut mouse = collection(VENDOR, 0x18e5, 0, 0xff00, 1, 1);
        mouse.output_len = 65;
        let wrong = collection(VENDOR, 0x18e5, 1, 0xff00, 1, 2);
        let kb = collection(VENDOR, 0x193c, 1, 0xff00, 1, 3);
        let io = FakeHid::new(vec![mouse, wrong, kb], |_, sent| {
            if let Sent::Write(q) = sent {
                let mut r = vec![0; 12];
                r[..3].copy_from_slice(&q[..3]);
                if q[2] == 7 {
                    r[5] = 3;
                    r[10] = 1;
                } else {
                    r[11] = 78;
                }
                vec![r]
            } else {
                vec![]
            }
        });
        let readings = io.read();
        assert_eq!(readings.len(), 2);
        assert!(readings
            .iter()
            .any(|r| r.battery == Some(75) && r.charging == Some(true)));
        assert!(readings.iter().any(|r| r.battery == Some(78)));
        assert_eq!(io.writes().len(), 2);
    }
    #[test]
    fn omni_asks_only_known_paired_channel() {
        let mut table = collection(VENDOR, OMNI, 2, 0xff00, 1, 1);
        table.path = table.path.replace("&mi_02#", "&mi_02&col01#");
        let mut mouse = table.clone();
        mouse.path = mouse.path.replace("&col01", "&col03");
        let io = FakeHid::new(vec![table, mouse], |_, sent| match sent {
            Sent::Write(q) if q[..3] == [1, 0xa0, 0] => {
                vec![vec![1, 0xa0, 0, 2, 0, 0x65, 0x1b, 3, 1, 0xff, 0xff, 2, 0]]
            }
            Sent::Write(q) if q[..3] == [3, 0x12, 7] => {
                vec![vec![3, 0x12, 7, 0, 0, 57, 0, 0, 0, 0, 1, 0]]
            }
            _ => vec![],
        });
        let readings = io.read();
        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].battery, Some(57));
        assert_eq!(readings[0].container, None);
    }
    #[test]
    fn strix_voltage_and_charging_are_read_via_feature() {
        let col = collection(VENDOR, 0x18d6, 0, 0xff00, 1, 1);
        let io = FakeHid::new(vec![col], |_, sent| match sent {
            Sent::GetFeature { id: 0xff, after }
                if after[..10] == [0xff, 8, 0, 0xfd, 4, 0x12, 0xf1, 3, 0x52, 1] =>
            {
                let mut r = vec![0; 13];
                r[0] = 0xff;
                r[1] = 0x1b;
                r[9] = 0x0a;
                r[11..].copy_from_slice(&3960u16.to_le_bytes());
                vec![r]
            }
            _ => vec![],
        });
        let readings = io.read();
        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].battery, Some(75));
        assert_eq!(readings[0].charging, Some(true));
    }
}
