//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (Dongles), src/BrimDeck/Native/HidBatteries.cs.
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{
    by_device, receive, strip_zero, transact, DeviceKind, Found, HidChannel, HidCollectionInfo,
    HidIo, Pass,
};
use super::hid_pushes::{rapoo_listened_keyboard, rapoo_name};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

const COMPX_FRAMED: &[(u16, u16)] = &[
    (0x373b, 0x12DA),
    (0x373b, 0x101B),
    (0x373b, 0x101A),
    (0x373b, 0x1303),
    (0x373b, 0x11D9),
    (0x373b, 0x11E4),
    (0x373b, 0x1278),
    (0x373b, 0x1015),
    (0x373b, 0x12A9),
    (0x373b, 0x1293),
    (0x373b, 0x10C9),
    (0x373b, 0x10C7),
    (0x373b, 0x1085),
    (0x373b, 0x1031),
    (0x373b, 0x102E),
    (0x373b, 0x11B6),
    (0x373b, 0x104D),
    (0x373b, 0x103F),
    (0x373b, 0x1040),
    (0x373b, 0x104C),
    (0x3554, 0xF508),
    (0x3554, 0xF507),
    (0x3554, 0xF58A),
    (0x3554, 0xF58C),
    (0x3554, 0xF58E),
    (0x3554, 0xF58F),
    (0x3554, 0xFB56),
    (0x3554, 0xFB57),
    (0x3554, 0xF503),
    (0x3554, 0xF502),
    (0x3554, 0xFB3E),
    (0x3554, 0xFB3D),
    (0x3554, 0xF524),
    (0x3554, 0xF526),
    (0x3554, 0xF5F7),
    (0x3554, 0xF5F6),
    (0x3710, 0x5406),
    (0x3710, 0x3414),
    (0x3770, 0x0200),
    (0x3770, 0x0100),
    (0x35BB, 0xD3FB),
    (0x35BB, 0xD3FD),
    (0x35BB, 0xD3FA),
    (0x35BB, 0xD3FC),
    (0x260D, 0x1175),
    (0x260D, 0x1193),
    (0x260D, 0x1154),
    (0x260D, 0x1196),
    (0x3554, 0xF5DF),
    (0x3554, 0xF5DE),
    (0x3554, 0xF5DC),
    (0x3554, 0xF505),
    (0x3554, 0xF506),
    (0x3554, 0xF5D5),
    (0x3554, 0xF55E),
    (0x3554, 0xF523),
    (0x3554, 0xF510),
    (0x3554, 0xF50F),
    (0x3770, 0x0300),
    (0x1B1C, 0x2B2A),
    (0x1B1C, 0x2B34),
    (0x1B1C, 0x2B35),
    (0x3554, 0xF517),
    (0x373b, 0x11D8),
    (0x373b, 0x12E9),
    (0x3554, 0xF50D),
];
const COMPX_OFFICIAL: &[(u16, u16)] = &[
    (0x373b, 0x1014),
    (0x373b, 0x1016),
    (0x373b, 0x1017),
    (0x373b, 0x1018),
    (0x373b, 0x1019),
    (0x373b, 0x102F),
    (0x373b, 0x1030),
    (0x373b, 0x103C),
    (0x373b, 0x103D),
    (0x373b, 0x103E),
    (0x373b, 0x1045),
    (0x373b, 0x104A),
    (0x373b, 0x104B),
    (0x373b, 0x105B),
    (0x373b, 0x1065),
    (0x373b, 0x1066),
    (0x373b, 0x1067),
    (0x373b, 0x1068),
    (0x373b, 0x1069),
    (0x373b, 0x106A),
    (0x373b, 0x1084),
    (0x373b, 0x1086),
    (0x373b, 0x1087),
    (0x373b, 0x10AC),
    (0x373b, 0x10C8),
    (0x373b, 0x10CA),
    (0x373b, 0x10CB),
    (0x373b, 0x10CC),
    (0x373b, 0x10E7),
    (0x373b, 0x10E8),
    (0x373b, 0x10E9),
    (0x373b, 0x10FD),
    (0x373b, 0x1106),
    (0x373b, 0x1107),
    (0x373b, 0x110D),
    (0x373b, 0x110E),
    (0x373b, 0x1115),
    (0x373b, 0x1116),
    (0x373b, 0x1117),
    (0x373b, 0x111B),
    (0x373b, 0x1135),
    (0x373b, 0x113E),
    (0x373b, 0x113F),
    (0x373b, 0x1149),
    (0x373b, 0x114A),
    (0x373b, 0x114B),
    (0x373b, 0x114C),
    (0x373b, 0x1157),
    (0x373b, 0x1158),
    (0x373b, 0x1159),
    (0x373b, 0x115B),
    (0x373b, 0x115C),
    (0x373b, 0x115D),
    (0x373b, 0x115E),
    (0x373b, 0x11A0),
    (0x373b, 0x11A6),
    (0x373b, 0x11A7),
    (0x373b, 0x11A9),
    (0x373b, 0x11AA),
    (0x373b, 0x11AB),
    (0x373b, 0x11B3),
    (0x373b, 0x11C8),
    (0x373b, 0x11CC),
    (0x373b, 0x11CD),
    (0x373b, 0x11CE),
    (0x373b, 0x11CF),
    (0x373b, 0x11D2),
    (0x373b, 0x11DD),
    (0x373b, 0x11E3),
    (0x373b, 0x11E5),
    (0x373b, 0x11E7),
    (0x373b, 0x11EC),
    (0x373b, 0x11ED),
    (0x373b, 0x11F0),
    (0x373b, 0x11F2),
    (0x373b, 0x11F3),
    (0x373b, 0x11F4),
    (0x373b, 0x11F5),
    (0x373b, 0x11F6),
    (0x373b, 0x11F7),
    (0x373b, 0x11F9),
    (0x373b, 0x11FD),
    (0x373b, 0x11FE),
    (0x373b, 0x1201),
    (0x373b, 0x120A),
    (0x373b, 0x120B),
    (0x373b, 0x120D),
    (0x373b, 0x120E),
    (0x373b, 0x121F),
    (0x373b, 0x1230),
    (0x373b, 0x1245),
    (0x373b, 0x1246),
    (0x373b, 0x1248),
    (0x373b, 0x1249),
    (0x373b, 0x124A),
    (0x373b, 0x124E),
    (0x373b, 0x1256),
    (0x373b, 0x125A),
    (0x373b, 0x1266),
    (0x373b, 0x1269),
    (0x373b, 0x126C),
    (0x373b, 0x126D),
    (0x373b, 0x126E),
    (0x373b, 0x126F),
    (0x373b, 0x1270),
    (0x373b, 0x1271),
    (0x373b, 0x1272),
    (0x373b, 0x1273),
    (0x373b, 0x1274),
    (0x373b, 0x1279),
    (0x373b, 0x127A),
    (0x373b, 0x127C),
    (0x373b, 0x127E),
    (0x373b, 0x127F),
    (0x373b, 0x1285),
    (0x373b, 0x1286),
    (0x373b, 0x1289),
    (0x373b, 0x128A),
    (0x373b, 0x128B),
    (0x373b, 0x128C),
    (0x373b, 0x128D),
    (0x373b, 0x128E),
    (0x373b, 0x1292),
    (0x373b, 0x1296),
    (0x373b, 0x129B),
    (0x373b, 0x129C),
    (0x373b, 0x129D),
    (0x373b, 0x12A2),
    (0x373b, 0x12A7),
    (0x373b, 0x12A8),
    (0x373b, 0x12AB),
    (0x373b, 0x12AF),
    (0x373b, 0x12B0),
    (0x373b, 0x12B3),
    (0x373b, 0x12B4),
    (0x373b, 0x12BF),
    (0x373b, 0x12C6),
    (0x373b, 0x12CC),
    (0x373b, 0x12D7),
    (0x373b, 0x12F7),
    (0x373b, 0x12F9),
    (0x373b, 0x12FA),
    (0x373b, 0x12FB),
    (0x373b, 0x12FF),
    (0x373b, 0x1316),
    (0x373b, 0x131A),
    (0x373b, 0x132A),
    (0x373b, 0x132B),
    (0x373b, 0x133B),
    (0x373b, 0x1340),
    (0x373b, 0x1341),
    (0x373b, 0x1342),
    (0x373b, 0x1358),
    (0x373b, 0x1359),
    (0x373b, 0x1363),
    (0x3554, 0xF50A),
    (0x3554, 0xF50B),
    (0x3554, 0xF58D),
    (0x3554, 0xFB12),
    (0x3554, 0xF511),
    (0x3554, 0xFB51),
    (0x3554, 0xFB50),
    (0x3554, 0xFB49),
    (0x3554, 0xFB4A),
    (0x3554, 0xFB4B),
    (0x3554, 0xFB53),
    (0x3554, 0xFB52),
    (0x3554, 0xFB55),
    (0x3554, 0xFB54),
    (0x3554, 0xFB58),
    (0x3554, 0xFB59),
    (0x391D, 0x1005),
    (0x391D, 0x1A05),
    (0x391D, 0x101D),
    (0x391D, 0x1A1A),
    (0x391D, 0x1034),
    (0x391D, 0x1A2F),
    (0x391D, 0x1032),
    (0x391D, 0x102D),
    (0x391D, 0x1036),
    (0x391D, 0x1A31),
    (0x391D, 0x1035),
    (0x391D, 0x1A30),
    (0x391D, 0x1038),
    (0x391D, 0x1A32),
    (0x391D, 0x1039),
    (0x391D, 0x1A33),
    (0x3710, 0x5603),
    (0x3710, 0x5601),
    (0x3710, 0x5407),
    (0x3710, 0x5501),
    (0x3710, 0x5502),
    (0x3710, 0x5503),
    (0x3710, 0x5504),
    (0x3710, 0x3415),
    (0x3710, 0x3501),
    (0x3710, 0x3502),
    (0x3710, 0x3503),
    (0x3710, 0x3504),
    (0x3710, 0x3505),
    (0x3710, 0x3506),
    (0x3710, 0x3507),
    (0x3710, 0x3508),
    (0x3710, 0x3509),
    (0x3710, 0x3510),
    (0x3710, 0x3511),
    (0x3710, 0x3512),
    (0x3710, 0x3513),
    (0x3710, 0x3514),
    (0x3710, 0x3515),
    (0x3710, 0x3516),
    (0x3710, 0x3517),
    (0x3710, 0x3518),
    (0x3710, 0x3519),
    (0x3710, 0x3520),
    (0x3710, 0x3521),
    (0x3710, 0x3522),
    (0x3710, 0x3523),
    (0x3710, 0x3524),
    (0x3710, 0x3525),
    (0x3710, 0x3526),
    (0x3710, 0x3527),
    (0x3710, 0x3528),
    (0x3710, 0x3529),
    (0x3710, 0x7501),
    (0x3710, 0x7502),
    (0x3710, 0x7503),
    (0x3710, 0x7504),
    (0x3710, 0x7505),
    (0x3710, 0x7506),
    (0x3710, 0x7507),
    (0x3710, 0x7508),
    (0x3710, 0x7509),
    (0x3710, 0x7510),
    (0x3710, 0x9502),
    (0x3710, 0x9601),
    (0x3710, 0x7601),
    (0x3710, 0x3601),
    (0x3710, 0x7602),
    (0x3710, 0x7604),
    (0x3710, 0x3603),
    (0x3710, 0x7603),
    (0x3710, 0x9503),
    (0x3710, 0x3611),
    (0x3710, 0x3604),
    (0x3710, 0x3605),
    (0x3710, 0x3606),
    (0x3710, 0x3607),
    (0x3710, 0x3608),
    (0x3710, 0x3609),
    (0x3710, 0x3612),
    (0x3710, 0x3613),
    (0x3710, 0x3614),
    (0x3710, 0x3615),
    (0x3710, 0x3618),
    (0x3710, 0x3619),
    (0x3710, 0x3610),
    (0x3710, 0x7605),
    (0x3554, 0xF5F4),
    (0x3554, 0xF515),
    (0x3554, 0xFB43),
    (0x3554, 0xFB44),
    (0x3554, 0xF50E),
    (0x3554, 0xF516),
    (0x3554, 0xF809),
    (0x3554, 0xF59F),
    (0x3554, 0xF5A0),
    (0x3554, 0xF5B2),
    (0x3554, 0xF5B3),
    (0x3554, 0xF5B5),
    (0x3554, 0xFB35),
    (0x3554, 0xFB36),
    (0x3554, 0xFB45),
    (0x3554, 0xFB47),
    (0x3554, 0xFB48),
    (0x3554, 0xFB5E),
    (0x3554, 0xFB5F),
    (0x3554, 0xF564),
    (0x3554, 0xF567),
    (0x3554, 0xF545),
    (0x3554, 0xF566),
    (0x3554, 0xF546),
    (0x3554, 0xFB26),
    (0x3554, 0xFB23),
    (0x3554, 0xFB25),
    (0x260D, 0x1108),
    (0x260D, 0x1114),
    (0x260D, 0x1115),
    (0x260D, 0x1135),
    (0x260D, 0x1156),
    (0x260D, 0x1163),
    (0x260D, 0x1219),
    (0x260D, 0x1227),
    (0x260D, 0x1238),
    (0x260D, 0x1246),
    (0x260D, 0x1257),
    (0x260D, 0x1258),
    (0x260D, 0x1261),
    (0x260D, 0x1288),
    (0x260D, 0x1333),
    (0x3554, 0xF54B),
    (0x3554, 0xF575),
    (0x3554, 0xF548),
    (0x3554, 0xF577),
    (0x3554, 0xF576),
    (0x3554, 0xF549),
    (0x3554, 0xF54D),
    (0x3554, 0xF54C),
    (0x3554, 0xF54F),
    (0x3554, 0xFB1E),
    (0x3554, 0xFB1D),
];
const ATK_KB: &[(u16, &str)] = &[
    (0x1012, "ATK Z87 Pro"),
    (0x1013, "ATK Z87 Pro"),
    (0x1023, "YOGO Q75"),
    (0x1029, "VGN S87"),
    (0x10DA, "ATK TV88"),
    (0x118D, "ATK S99"),
    (0x118F, "ATK S87"),
    (0x11FB, "ATK TV99"),
    (0x305F, "ATK V100"),
    (0x3060, "ATK V100 Pro"),
    (0x4288, "ATK TV108"),
];
const AULA_MODELS: &[([u8; 6], &str)] = &[
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x58], "AULA F99 Pro"),
    ([0x03, 0x00, 0x00, 0x00, 0x02, 0x12], "LINGBAO K98"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x15], "MCHOSE G75 Pro"),
    ([0x03, 0x00, 0x00, 0x00, 0x00, 0xCD], "AULA F75"),
    ([0x03, 0x00, 0x00, 0x00, 0x03, 0xA2], "KZZI K75 V2"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0xC7], "MCHOSE KX75"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x44], "KZZI K75 Lite"),
    ([0x03, 0x00, 0x00, 0x00, 0x03, 0xF3], "KZZI I98"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x68], "KZZI I75"),
    ([0x03, 0x00, 0x00, 0x00, 0x03, 0xBB], "KZZI Z75"),
    ([0x03, 0x00, 0x00, 0x00, 0x00, 0xA2], "LEOBOG Hi75"),
    ([0x03, 0x00, 0x00, 0x00, 0x00, 0x9B], "LEOBOG Hi75 RGB"),
    ([0x03, 0x00, 0x00, 0x00, 0x00, 0xA3], "LEOBOG Hi75C Pro"),
    ([0x03, 0x00, 0x00, 0x00, 0x00, 0x65], "LEOBOG A75"),
    ([0x03, 0x00, 0x00, 0x00, 0x03, 0x3C], "LEOBOG A98"),
    ([0x03, 0x00, 0x00, 0x00, 0x00, 0xCA], "LEOBOG Hi8"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x3F], "LEOBOG Hi8SE"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x8D], "LEOBOG Hi86"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x21], "LEOBOG Hi98"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0xAD], "LANGTU L18"),
    ([0x03, 0x00, 0x00, 0x00, 0x02, 0x1C], "MCHOSE G87"),
    ([0x03, 0x00, 0x00, 0x00, 0x00, 0x77], "MCHOSE K99"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0xDF], "MCHOSE K99 V2"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x32], "MCHOSE G98"),
    ([0x03, 0x00, 0x00, 0x00, 0x00, 0xD6], "MCHOSE X75"),
    ([0x0A, 0x00, 0x00, 0x00, 0x00, 0x03], "MCHOSE G98 Pro"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0xC6], "MCHOSE X75 V2"),
    ([0x0A, 0x00, 0x00, 0x00, 0x00, 0x18], "MCHOSE G98 V2"),
    ([0x0A, 0x00, 0x00, 0x00, 0x00, 0x2B], "MCHOSE UT98"),
    ([0x0A, 0x00, 0x00, 0x00, 0x00, 0x01], "MCHOSE Z75"),
    ([0x0A, 0x00, 0x00, 0x00, 0x00, 0x09], "MCHOSE Z75S"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x74], "MCHOSE GX87"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0xED], "MCHOSE GX87 V2"),
    ([0x03, 0x00, 0x00, 0x00, 0x01, 0x35], "MCHOSE K87"),
    ([0x03, 0x00, 0x00, 0x00, 0x03, 0x35], "MCHOSE G75 V2"),
    ([0x0A, 0x00, 0x00, 0x00, 0x00, 0x34], "MCHOSE G87 V2"),
];
const NINJUTSO: &[u16] = &[
    0xAE1C, 0xAE11, 0xAE12, 0xAE13, 0xAE14, 0xAE15, 0xAE16, 0xAE8A, 0xAE8C,
];
const SPRIME: &[u16] = &[0xAC1C, 0xAD8C, 0xAC11, 0xAC12, 0xAC13];
const LAMZU_BOOT: &[u16] = &[
    0x0002, 0x0004, 0x0006, 0x0008, 0x000a, 0x0012, 0x0018, 0x002f, 0x0033, 0x0037, 0x0041, 0x0043,
];

#[derive(Clone, Copy)]
struct F83Model {
    vendor: u16,
    product: u16,
    name: &'static str,
    cable: bool,
    old: bool,
    strict: bool,
    clamp: bool,
    interface: i8,
    receiver: i32,
    brand_only: bool,
}
const F83_MODELS: &[F83Model] = &[
    F83Model {
        vendor: 0x36a7,
        product: 0xA880,
        name: "WLmouse Beast X Max",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA887,
        name: "WLmouse Beast X",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA868,
        name: "WLmouse Beast X Mini Pro",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA882,
        name: "WLmouse",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x373E,
        product: 0x0065,
        name: "WLmouse",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA863,
        name: "WLmouse Huan",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA864,
        name: "WLmouse Huan",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA863,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA859,
        name: "WLmouse Huan M",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA863,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA866,
        name: "WLmouse Beast Miao",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA867,
        name: "WLmouse Beast Miao",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA866,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA869,
        name: "WLmouse Beast X Mini Pro",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA868,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA870,
        name: "WLmouse Beast X Pro",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA871,
        name: "WLmouse Beast X Pro",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA870,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA872,
        name: "WLmouse Strider",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA873,
        name: "WLmouse Strider",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA872,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA874,
        name: "WLmouse Ying",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA875,
        name: "WLmouse Ying",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA874,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA878,
        name: "WLmouse Sword X",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA879,
        name: "WLmouse Sword X",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA878,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA881,
        name: "WLmouse Beast X Max",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA880,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA883,
        name: "WLmouse Beast X",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA884,
        name: "WLmouse Beast X",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA883,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA885,
        name: "WLmouse Beast X Mini",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA886,
        name: "WLmouse Beast X Mini",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA885,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA860,
        name: "WLmouse Beast G",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA861,
        name: "WLmouse Beast G",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA860,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA856,
        name: "WLmouse Beast X V2",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x36a7,
        product: 0xA857,
        name: "WLmouse Beast X V2",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: -1,
        receiver: 0xA856,
        brand_only: false,
    },
    F83Model {
        vendor: 0x373E,
        product: 0x001E,
        name: "LAMZU Maya X",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x373E,
        product: 0x001C,
        name: "LAMZU Maya X",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x001E,
        brand_only: false,
    },
    F83Model {
        vendor: 0x37B0,
        product: 0x0010,
        name: "LAMZU Inca",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x37B0,
        product: 0x0009,
        name: "LAMZU Inca",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0010,
        brand_only: false,
    },
    F83Model {
        vendor: 0x2023,
        product: 0xF013,
        name: "MCHOSE A5 Pro Max",
        cable: false,
        old: false,
        strict: false,
        clamp: true,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x2023,
        product: 0xF015,
        name: "MCHOSE A5 Pro Max",
        cable: false,
        old: false,
        strict: false,
        clamp: true,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x2023,
        product: 0xF019,
        name: "MCHOSE A5 Pro Max",
        cable: true,
        old: false,
        strict: false,
        clamp: true,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x2023,
        product: 0xF017,
        name: "MCHOSE A5 Pro",
        cable: true,
        old: false,
        strict: false,
        clamp: true,
        interface: 2,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x2023,
        product: 0xF022,
        name: "MCHOSE AX5 Pro Max",
        cable: true,
        old: false,
        strict: false,
        clamp: true,
        interface: 2,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x2023,
        product: 0xF024,
        name: "MCHOSE AX5 Pro",
        cable: false,
        old: false,
        strict: false,
        clamp: true,
        interface: 2,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x2023,
        product: 0xF026,
        name: "MCHOSE AX5 Pro",
        cable: true,
        old: false,
        strict: false,
        clamp: true,
        interface: 2,
        receiver: 0xF024,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3854,
        name: "G-Wolves",
        cable: false,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x373E,
        product: 0x0016,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x373E,
        product: 0x001D,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0001,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0003,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x000B,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x000C,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x000D,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x000E,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x000F,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0013,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0015,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0019,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x001B,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x001E,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0023,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0027,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x002A,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x002B,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x002E,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0032,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0036,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x003B,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x003F,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0048,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0054,
        name: "LAMZU",
        cable: false,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0005,
        name: "LAMZU Tachi",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x000C,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0007,
        name: "LAMZU Paro",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x000E,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0011,
        name: "LAMZU Maya",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0015,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0017,
        name: "LAMZU Thorn",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x001B,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x001C,
        name: "LAMZU Tachi Lite",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x001E,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x001F,
        name: "LAMZU Maya X V2",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: -1,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0021,
        name: "LAMZU Thorn V2",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0023,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0025,
        name: "LAMZU Atlantis OG Champion",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0027,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0028,
        name: "LAMZU Atlantis Mini",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x002A,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x002C,
        name: "LAMZU Maya M",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x002E,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0030,
        name: "LAMZU Thorn V2",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0032,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0034,
        name: "LAMZU",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0036,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0038,
        name: "LAMZU",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0036,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x003A,
        name: "LAMZU Maya X",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x003B,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x003C,
        name: "LAMZU Maya",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0036,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x003E,
        name: "LAMZU Atlantis Mini",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x003F,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0040,
        name: "LAMZU Thorn V2",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x002E,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0042,
        name: "LAMZU Orcus",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0036,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0044,
        name: "LAMZU Maya X",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0048,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0046,
        name: "LAMZU Atlantis Mini",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0054,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0050,
        name: "LAMZU Maya",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0048,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0052,
        name: "LAMZU Maya M",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0048,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0056,
        name: "LAMZU Orcus V2",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0048,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x0058,
        name: "LAMZU LX11",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0048,
        brand_only: true,
    },
    F83Model {
        vendor: 0x37b0,
        product: 0x005A,
        name: "LAMZU Inca V2",
        cable: true,
        old: false,
        strict: false,
        clamp: false,
        interface: 2,
        receiver: 0x0048,
        brand_only: true,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5418,
        name: "G-Wolves HTS Plus",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5419,
        name: "G-Wolves HTS Plus",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5219,
        name: "G-Wolves HTS Plus Pro",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x4718,
        name: "G-Wolves Lycan",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x4719,
        name: "G-Wolves Lycan",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5618,
        name: "G-Wolves HTXU",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5619,
        name: "G-Wolves HTXU",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3619,
        name: "G-Wolves Fenrir Pro",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3519,
        name: "G-Wolves Fenrir Asym",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x2719,
        name: "G-Wolves HTX Mini",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x4219,
        name: "G-Wolves WARG",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3854,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3817,
        name: "G-Wolves HTM Plus",
        cable: false,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3808,
        name: "G-Wolves HTM Plus",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3817,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x6817,
        name: "G-Wolves HSK Pro 2.0",
        cable: false,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x6808,
        name: "G-Wolves HSK Pro 2.0",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x6817,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5617,
        name: "G-Wolves HTXU",
        cable: false,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5608,
        name: "G-Wolves HTXU",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5617,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3617,
        name: "G-Wolves Fenrir Pro",
        cable: false,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3608,
        name: "G-Wolves Fenrir Pro",
        cable: true,
        old: false,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3617,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3917,
        name: "G-Wolves VUK",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3908,
        name: "G-Wolves VUK",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3917,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7913,
        name: "G-Wolves HT-S2",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7904,
        name: "G-Wolves HT-S2",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x7913,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3717,
        name: "G-Wolves Fenrir Max",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3708,
        name: "G-Wolves Fenrir Max",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3717,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5317,
        name: "G-Wolves HTS Ultra",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5308,
        name: "G-Wolves HTS Ultra",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5317,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7713,
        name: "G-Wolves HTR",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7704,
        name: "G-Wolves HTR",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x7713,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3517,
        name: "G-Wolves Fenrir",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x3508,
        name: "G-Wolves Fenrir",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x3517,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7917,
        name: "G-Wolves HT-S2 Pro",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7908,
        name: "G-Wolves HT-S2 Pro",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x7917,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5817,
        name: "G-Wolves HSK Pro",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5808,
        name: "G-Wolves HSK Pro",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5817,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5807,
        name: "G-Wolves HSK Pro",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x2717,
        name: "G-Wolves HTX Mini",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x2708,
        name: "G-Wolves HTX Mini",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x2717,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5417,
        name: "G-Wolves HTS Plus",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5408,
        name: "G-Wolves HTS Plus",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5417,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5407,
        name: "G-Wolves HTS Plus",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5717,
        name: "G-Wolves HTX",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5708,
        name: "G-Wolves HTX",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5717,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5707,
        name: "G-Wolves HTX",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5917,
        name: "G-Wolves HSK Plus",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5908,
        name: "G-Wolves HSK Plus",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5917,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5907,
        name: "G-Wolves HSK Plus",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7203,
        name: "G-Wolves HSK Lite",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7204,
        name: "G-Wolves HSK Lite",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x7203,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7717,
        name: "G-Wolves HTR Pro",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x7708,
        name: "G-Wolves HTR Pro",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x7717,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5803,
        name: "G-Wolves HSK Pro ACE",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5804,
        name: "G-Wolves HSK Pro ACE",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5803,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5403,
        name: "G-Wolves HTS Plus ACE",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5404,
        name: "G-Wolves HTS Plus ACE",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5403,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5703,
        name: "G-Wolves HTX ACE",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5704,
        name: "G-Wolves HTX ACE",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5703,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5903,
        name: "G-Wolves HSK Plus ACE",
        cable: false,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: -1,
        brand_only: false,
    },
    F83Model {
        vendor: 0x33e4,
        product: 0x5904,
        name: "G-Wolves HSK Plus ACE",
        cable: true,
        old: true,
        strict: true,
        clamp: false,
        interface: -1,
        receiver: 0x5903,
        brand_only: false,
    },
];

impl F83Model {
    fn wl(self) -> bool {
        self.vendor == 0x36a7 || (self.vendor, self.product) == (0x373e, 0x0065)
    }
    fn lamzu(self) -> bool {
        self.vendor == 0x37b0
            || self.vendor == 0x373e && matches!(self.product, 0x0016 | 0x001c | 0x001d | 0x001e)
    }
    fn accepts(self, c: &HidCollectionInfo) -> bool {
        let name = c.product_name.to_ascii_lowercase();
        if self.vendor == 0x33e4 {
            c.feature_len == 65
        } else if self.wl() {
            c.usage_page == 0xffff
                && c.feature_len == 65
                && !name.contains("dfu")
                && !name.contains("boot")
        } else if self.lamzu() {
            (if self.vendor == 0x37b0 {
                c.interface() != Some(0)
            } else {
                c.interface() == Some(2)
            }) && c.feature_len == 65
                && vendor_page(c.usage_page)
                && !name.contains("dfu")
                && !name.contains("boot")
        } else {
            c.usage_page == 0xffff
                && c.feature_len >= 65
                && (self.interface < 0 || c.interface() == Some(self.interface as u8))
        }
    }
}
fn f83_find(c: &HidCollectionInfo) -> Option<F83Model> {
    F83_MODELS
        .iter()
        .find(|m| m.vendor == c.vendor_id && m.product == c.product_id)
        .copied()
        .or_else(|| {
            let (name, iface) = match c.vendor_id {
                0x36a7 if (0xa800..=0xa8ff).contains(&c.product_id) => ("WLmouse", -1),
                0x37b0 if !LAMZU_BOOT.contains(&c.product_id) => ("LAMZU", 2),
                _ => return None,
            };
            Some(F83Model {
                vendor: c.vendor_id,
                product: c.product_id,
                name,
                cable: false,
                old: false,
                strict: false,
                clamp: false,
                interface: iface,
                receiver: -1,
                brand_only: true,
            })
        })
}

#[derive(Clone, Copy)]
enum Protocol {
    BitMouse,
    Compx,
    CompxFramed,
    CompxSplit,
    Vgn,
    Endgame,
    Vaxee,
    Inphic,
    Ajazz,
    F83(F83Model),
    Nordic,
    Realtek,
    Gmouse,
    N87,
    Lingbao,
    Nzxt,
    Cherry,
    Hecate,
    Rapoo,
    RapooGen1,
    Aula,
    MchoseKeyboard,
    MchoseStatus,
    MchoseAudio,
    Mchose4d,
    MchoseConfig,
    MchoseQhw,
}
const COMPX_SPLIT: &[(u16, u16, &str, bool, bool, bool, u16)] = &[
    (0x14a5, 0xc009, "iRocks M31R", true, false, false, 0xc009),
    (0x14a5, 0xc010, "iRocks M31R", false, false, false, 0xc009),
    (0x260d, 0x1074, "DAREU A950", false, false, true, 0x1074),
    (0x260d, 0x1084, "DAREU", false, false, true, 0x1084),
    (
        0x3367,
        0x1961,
        "Endgame Gear XM2we",
        false,
        true,
        true,
        0x1961,
    ),
];

fn vendor_page(page: u16) -> bool {
    page >= 0xff00 || page & 0xff == 0xff
}
fn page_is(got: u16, want: u16) -> bool {
    got == want || got == want.swap_bytes()
}
fn listed_or_unknown(c: &HidCollectionInfo, id: u8) -> bool {
    c.output_ids.is_empty() || c.output_ids.contains(&id)
}
fn compx_shape(c: &HidCollectionInfo) -> bool {
    c.usage_page == 0xff02 && c.usage == 2 && c.input_len == 17 && c.output_len == 17
}
fn ajazz_id(v: u16, p: u16) -> bool {
    matches!(v, 0x249a | 0x248a) && p == 0x5c2f
        || v == 0x248a && matches!(p, 0x5c2e | 0x5d2e | 0x5e2e)
}
fn kb_name(p: u16) -> Option<&'static str> {
    ATK_KB
        .iter()
        .find(|(id, _)| *id == p)
        .map(|(_, name)| *name)
}

fn protocols(c: &HidCollectionInfo) -> Vec<Protocol> {
    use Protocol::*;
    let (v, p, page, u, o, f, i) = (
        c.vendor_id,
        c.product_id,
        c.usage_page,
        c.usage,
        c.output_len,
        c.feature_len,
        c.input_len,
    );
    let id = (v, p);
    let name = c.product_name.to_ascii_lowercase();
    let found = if ajazz_id(v, p) {
        (o >= 32
            && i >= 32
            && (c.interface() == Some(2) || page == 1 && u == 0 && o >= 33 && i >= 33))
            .then_some(Ajazz)
    } else if id == (0x3554, 0xfa09) {
        (page == 0xff02 && u == 2 && i == 20 && o == 20 && f == 0 && listed_or_unknown(c, 0x13))
            .then_some(Aula)
    } else if COMPX_FRAMED.contains(&id) {
        compx_shape(c).then_some(CompxFramed)
    } else if COMPX_OFFICIAL.contains(&id) && compx_shape(c) {
        Some(CompxFramed)
    } else if let Some(model) = f83_find(c) {
        if model.accepts(c) {
            Some(F83(model))
        } else if matches!(id, (0x33e4, 0x3854 | 0x4719)) && compx_shape(c) {
            Some(CompxFramed)
        } else {
            None
        }
    } else if matches!(id, (0xa8a5, 0x2255 | 0x2266) | (0xa8a4, 0x2266 | 0x2355))
        || id == (0xa8a4, 0x2255) && matches!(name.trim(), "mchose g7" | "mchose g7 pro")
    {
        if page != 0xff01 || u != 0x10 {
            None
        } else if matches!(id, (0xa8a5, 0x2255) | (0xa8a4, 0x2355))
            && o >= 64
            && c.output_ids.contains(&0xf0)
        {
            Some(N87)
        } else if id != (0xa8a4, 0x2355) && o >= 65 && listed_or_unknown(c, 0) {
            Some(Gmouse)
        } else {
            None
        }
    } else if COMPX_SPLIT.iter().any(|&(a, b, ..)| (a, b) == id) {
        (page_is(page, 0xff02) && u == 2 && f >= 17).then_some(CompxSplit)
    } else if v == 0x1915 && (NINJUTSO.contains(&p) || SPRIME.contains(&p)) {
        (page == 0xffa0 && f >= 32).then_some(Nordic)
    } else if v == 0x5253 || v == 0x41e4 && matches!(p, 0x1101 | 0x1102) {
        (page == 0xff01 && f >= 21).then_some(Realtek)
    } else if v == 0x3837 {
        return mchose_protocols(c);
    } else if v == 0x41e4 && matches!(p, 0x2001 | 0x2004) {
        (page == 0xff02 && i >= 20 && o >= 20 && listed_or_unknown(c, 0x13))
            .then_some(MchoseKeyboard)
    } else if id == (0x3151, 0x402d) {
        (c.interface() == Some(2) && page == 0xffff && u == 2 && f == 65).then_some(Lingbao)
    } else if v == 0x1e71 && matches!(p, 0x2101 | 0x2129) {
        (page == 0xffca && u == 1 && o >= 64).then_some(Nzxt)
    } else if v == 0x046a && matches!(p, 0x01e4 | 0x01e2) {
        (page == 0xff1c && u == 0x92 && o >= 64).then_some(Cherry)
    } else if id == (0x35bb, 0xd00b) {
        (page == 0xff1c && u == 0x92 && o >= 64).then_some(Hecate)
    } else if v == 0x24ae && matches!(p, 0x1231 | 0x4431) {
        (page >= 0xff00 && o >= 33).then_some(RapooGen1)
    } else if v == 0x24ae
        && !rapoo_listened_keyboard(p)
        && !super::hid_pushes::RAPOO_MICE
            .iter()
            .any(|(a, b, _)| *a == p || *b == p)
        && vendor_page(page)
        && o >= 8
        && c.output_ids.contains(&0xba)
    {
        Some(Rapoo)
    } else if id == (0x373b, 0x1216) {
        (page == 0xff05 && u == 1 && o == 64 && listed_or_unknown(c, 8)).then_some(BitMouse)
    } else if v == 0x373b && page == 0xff05 && o >= 64 {
        Some(BitMouse)
    } else if v == 0x373b && matches!(p, 0x1119 | 0x111a) && page == 0xff04 {
        Some(Compx)
    } else if id == (0x320f, 0x5088) && page == 0xff1c && o >= 64 {
        Some(Vgn)
    } else if v == 0x373b && kb_name(p).is_some() {
        (page == 0xff1c && u == 0x92 && o >= 64).then_some(Vgn)
    } else if v == 0x3367 && page == 0xff01 && f >= 17 {
        Some(Endgame)
    } else if (v == 0x3057 || v == 0x3710 && matches!(p, 0x9604 | 0x5602 | 0x9605))
        && page == 0xff05
        && f >= 6
    {
        Some(Vaxee)
    } else if v == 0x248a && matches!(p, 0x5b2e | 0x5b2f) && f >= 33
        || v == 0x249a && page >= 0xff00 && f >= 33
    {
        Some(Inphic)
    } else {
        None
    };
    found.into_iter().collect()
}

fn mchose_protocols(c: &HidCollectionInfo) -> Vec<Protocol> {
    use Protocol::*;
    let (p, n, page, u, f, o) = (
        c.product_id,
        c.product_name.to_ascii_lowercase(),
        c.usage_page,
        c.usage,
        c.feature_len,
        c.output_len,
    );
    if p == 0x1012 || p == 0x6008 || MCHOSE_UPDATE.contains(&p) || n.contains("boot") {
        return vec![];
    }
    let output = |id| c.output_ids.contains(&id);
    let real = page == 0xff01
        && f >= 21
        && (c.feature_ids.contains(&0x11) || c.feature_ids.contains(&0x12));
    if p == 0x100c {
        return (page == 0xff01 && u == 1 && matches!(f, 21 | 65) && c.feature_ids.contains(&0x11))
            .then_some(Realtek)
            .into_iter()
            .collect();
    }
    if matches!(p, 0x3033 | 0x200e | 0x2015 | 0x2020 | 0x2021) {
        return (page == 1 && u == 0 && o >= 65 && output(0))
            .then_some(MchoseConfig)
            .into_iter()
            .collect();
    }
    if p == 0x201b {
        return (page == 0xff02 && o >= 20 && output(0x13))
            .then_some(MchoseKeyboard)
            .into_iter()
            .collect();
    }
    let audio = matches!(
        p,
        0x600a | 0x6045 | 0x6009 | 0x600d | 0x6011 | 0x6013 | 0x6003 | 0x60c4 | 0x60c6
    ) || n.contains("headset")
        || n.contains("headphone")
        || n.contains("speaker");
    let keyboard = matches!(p, 0x1015 | 0x2023 | 0x2025) || n.contains("keyboard");
    let mouse = n.contains("mouse");
    let out55 = output(0x55) || audio && c.output_ids.is_empty() && c.input_ids.contains(&0x55);
    let mut ways = Vec::new();
    if matches!(p, 0x1015 | 0x2023 | 0x2025)
        && !n.contains("ch585")
        && page == 0xff80
        && u == 1
        && o >= 9
        && output(0x4d)
    {
        ways.push(MchoseQhw);
    }
    if !audio
        && !keyboard
        && matches!(
            p,
            0x1001 | 0x100a | 0x100b | 0x1020 | 0x4015 | 0x4018 | 0x4019 | 0x4021 | 0x4022 | 0x4023
        )
        && real
    {
        ways.push(Realtek);
    }
    if !audio && !keyboard && matches!(page, 0xff01 | 0xff0b) && u != 0x10 && output(0x4d) {
        ways.push(Mchose4d);
    }
    if !audio && !keyboard && page == 0xff01 && u == 0x10 && o >= 65 && output(0) {
        ways.push(Gmouse);
    }
    if !keyboard && !mouse && !matches!(p, 0x600a | 0x6045) && page >= 0xff00 && o >= 64 && out55 {
        ways.push(MchoseAudio);
    }
    if page >= 0xff00 && o >= 64 && out55 {
        ways.push(MchoseStatus);
    }
    ways
}

#[derive(Clone)]
struct Reading {
    percent: Option<u8>,
    charging: Option<bool>,
    name: Option<String>,
    kind: DeviceKind,
    product: Option<u16>,
    /// The receiver says its device is asleep; the level is the last one it had.
    asleep: bool,
}
fn level(percent: u8, charging: Option<bool>, kind: DeviceKind) -> Reading {
    Reading {
        percent: Some(percent),
        charging,
        name: None,
        kind,
        product: None,
        asleep: false,
    }
}
fn mouse(p: u8, c: Option<bool>) -> Reading {
    level(p, c, DeviceKind::Mouse)
}
fn keyboard(p: u8, c: Option<bool>) -> Reading {
    level(p, c, DeviceKind::Keyboard)
}
fn headset(p: u8, c: Option<bool>) -> Reading {
    level(p, c, DeviceKind::Headphones)
}
fn named(mut r: Reading, n: impl Into<String>) -> Reading {
    r.name = Some(n.into());
    r
}
fn sized(len: usize, prefix: &[u8]) -> Vec<u8> {
    let mut q = vec![0; len.max(prefix.len())];
    q[..prefix.len()].copy_from_slice(prefix);
    q
}
fn ask<T>(
    channel: &mut dyn HidChannel,
    request: &[u8],
    wait: u64,
    parse: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    transact(channel, request, Duration::from_millis(wait), parse)
}
fn feature(
    channel: &mut dyn HidChannel,
    io: &dyn HidIo,
    len: usize,
    request: &[u8],
    wait: u64,
) -> Option<Vec<u8>> {
    if !channel.set_feature(request) {
        return None;
    }
    io.sleep(Duration::from_millis(wait));
    channel.get_feature(request[0], len)
}
fn sum(r: &[u8]) -> u8 {
    r.iter().fold(0u8, |a, b| a.wrapping_add(*b))
}
fn compx_request(cmd: u8) -> Vec<u8> {
    let mut q = sized(17, &[8, cmd]);
    q[16] = 0x55u8.wrapping_sub(sum(&q[..16]));
    q
}
fn compx_frame(r: &[u8], cmd: u8) -> bool {
    r.len() >= 17
        && matches!(r[0], 8 | 9)
        && r[1] == cmd
        && sum(&r[..17]) == 0x55
        && r[2..16].iter().any(|&v| v != 0)
}
fn compx_read(r: &[u8], checked: bool, pulsar: bool) -> Option<Reading> {
    if r.len() < 8
        || r[0] != 8
        || r[1] != 4
        || r[6] > 100
        || pulsar && r[2] != 0
        || checked && !compx_frame(r, 4)
    {
        return None;
    }
    Some(mouse(r[6], Some(r[7] == 1)))
}

fn bit_request(command: u8, target: u8) -> Vec<u8> {
    let mut q = sized(64, &[8, 0, 0x72, 2, 0, target, command, 1]);
    q[1] = sum(&q[2..]);
    q
}
fn bit_reply(r: &[u8], command: u8, nano: Option<u8>) -> Option<u8> {
    if let Some(id) = nano {
        if !(8..=64).contains(&r.len())
            || r[0] != id
            || r[2] != 0
            || r[5] != command
            || r[6] == 0
            || usize::from(r[6]) > r.len() - 7
        {
            return None;
        }
    } else if r.len() < 8 || r[0] != 8 || r[1] != 0x72 || r[2] != 0 || r[5] != command {
        return None;
    }
    if command == 7
        && (r[7] > 100
            || nano.is_none()
                && (r.len() < 10 || r[7] == 0 && u16::from_le_bytes([r[8], r[9]]) < 2000))
    {
        return None;
    }
    Some(r[7])
}
fn bit_mouse(c: &HidCollectionInfo, ch: &mut dyn HidChannel) -> Option<Reading> {
    let nano = if c.product_id == 0x1216 {
        if !(8..=64).contains(&c.input_len) || c.input_ids.len() != 1 {
            return None;
        }
        c.input_ids.iter().next().copied()
    } else {
        None
    };
    for &target in if nano.is_some() { &[1u8][..] } else { &[1, 0] } {
        let wait = if nano.is_some() { 1000 } else { 500 };
        if let Some(p) = ask(ch, &bit_request(7, target), wait, |r| bit_reply(r, 7, nano)) {
            let charging = ask(ch, &bit_request(0x0f, target), wait, |r| {
                bit_reply(r, 0x0f, nano)
            })
            .map(|s| s == 1);
            return Some(named(mouse(p, charging), "ATK / VXE"));
        }
    }
    None
}
fn aula_request(cmd: u8) -> Vec<u8> {
    let mut q = sized(20, &[0x13, cmd, 1]);
    q[19] = sum(&q[..19]);
    q
}
fn aula_checked(r: &[u8]) -> bool {
    r.len() >= 20 && r[0] == 0x13 && sum(&r[..19]) == r[19]
}
fn aula_model(r: &[u8]) -> Option<&'static str> {
    if !aula_checked(r) || r[1..4] != [5, 1, 0] || r[..20] == aula_request(5) {
        return None;
    }
    AULA_MODELS
        .iter()
        .find(|(code, _)| r[5..11] == *code)
        .map(|(_, name)| *name)
}
fn aula_level(r: &[u8], mchose: bool) -> Option<Reading> {
    if !aula_checked(r) || r[2..4] != [1, 0] {
        return None;
    }
    let at = if r[1] == 0x0a && r[4] == 4 && r[5] == 5 {
        6
    } else if r[1] == 0x4a && r[4] == 2 {
        5
    } else {
        return None;
    };
    if r[at] > 100 || mchose && (r[at + 1] >> 4 > 1 || r[at + 1] & 15 > 1) {
        return None;
    }
    Some(keyboard(
        r[at],
        Some(if mchose {
            r[at + 1] >> 4 == 1 && r[at] < 100
        } else {
            r[at + 1] & 0xf0 != 0
        }),
    ))
}
fn aula(
    ch: &mut dyn HidChannel,
    mchose: bool,
    known: Option<&str>,
    tries: usize,
) -> Option<Reading> {
    let mut name = known.map(str::to_owned);
    let cmd = if mchose { 0x4a } else { 5 };
    ch.flush();
    if mchose && name.is_none() {
        ch.write(0, &aula_request(5));
        name = receive(ch, Duration::from_millis(500), aula_model).map(str::to_owned);
    }
    for _ in 0..tries {
        if !ch.write(0, &aula_request(cmd)) {
            return None;
        }
        let r = receive(
            ch,
            Duration::from_millis(if mchose { 1500 } else { 500 }),
            |r| {
                if let Some(n) = aula_model(r) {
                    name = Some(n.to_owned());
                }
                if mchose && r.get(5) == Some(&0) {
                    return None;
                }
                aula_level(r, name.as_deref().is_some_and(|s| s.starts_with("MCHOSE ")))
            },
        );
        if let Some(mut r) = r {
            r.name = name;
            return Some(r);
        }
    }
    None
}
fn f83_reply(m: F83Model, r: &[u8]) -> Option<Option<Reading>> {
    for at in [1, 0] {
        if r.len() < at + if m.old { 6 } else { 8 } {
            continue;
        }
        let marker = r[at];
        let shaped = if m.old {
            r[at + 1..at + 3] == [2, 0x8f]
        } else {
            (r[at + 4] == 0 || m.lamzu() && r[at + 3] == 2) && r[at + 5] == 0x83
        };
        if !shaped || !matches!(marker, 0xa1 | 0xa2) {
            continue;
        }
        if marker == 0xa2 && (m.strict || m.old) {
            return Some(None);
        }
        if marker == 0xa2 && m.clamp {
            continue;
        }
        let (charging, p) = if m.old {
            (r[at + 4], r[at + 5])
        } else {
            (r[at + 6], r[at + 7])
        };
        if marker == 0xa2 && p == 0 && charging == 0 {
            continue;
        }
        if p > 100 && !m.clamp {
            return None;
        }
        return Some(Some(mouse(p.min(100), Some(charging != 0))));
    }
    None
}
fn f83(
    c: &HidCollectionInfo,
    io: &dyn HidIo,
    ch: &mut dyn HidChannel,
    m: F83Model,
) -> Option<Reading> {
    let mut q = vec![0; 65];
    if m.old {
        q[2..5].copy_from_slice(&[2, 0x8f, if m.cable { 0 } else { 1 }]);
    } else {
        q[3..7].copy_from_slice(&[2, 2, 0, 0x83]);
    }
    if ch.set_feature(&q) {
        io.sleep(Duration::from_millis(if m.wl() || m.lamzu() {
            100
        } else {
            34
        }));
        let mut resends = 0;
        for at in 0..15 {
            if at > 0 {
                io.sleep(Duration::from_millis(if m.wl() { 60 } else { 50 }));
            }
            let Some(r) = ch.get_feature(0, c.feature_len.max(65)) else {
                continue;
            };
            if let Some(read) = f83_reply(m, &r) {
                return read.map(|mut b| {
                    if !m.brand_only {
                        b.name = Some(m.name.into());
                    }
                    if m.receiver >= 0 {
                        b.product = Some(m.receiver as u16);
                    }
                    b
                });
            }
            let markers = r.get(..2).unwrap_or(&[]);
            if m.wl() && resends < 4 && markers.contains(&0xa2)
                || m.lamzu() && resends < 5 && !markers.contains(&0xa1)
            {
                if !ch.set_feature(&q) {
                    break;
                }
                io.sleep(Duration::from_millis(if m.wl() { 80 } else { 60 }));
                resends += 1;
            }
        }
    }
    if m.wl() && c.input_len > 0 {
        let mut input = io.open_input(c)?;
        return receive(input.as_mut(), Duration::from_millis(500), |r| {
            [0, 1].into_iter().find_map(|i| {
                let p = r.get(i..i + 4)?;
                (p[..2] == [3, 0] && (1..=100).contains(&p[2]) && p[3] <= 1)
                    .then(|| mouse(p[2], Some(p[3] != 0)))
            })
        });
    }
    None
}

fn nordic(c: &HidCollectionInfo, io: &dyn HidIo, ch: &mut dyn HidChannel) -> Option<Reading> {
    // The legacy settings protocol is safe only on the specifically measured descriptor shape.
    if c.product_id == 0xae1c
        && c.product_name == "Ninjutso Sora V2"
        && c.usage == 1
        && c.feature_len == 704
    {
        if c.feature_sizes.get(&4) != Some(&704)
            || c.feature_sizes.get(&5) != Some(&32)
            || !c
                .feature_sizes
                .values()
                .all(|size| (2..=704).contains(size))
        {
            return None;
        }
        let request = sized(32, &[5, 0x0D, 0, 0, 1, 0, 0, 0x16]);
        let mut profile = 0;
        for _ in 0..2 {
            let reply = feature(ch, io, 32, &request, 15)?;
            if reply.len() != 32 || reply[0] != 5 {
                return None;
            }
            profile = reply[9];
            if profile != 0 {
                break;
            }
        }
        if profile == 0 {
            return None;
        }
        let reply = feature(
            ch,
            io,
            704,
            &sized(704, &[4, 0x26, 0, 0, 1, 0, profile]),
            90,
        )?;
        if reply.len() != 704 || reply[0] != 4 || reply[16] > 100 || reply[17] > 1 {
            return None;
        }
        let checksum: u32 = reply[..701].iter().map(|&b| u32::from(b)).sum();
        if checksum != u32::from(u16::from_le_bytes([reply[702], reply[703]])) {
            return None;
        }
        return Some(mouse(reply[16], Some(reply[17] != 0)));
    }
    let cable = matches!(c.product_id,0xae11..=0xae16|0xac11..=0xac13);
    let r = feature(ch, io, c.feature_len, &sized(32, &[5, 0x15, 0, 0, 1]), 90)?;
    if r.len() < 13 || r[0] != 5 || r[9] > 100 || !cable && r[12] == 0 {
        return None;
    }
    let full = r[11] != 0;
    if r[9] == 0 && !full {
        return (cable && r[10] != 0).then(|| mouse(100, Some(true)));
    }
    Some(mouse(
        if full { 100 } else { r[9] },
        Some((r[10] != 0 || cable) && !full),
    ))
}
fn ajazz_reply(c: &HidCollectionInfo, r: &[u8]) -> Option<Reading> {
    let r = strip_zero(r);
    if r.len() >= 15 && r[0] == 0x10 && r[13] <= 100 {
        if r[14] == 0 && r[13] == 0 {
            return None;
        }
        let mut b = mouse(r[13], Some(r[12] != 0));
        let id = &r[4..8];
        if id == b"M910" {
            b.name = Some("Inphic IN9".into());
        } else if id.iter().all(|b| b.is_ascii_graphic()) {
            b.name = Some(String::from_utf8_lossy(id).into_owned());
        }
        if c.product_id == 0x5c2f && r[14] == 0 {
            b.asleep = true;
        }
        Some(b)
    } else if r.len() >= 3 && r[0] == 0xc0 && r[1] == 1 && r[2] <= 100 {
        Some(mouse(r[2], r.get(3).map(|x| *x != 0)))
    } else {
        None
    }
}
fn gmouse(ch: &mut dyn HidChannel, c: &HidCollectionInfo) -> Option<Reading> {
    if c.vendor_id == 0x3837 && c.product_id == 0x4245 {
        let online = ask(ch, &sized(65, &[0, 0x55, 0xed]), 550, |r| {
            let r = strip_zero(r);
            (r.len() >= 9 && r[..2] == [0xaa, 0xed]).then(|| r[8])
        })?;
        if !matches!(online, 0 | 2) {
            return None;
        }
    }
    ask(
        ch,
        &sized(65, &[0, 0x55, 0x30, 0xa5, 0x0b, 0x2e, 1, 1, 1]),
        800,
        |r| {
            let r = strip_zero(r);
            (r.len() >= 10 && r[..2] == [0xaa, 0x30] && (1..=100).contains(&r[8]))
                .then(|| mouse(r[8], Some(r[9] != 0)))
        },
    )
}

static SEQUENCE: AtomicU8 = AtomicU8::new(1);
fn inphic(c: &HidCollectionInfo, io: &dyn HidIo, ch: &mut dyn HidChannel) -> Option<Reading> {
    for _ in 0..2 {
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed).max(1);
        let q = sized(33, &[0x0c, 1, 0x20, 0, seq]);
        if !ch.set_feature(&q) {
            return None;
        }
        for at in 0..4 {
            io.sleep(Duration::from_millis(if at == 0 { 10 } else { 30 }));
            let Some(r) = ch.get_feature(0x0c, 33) else {
                continue;
            };
            if r.len() < 20 || r[0] != 0x0c || r[2] != 0x20 || r[6] == 0 || r[18] > 100 {
                continue;
            }
            let n = match &r[8..12] {
                b"M263" => Some("Machenike M7 Pro"),
                b"M230" => Some("Machenike M720"),
                b"M285" => Some("Machenike M840"),
                b"M909" => Some("Inphic IN9"),
                _ => None,
            };
            let mut b = mouse(r[18], Some(matches!(r[19], 1 | 2)));
            if let Some(n) = n {
                b.name = Some(n.into());
                if n.starts_with("Machenike") {
                    match r[19] {
                        1 => b.percent = None,
                        2 => b.percent = Some(100),
                        _ => {}
                    }
                }
            }
            return Some(b);
        }
    }
    let _ = c;
    None
}

fn rapoo(
    c: &HidCollectionInfo,
    io: &dyn HidIo,
    ch: &mut dyn HidChannel,
    gen1: bool,
) -> Option<Reading> {
    let request = sized(
        8,
        &[0xba, if c.product_id == 0x4431 { 0xff } else { 0xa5 }, 0xaa],
    );
    let deadline = Instant::now() + Duration::from_millis(1500);
    for _ in 0..4 {
        if Instant::now() >= deadline || !ch.write(0, &request) {
            break;
        }
        let sent = Instant::now();
        let mut busy = false;
        // Bound iterations in the fake and in a driver that returns immediately.
        for _ in 0..if gen1 { 200 } else { 1 } {
            io.sleep(Duration::from_millis(if gen1 { 5 } else { 100 }));
            if Instant::now() >= deadline {
                break;
            }
            let Some(r) = ch.get_input(
                0xba,
                if gen1 {
                    c.input_len.max(33)
                } else {
                    c.input_len
                },
            ) else {
                continue;
            };
            let r = if r.first() == Some(&0xba) {
                &r[1..]
            } else {
                &r[..]
            };
            if r.first() != Some(&1) {
                busy = true;
                continue;
            }
            if gen1 && !busy {
                if sent.elapsed() >= Duration::from_millis(100) {
                    break;
                }
                continue;
            }
            if r.len() >= 3 && matches!(r[1], 1 | 2) {
                return Some(named(
                    mouse(r[2].min(100), Some(r[1] == 2)),
                    if gen1 {
                        "Rapoo VT3 PRO"
                    } else {
                        rapoo_name(c.product_id)
                    },
                ));
            }
            break;
        }
    }
    None
}
fn realtek(c: &HidCollectionInfo, io: &dyn HidIo, ch: &mut dyn HidChannel) -> Option<Reading> {
    let a5 = c.vendor_id == 0x3837 && c.product_id == 0x100c;
    if a5 && !matches!(c.feature_len, 21 | 65) {
        return None;
    }
    let mut previous = None;
    let mut last = None;
    for round in 0..if a5 { 20 } else { 4 } {
        let long = !a5 && c.feature_len >= 65 && (round % 2 == 0);
        let id = if long { 0x12 } else { 0x11 };
        let mut q = vec![
            if a5 { 0 } else { 0xff };
            if c.feature_len >= 65 && a5 || long {
                65
            } else {
                21
            }
        ];
        q[0] = id;
        q[1] = 0xf9;
        q[2..21].fill(0xff);
        let Some(r) = feature(ch, io, c.feature_len.max(q.len()), &q, 90) else {
            continue;
        };
        if r.len() < 13 || r[0] != id || r[1] != 0xf9 {
            continue;
        }
        let a: Vec<u8> = r[2..13].iter().map(|v| v ^ 0xff).collect();
        let vendor = u16::from_le_bytes([a[0], a[1]]);
        let model = u16::from_le_bytes([a[2], a[3]]);
        if !matches!(vendor, 0x5253 | 0x3837 | 0x41e4)
            || a[9] > 100
            || a5 && (vendor == 0x5253 || model == 0)
        {
            continue;
        }
        if !a5 && a[9] == 0 {
            return None;
        }
        let mut b = mouse(
            a[9],
            Some(if c.vendor_id == 0x41e4 {
                a[10] == 1
            } else {
                a[10] != 0
            }),
        );
        b.name = match model {
            0xb0 => Some("MCHOSE L7 Pro"),
            0xb1 => Some("MCHOSE L7 Ultra"),
            0xc0 => Some("MCHOSE L7"),
            0x20 => Some("MCHOSE M7"),
            0x30 => Some("MCHOSE M7 Pro"),
            0x31 => Some("MCHOSE M7 Ultra"),
            0x70 => Some("MCHOSE A7"),
            _ => None,
        }
        .map(str::to_owned);
        if !a5 || previous.as_ref() == Some(&a) {
            return Some(b);
        }
        previous = Some(a);
        last = Some(b);
    }
    last
}

fn mchose4d(r: &[u8]) -> Option<Reading> {
    if r.len() < 9 || r[..2] != [0x4d, 1] || r[2] > 1 || r[4..6] != [0, 9] || r[8] == 0xff {
        return None;
    }
    let len = r[3] as usize;
    let end = 8 + len;
    if len < 14
        || end + r[2] as usize > r.len()
        || r[2] == 1 && r[2..end].iter().fold(0, |x, b| x ^ b) != r[end]
        || r[8..10] != [0x37, 0x38]
        || r[18] == 0
        || !(1..=100).contains(&r[20])
    {
        return None;
    }
    Some(mouse(r[20], Some(r[19] == 1)))
}
fn mchose_audio(r: &[u8]) -> Option<Reading> {
    if r.len() < 11 || r[..2] != [0x55, 0xaa] || r[5..8] != [0, 1, 0x0b] {
        return None;
    }
    let flags = r[3];
    let length = r[4] as usize;
    if flags > 1 || length < 3 || r.len() < 8 + length {
        return None;
    }
    let check = r[3..8 + length - 1].iter().fold(0, |a, b| a ^ b);
    if r[8 + length - 1] != if flags == 1 { check } else { 0 } || r[8] == 0 || r[9] & 0x7f > 100 {
        return None;
    }
    Some(headset(r[9] & 0x7f, Some(r[9] & 0x80 != 0)))
}
fn mchose_status(c: &HidCollectionInfo, r: &[u8]) -> Option<Reading> {
    if r.len() < 4 || r[..2] != [0x55, 0x65] {
        return None;
    }
    if matches!(c.product_id, 0x600a | 0x6045) {
        return match r[3] {
            2 if r[2] <= 100 => Some(headset(r[2], Some(false))),
            0 if r[2] == 1 => None,
            0 | 3 => Some(Reading {
                percent: None,
                charging: Some(true),
                name: None,
                kind: DeviceKind::Headphones,
                product: None,
                asleep: false,
            }),
            _ => None,
        };
    }
    if !matches!(r[3], 2 | 3 | 4) || r[2] > 100 {
        return None;
    }
    Some(level(
        r[2],
        Some(r[3] == 3),
        match DeviceKind::named(&c.product_name) {
            DeviceKind::Other => DeviceKind::Mouse,
            k => k,
        },
    ))
}
fn status_block(r: &[u8], cherry: bool) -> Option<Reading> {
    (r.len() >= 10 && r[0] == 4 && r[3] == 0x1a && r[8] <= 100).then(|| {
        level(
            r[8],
            Some(if cherry { r[9] & 1 != 0 } else { r[9] == 1 }),
            if cherry {
                DeviceKind::Keyboard
            } else {
                DeviceKind::Mouse
            },
        )
    })
}
fn split(
    c: &HidCollectionInfo,
    cols: &[&HidCollectionInfo],
    io: &dyn HidIo,
    ch: &mut dyn HidChannel,
) -> Option<Reading> {
    let &(_, _, name, online, status, data, pid) = COMPX_SPLIT
        .iter()
        .find(|&&(v, p, ..)| (v, p) == (c.vendor_id, c.product_id))?;
    let other = cols
        .iter()
        .find(|r| page_is(r.usage_page, 0xff01) && r.usage == 0 && r.input_len >= 17)?;
    let mut input = io.open_input(other)?;
    if online {
        input.flush();
        if !ch.set_feature(&compx_request(3)) {
            return None;
        }
        if !receive(input.as_mut(), Duration::from_millis(500), |r| {
            (compx_frame(r, 3) && r[2] == 0).then(|| r[6] == 1)
        })? {
            return None;
        }
    }
    input.flush();
    if !ch.set_feature(&compx_request(4)) {
        return None;
    }
    let mut b = receive(input.as_mut(), Duration::from_millis(600), |r| {
        (compx_frame(r, 4)
            && r[6] <= 100
            && (!data || r[2] == 0)
            && (!status || r[3] == 0 && r[4] == 0 && (1..=10).contains(&r[5])))
        .then(|| mouse(r[6], Some(r[7] != 0)))
    })?;
    b.product = Some(pid);
    Some(named(b, name))
}
fn read(
    c: &HidCollectionInfo,
    cols: &[&HidCollectionInfo],
    io: &dyn HidIo,
    protocol: Protocol,
    previous: Option<&str>,
    silent: bool,
) -> Option<Reading> {
    use Protocol::*;
    let feature_only = matches!(
        protocol,
        Endgame | Vaxee | Inphic | Nordic | Realtek | Lingbao | F83(_) | CompxSplit
    );
    let mut channel = io.open(&[c], !feature_only).or_else(|| {
        if feature_only {
            io.open(&[c], true)
        } else {
            None
        }
    })?;
    let ch = channel.as_mut();
    let result = match protocol {
        BitMouse => bit_mouse(c, ch),
        Compx => {
            let q = compx_request(4);
            feature(ch, io, c.feature_len.max(17), &q, 0)
                .and_then(|r| compx_read(&r, false, false))
                .or_else(|| ask(ch, &q, 500, |r| compx_read(r, false, false)))
        }
        CompxFramed => ask(ch, &compx_request(4), 600, |r| {
            compx_read(r, true, c.vendor_id == 0x3710)
        })
        .map(|mut b| {
            if matches!((c.vendor_id, c.product_id), (0x3554, 0xf523 | 0xf809)) {
                b.kind = DeviceKind::Keyboard;
            }
            if matches!((c.vendor_id, c.product_id), (0x3554, 0xfb43 | 0xfb44)) {
                b.name = Some("ATTACK SHARK R11 Ultra".into());
            }
            b
        }),
        CompxSplit => split(c, cols, io, ch),
        Vgn => {
            let req = sized(64, &[4, 0, 0, 0x1a, 6]);
            ask(
                ch,
                &req,
                if c.vendor_id == 0x373b { 500 } else { 2500 },
                |r| {
                    if r.len() < 10
                        || r[0] != 4
                        || r[3] != 0x1a
                        || r[8] > 100
                        || r == req
                        || c.vendor_id != 0x373b && r[4] != 6
                    {
                        return None;
                    }
                    if c.vendor_id == 0x373b && c.product_id != 0x1012 && r[8] == 0 {
                        return None;
                    }
                    let charging = if c.vendor_id == 0x373b && c.product_id != 0x1012 {
                        r[9] == 2
                    } else {
                        r[9] != 0
                    };
                    let mut b = keyboard(r[8], Some(charging));
                    b.name = kb_name(c.product_id).map(str::to_owned);
                    Some(b)
                },
            )
        }
        Endgame => {
            let r = feature(
                ch,
                io,
                c.feature_len,
                &sized(c.feature_len, &[0xa1, 0xb4]),
                350,
            )?;
            (r.len() >= 17 && r[..2] == [0xa1, 1] && r[16] <= 100).then(|| mouse(r[16], None))
        }
        Vaxee => {
            let r = feature(
                ch,
                io,
                c.feature_len,
                &sized(c.feature_len, &[0x0e, 0xa5, 0x0b, 1, 1]),
                120,
            )?;
            (r.len() >= 6 && r[0] == 0x0e && r[5] <= 20).then(|| mouse(r[5] * 5, None))
        }
        Inphic => inphic(c, io, ch),
        Ajazz => ask(ch, &sized(33, &[0, 0x10]), 800, |r| ajazz_reply(c, r)),
        F83(m) => f83(c, io, ch, m),
        Nordic => nordic(c, io, ch),
        Realtek => realtek(c, io, ch),
        Gmouse => gmouse(ch, c),
        N87 => ask(ch, &sized(64, &[0xf0, 0x30, 2, 0, 2]), 1500, |r| {
            (r.len() >= 10
                && r[..3] == [0xf0, 0x30, 2]
                && r[4] >= 2
                && r[3] == sum(&r[4..r.len().min(64)])
                && (1..=100).contains(&r[8]))
            .then(|| named(keyboard(r[8], Some(r[9] == 1)), "VGN N87"))
        }),
        Lingbao => {
            let r = feature(ch, io, c.feature_len, &sized(65, &[0, 0xf7]), 50)?;
            (r.len() >= 6 && r[0] == 0 && r[2] == 0 && r[4] == 1 && r[3] <= 100)
                .then(|| mouse(r[3], Some(r[5] == 1)))
        }
        Nzxt => ask(ch, &sized(64, &[0x4e, 2, 0x81, 0, 0xb0]), 1500, |r| {
            if r.len() < 27 || r[..3] != [0x4e, 2, 0x97] {
                return None;
            }
            let p = u16::from_le_bytes([r[17], r[18]]);
            (p <= 100).then(|| mouse(p as u8, Some(r[22] & 1 != 0)))
        }),
        Cherry | Hecate => {
            let cherry = matches!(protocol, Cherry);
            ask(
                ch,
                &sized(64, &[4, 0, 0, 0x1a, if cherry { 4 } else { 0 }]),
                700,
                |r| status_block(r, cherry),
            )
        }
        Rapoo | RapooGen1 => rapoo(c, io, ch, matches!(protocol, RapooGen1)),
        Aula | MchoseKeyboard => aula(
            ch,
            matches!(protocol, MchoseKeyboard),
            previous,
            if silent || matches!(protocol, MchoseKeyboard) {
                1
            } else {
                3
            },
        ),
        MchoseStatus => ask(ch, &sized(64, &[0x55, 0x65, 1]), 400, |r| {
            mchose_status(c, r)
        }),
        MchoseAudio => ask(
            ch,
            &sized(64, &[0x55, 0xaa, 1, 0, 1, 0, 1, 0x0b, 0]),
            400,
            mchose_audio,
        ),
        Mchose4d => ask(
            ch,
            &sized(64, &[0x4d, 1, 1, 0, 0, 9, 0, 0, 8]),
            1500,
            mchose4d,
        ),
        MchoseConfig => ask(
            ch,
            &sized(65, &[0, 0x55, 5, 0, 0x38, 0x38, 0, 0, 0]),
            400,
            |raw| {
                let r = strip_zero(raw);
                if r.len() < 41 || r[..2] != [0xaa, 5] || r[5..7] != [0, 0] {
                    return None;
                }
                let size = r[4] as usize;
                if !(33..=0x38).contains(&size)
                    || r.len() < 8 + size
                    || r[3] != sum(&r[4..8 + size])
                {
                    return None;
                }
                let p = r[40] & 0x7f;
                (1..=100)
                    .contains(&p)
                    .then(|| keyboard(p, Some(r[40] & 0x80 != 0)))
            },
        ),
        MchoseQhw => {
            let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            ask(ch, &[0x4d, 1, 3, 0, 4, 9, 0, seq, 0x0e ^ seq], 400, |r| {
                (r.len() >= 11
                    && r[..8] == [0x4d, 1, 3, 2, 4, 9, 0, seq]
                    && r[8] <= 2
                    && r[9] <= 100)
                    .then(|| keyboard(r[9], Some(r[8] == 1)))
            })
        }
    };
    result
}
fn fallback(c: &HidCollectionInfo, protocol: Protocol) -> &'static str {
    use Protocol::*;
    match protocol {
        BitMouse => "ATK / VXE",
        Compx | CompxFramed | CompxSplit => "Compx",
        Vgn => "VGN",
        Endgame => "Endgame Gear",
        Vaxee if c.vendor_id == 0x3710 => "Pulsar",
        Vaxee => "VAXEE",
        Inphic => "Inphic",
        Ajazz => "AJAZZ",
        F83(model) => model.name,
        Nordic if SPRIME.contains(&c.product_id) => "Sprime PM1",
        Nordic => "Ninjutso Sora V2",
        Realtek | Gmouse | MchoseKeyboard | MchoseStatus | MchoseAudio | Mchose4d
        | MchoseConfig | MchoseQhw => "MCHOSE",
        N87 => "VGN N87",
        Lingbao => "2.4G Wireless Receiver",
        Nzxt => "NZXT Lift Elite",
        Cherry => "CHERRY PIXIU75",
        Hecate => "HECATE G5M Pro",
        Rapoo | RapooGen1 => "Rapoo",
        Aula => "Compx 2.4G keyboard",
    }
}

/// MCHOSE ids in firmware-update mode, never sent to whatever their collections (BrimDeck's MchoseUpdateProducts).
const MCHOSE_UPDATE: &[u16] = &[
    0x1017, 0x2024, 0x2026, 0x200f, 0x2010, 0x2019, 0x201f, 0x2022, 0x3009, 0x300b, 0x3014, 0x3027, 0x3029, 0x3034, 0x303d, 0x301f,
];

/// A receiver and the same mouse on its cable, where the receiver reports the mouse asleep while the cable reads it: the
/// receiver's entry is left out when its cable read the mouse in the same pass (BrimDeck's Dongles.Twins).
pub(super) fn twins(receiver: &HidCollectionInfo, cable: &HidCollectionInfo) -> bool {
    if !receiver.serial.is_empty() && !cable.serial.is_empty() && receiver.serial != cable.serial {
        return false;
    }
    let r = (receiver.vendor_id, receiver.product_id);
    let c = (cable.vendor_id, cable.product_id);
    if F83_MODELS
        .iter()
        .any(|m| m.receiver >= 0 && r == (m.vendor, m.receiver as u16) && c == (m.vendor, m.product))
    {
        return true;
    }
    // WLmouse's cables behind its 1K receiver and its 8K one (373E:0065).
    if (r == (0x36A7, 0xA882) || r == (0x373E, 0x0065))
        && F83_MODELS.iter().any(|m| m.vendor == 0x36A7 && m.cable && c == (m.vendor, m.product))
    {
        return true;
    }
    if r.0 == c.0
        && ((r.0 == 0x0B05 && super::hid_asus::PAIRS.contains(&(r.1, c.1)))
            || (r.0 == 0x1038 && STEELSERIES_MICE.contains(&(r.1, c.1)))
            || (r.0 == 0x38A6 && AULA_TWINS.contains(&(r.1, c.1))))
    {
        return true;
    }
    TWIN_PAIRS.contains(&(r, c))
}

/// An AJAZZ receiver and one of the cables, shared by the models: the same mouse only where both read its name (BrimDeck's
/// Dongles.AjazzShadowed).
pub(super) fn ajazz_twins(receiver: &HidCollectionInfo, cable: &HidCollectionInfo) -> bool {
    matches!((receiver.vendor_id, receiver.product_id), (0x249A | 0x248A, 0x5C2F))
        && matches!((cable.vendor_id, cable.product_id), (0x248A, 0x5C2E | 0x5D2E | 0x5E2E))
}

/// BrimDeck's SteelSeriesMice.Pairs.
const STEELSERIES_MICE: &[(u16, u16)] = &[
    (0x1838, 0x183A), (0x1878, 0x187A), (0x1852, 0x1854), (0x185C, 0x185E), (0x1860, 0x1862), (0x1858, 0x185A), (0x1874, 0x1876),
    (0x1840, 0x1842), (0x1848, 0x184A),
];

/// BrimDeck's AulaMice.Twins: each model's receiver and cable (Brands/Aula.cs Models, those with a receiver).
const AULA_TWINS: &[(u16, u16)] = &[
    (0x28F9, 0x28F7), (0x28FD, 0x28FB), (0x28FD, 0x2F1E), (0x28E9, 0x2EE0), (0x28F9, 0x28E7), (0x28F9, 0x28FF), (0x28F9, 0x2F20),
    (0x28F9, 0x28E8), (0x28F9, 0x2F08), (0x28F9, 0x2F0C), (0x28F9, 0x2F0A), (0x28F9, 0x2F0E), (0x28F9, 0x2F14), (0x28F9, 0x2F18),
    (0x28F9, 0x2EF8), (0x28F9, 0x2EFA), (0x28F9, 0x2EF2), (0x28F9, 0x2EEE), (0x28F9, 0x2EFC), (0x28F9, 0x2EFE), (0x28F9, 0x2EF4),
    (0x28F9, 0x2EF6), (0x28F9, 0x2EEC), (0x28F9, 0x2F12), (0x28F9, 0x2EF0), (0x28F9, 0x2F16), (0x2EE4, 0x2EE2), (0x2EE4, 0x2EE6),
    (0x2EE4, 0x2EE8), (0x2EE4, 0x2EEA), (0x2F04, 0x2F00), (0x2F04, 0x2F02), (0x28F9, 0x2F06), (0x28F9, 0x28EA),
];

/// The rest of BrimDeck's Dongles.Twins, as (receiver, cable) by vendor and product.
const TWIN_PAIRS: &[((u16, u16), (u16, u16))] = &[
    // MCHOSE A5 Pro Max.
    ((0x2023, 0xF013), (0x2023, 0xF019)),
    ((0x2023, 0xF015), (0x2023, 0xF019)),
    // Ninjutso (Nordic ids).
    ((0x1915, 0xAE1C), (0x1915, 0xAE11)), ((0x1915, 0xAE1C), (0x1915, 0xAE12)), ((0x1915, 0xAE1C), (0x1915, 0xAE13)),
    ((0x1915, 0xAE1C), (0x1915, 0xAE14)), ((0x1915, 0xAE1C), (0x1915, 0xAE15)), ((0x1915, 0xAE1C), (0x1915, 0xAE16)),
    ((0x1915, 0xAE8A), (0x1915, 0xAE11)), ((0x1915, 0xAE8A), (0x1915, 0xAE12)), ((0x1915, 0xAE8A), (0x1915, 0xAE13)),
    ((0x1915, 0xAE8A), (0x1915, 0xAE14)), ((0x1915, 0xAE8A), (0x1915, 0xAE15)), ((0x1915, 0xAE8A), (0x1915, 0xAE16)),
    ((0x1915, 0xAE8C), (0x1915, 0xAE11)), ((0x1915, 0xAE8C), (0x1915, 0xAE12)), ((0x1915, 0xAE8C), (0x1915, 0xAE13)),
    ((0x1915, 0xAE8C), (0x1915, 0xAE14)), ((0x1915, 0xAE8C), (0x1915, 0xAE15)), ((0x1915, 0xAE8C), (0x1915, 0xAE16)),
    // Sprime (Nordic ids).
    ((0x1915, 0xAC1C), (0x1915, 0xAC11)), ((0x1915, 0xAC1C), (0x1915, 0xAC12)), ((0x1915, 0xAC1C), (0x1915, 0xAC13)),
    ((0x1915, 0xAD8C), (0x1915, 0xAC11)), ((0x1915, 0xAD8C), (0x1915, 0xAC12)), ((0x1915, 0xAD8C), (0x1915, 0xAC13)),
    // Ninjutso's own (Brands/Ninjutso.cs Pairs).
    ((0x093A, 0xEB02), (0x093A, 0xE010)), ((0x093A, 0xEB01), (0x093A, 0xE020)), ((0x093A, 0xEB01), (0x093A, 0xEA01)),
    ((0x093A, 0xEB03), (0x093A, 0xE021)),
    // iRocks M31R (CompxSplit).
    ((0x14A5, 0xC009), (0x14A5, 0xC010)),
    // NZXT.
    ((0x1E71, 0x2101), (0x1E71, 0x2129)),
    // ATK A9 Air+ and EWEADN (myfinder-device-battery's diagnostics, facts only).
    ((0x373B, 0x1278), (0x373B, 0x1293)),
    ((0x089D, 0x062F), (0x088D, 0x062E)),
    // WLmouse Beast X 8K.
    ((0x36A7, 0xA887), (0x36A7, 0xA884)),
    // LAMZU secondary 1K/shared receivers and the Maya X V2 cross-vendor pair.
    ((0x37B0, 0x000B), (0x37B0, 0x0005)), ((0x37B0, 0x000D), (0x37B0, 0x0007)), ((0x37B0, 0x000F), (0x37B0, 0x0009)),
    ((0x37B0, 0x0013), (0x37B0, 0x0011)), ((0x37B0, 0x0019), (0x37B0, 0x0017)), ((0x37B0, 0x002B), (0x37B0, 0x0028)),
    ((0x37B0, 0x0032), (0x37B0, 0x0040)),
    ((0x373E, 0x001D), (0x373E, 0x001C)),
    ((0x373E, 0x0016), (0x37B0, 0x001F)),
    // Xiberia / CROCIRIS.
    ((0x36F9, 0xAA20), (0x36F9, 0xAA10)), ((0x36F9, 0xAA20), (0x36F9, 0xAA23)), ((0x36F9, 0xAA20), (0x36F9, 0xAA25)),
    ((0x36F9, 0xAA22), (0x36F9, 0xAA21)), ((0x36F9, 0xAA22), (0x36F9, 0xAA27)), ((0x36F9, 0xAA22), (0x36F9, 0xAA28)),
    ((0x36F9, 0xAA06), (0x36F9, 0xAA05)), ((0x36F9, 0xAA09), (0x36F9, 0xAA05)), ((0x36F9, 0xAA06), (0x36F9, 0xAA02)),
    ((0x36F9, 0xAA09), (0x36F9, 0xAA02)), ((0x36F9, 0xAA06), (0x36F9, 0xAA03)), ((0x36F9, 0xAA09), (0x36F9, 0xAA03)),
    ((0x36F9, 0xAA04), (0x36F9, 0xAA02)), ((0x36F9, 0xAA04), (0x36F9, 0xAA03)),
    ((0x3554, 0x1112), (0x3554, 0x1111)),
    ((0x3554, 0xFB1E), (0x3554, 0xFB1D)),
];

/// Explicit receiver/cable pairs in BrimDeck's Dongles.CableWins catalog.
pub(super) fn cable_wins(
    receiver: &HidCollectionInfo,
    cable: &HidCollectionInfo,
    charging: bool,
) -> bool {
    let r = (receiver.vendor_id, receiver.product_id);
    let c = (cable.vendor_id, cable.product_id);
    if !receiver.serial.is_empty() && !cable.serial.is_empty() && receiver.serial != cable.serial {
        return false;
    }
    match (r, c) {
        ((0x3329, 0x4B18 | 0x4B19), (0x3329, 0x4B1A))
        | ((0x36B0, 0x3071), (0x36B0, 0x3075))
        | ((0x36B0, 0x3091), (0x36B0, 0x3098))
        | ((0x36B0, 0x3002), (0x36B0, 0x3004 | 0x3009 | 0x3025))
        | ((0x1532, 0x0565), (0x1532, 0x056E))
        | ((0x1532, 0x0568), (0x1532, 0x0567))
        | ((0x1532, 0x0588), (0x1532, 0x0587))
        | ((0x1532, 0x057A), (0x1532, 0x0579))
        | ((0x1532, 0x0577), (0x1532, 0x0576))
        | ((0x1532, 0x101B), (0x1532, 0x101C))
        | ((0x1532, 0x0A55), (0x1532, 0x0A4E))
        | ((0x1532, 0x101E), (0x1532, 0x101F))
        | ((0x1532, 0x0A58), (0x1532, 0x0A51))
        | ((0x03F0, 0x0995), (0x03F0, 0x0795))
        | ((0x19F5, 0x8F01 | 0x2620), (0x19F5, 0xA011 | 0x6139))
        | ((0x36A7, 0xA887), (0x36A7, 0xA884)) => true,
        ((0x19F5, 0x2620), (0x19F5, p @ 0x1026..=0x10FF)) => {
            ![0x103D, 0x103E, 0x1041, 0x1045].contains(&p)
        }
        ((0x36A7, 0xA882) | (0x373E, 0x0065), (0x36A7, p @ 0xA800..=0xA8FF)) => {
            let models = || {
                F83_MODELS
                    .iter()
                    .filter(|m| m.vendor == 0x36A7 && m.product == p)
            };
            !models().any(|model| !model.cable) && (charging || models().any(|model| model.cable))
        }
        (_, (0x36A7, p)) => F83_MODELS.iter().any(|model| {
            model.vendor == 0x36A7
                && model.product == p
                && model.cable
                && (r == (0x36A7, 0xA882)
                    || r == (0x373E, 0x0065)
                    || (r.0 == 0x36A7 && i32::from(r.1) == model.receiver))
        }),
        _ => false,
    }
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device, cols) in by_device(collections, |_| true) {
        if pass.claimed(&device) {
            continue;
        }
        let source = format!("dongle:{device}");
        if pass.reuse_if_idle(io, &source, cols[0]) {
            continue;
        }
        let previous = pass.previous(&source).map(|r| r.name.clone());
        let silent = pass.was_silent(&source);
        let mut first = None;
        let mut found = None;
        let mut asleep = false;
        for col in &cols {
            for protocol in protocols(col) {
                first.get_or_insert(*col);
                if let Some(mut b) = read(col, &cols, io, protocol, previous.as_deref(), silent) {
                    let name = b
                        .name
                        .take()
                        .unwrap_or_else(|| col.name_or(fallback(col, protocol)));
                    if let named @ (DeviceKind::Mouse
                    | DeviceKind::Keyboard
                    | DeviceKind::Headphones) = DeviceKind::named(&col.product_name)
                    {
                        b.kind = named;
                    }
                    let product = b.product.unwrap_or(col.product_id);
                    asleep = b.asleep;
                    found = Some((
                        *col,
                        Found {
                            key: col.key_for_product(product),
                            name,
                            kind: b.kind,
                            container: col.container,
                            percent: b.percent,
                            charging: b.charging,
                        },
                    ));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        if let Some((c, b)) = found {
            if asleep {
                pass.asleep(source, c, b);
            } else {
                pass.answered(source, c, b);
            }
        } else if let Some(c) = first {
            pass.silent(source, c, None);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::hid::fake::{collection, FakeHid, Sent};
    use super::*;

    #[test]
    fn a_receiver_whose_cable_reads_the_same_mouse_is_its_twin() {
        let twin = |r: (u16, u16), c: (u16, u16)| {
            twins(&collection(r.0, r.1, 1, 0xFF00, 1, 1), &collection(c.0, c.1, 1, 0xFF00, 1, 2))
        };
        // From the F83 table, the explicit pairs, and each brand's own list.
        let f83 = F83_MODELS.iter().find(|m| m.receiver >= 0).unwrap();
        assert!(twin((f83.vendor, f83.receiver as u16), (f83.vendor, f83.product)));
        assert!(twin((0x373B, 0x1278), (0x373B, 0x1293)));
        assert!(twin((0x089D, 0x062F), (0x088D, 0x062E)));
        assert!(twin((0x1915, 0xAE8C), (0x1915, 0xAE16)));
        assert!(twin((0x0B05, 0x18E5), (0x0B05, 0x18E3)));
        assert!(twin((0x1038, 0x1838), (0x1038, 0x183A)));
        assert!(twin((0x38A6, 0x2EE4), (0x38A6, 0x2EE2)));
        // Not the other way round, nor a cable of another model.
        assert!(!twin((0x373B, 0x1293), (0x373B, 0x1278)));
        assert!(!twin((0x1915, 0xAE8C), (0x1915, 0xAC11)));
        // Two mice whose serial numbers differ are not one.
        let mut receiver = collection(0x373B, 0x1278, 1, 0xFF00, 1, 1);
        let mut cable = collection(0x373B, 0x1293, 1, 0xFF00, 1, 2);
        receiver.serial = "a".into();
        cable.serial = "b".into();
        assert!(!twins(&receiver, &cable));
    }

    #[test]
    fn mchose_ids_in_firmware_update_mode_are_sent_nothing() {
        for &product in MCHOSE_UPDATE {
            let mut col = collection(0x3837, product, 1, 0xFF01, 1, 1);
            col.output_ids = [0x55, 0x00, 0x04, 0x4d].into_iter().collect();
            col.feature_len = 64;
            col.output_len = 64;
            assert!(mchose_protocols(&col).is_empty(), "{product:04X}");
            assert!(protocols(&col).is_empty(), "{product:04X}");
        }
    }

    #[test]
    fn known_cable_twins_do_not_hide_different_serial_numbers() {
        let mut receiver = collection(0x1532, 0x0577, 1, 0xFF00, 1, 1);
        let mut cable = collection(0x1532, 0x0576, 1, 0xFF00, 1, 2);
        assert!(cable_wins(&receiver, &cable, false));
        receiver.serial = "receiver-a".into();
        cable.serial = "cable-b".into();
        assert!(!cable_wins(&receiver, &cable, false));
        cable.serial = receiver.serial.clone();
        assert!(cable_wins(&receiver, &cable, false));
        assert!(!cable_wins(&cable, &receiver, false));
        let receiver = collection(0x36A7, 0xA882, 1, 0xFFFF, 1, 1);
        let unknown_cable = collection(0x36A7, 0xA8FE, 1, 0xFFFF, 1, 2);
        let another_receiver = collection(0x36A7, 0xA880, 1, 0xFFFF, 1, 3);
        assert!(cable_wins(&receiver, &unknown_cable, true));
        assert!(!cable_wins(&receiver, &unknown_cable, false));
        assert!(!cable_wins(&receiver, &another_receiver, true));
    }

    #[test]
    fn ninjutso_legacy_uses_only_the_verified_descriptor_and_checksum() {
        let mut col = collection(0x1915, 0xAE1C, 1, 0xFFA0, 1, 1);
        col.product_name = "Ninjutso Sora V2".into();
        col.feature_len = 704;
        col.feature_ids.extend([4, 5]);
        col.feature_sizes.extend([(4, 704), (5, 32)]);
        let mut unknown = col.clone();
        unknown.container = Some([2; 16]);
        unknown.path.push_str("unknown");
        unknown.feature_sizes.clear();
        let io = FakeHid::new(vec![col, unknown], |_, sent| match sent {
            Sent::GetFeature { id: 5, after } if after.starts_with(&[5, 0x0D]) => {
                let mut reply = vec![0; 32];
                reply[0] = 5;
                reply[9] = 3;
                vec![reply]
            }
            Sent::GetFeature { id: 4, after } if after.get(6) == Some(&3) => {
                let mut reply = vec![0; 704];
                reply[0] = 4;
                reply[16] = 77;
                reply[17] = 1;
                reply[702] = 82;
                vec![reply]
            }
            _ => vec![],
        });
        let readings = io.read();
        assert_eq!(readings.len(), 1);
        assert_eq!(
            (readings[0].battery, readings[0].charging),
            (Some(77), Some(true))
        );
        assert!(io
            .sent
            .borrow()
            .iter()
            .all(|(path, _)| !path.ends_with("unknown")));
    }
    #[test]
    fn compx_only_reads_the_allowed_report_shape_and_checks_sum() {
        let mut good = collection(0x373b, 0x12da, 2, 0xff02, 2, 1);
        good.input_len = 17;
        good.output_len = 17;
        let mut wrong = good.clone();
        wrong.path = wrong.path.replace("&11", "&22");
        wrong.container = Some([2; 16]);
        wrong.output_len = 20;
        let io = FakeHid::new(vec![good, wrong], |_, sent| match sent {
            Sent::Write(q) if q == &compx_request(4) => {
                let mut bad = vec![8, 4, 0, 0, 0, 2, 78, 1];
                bad.resize(17, 0);
                let mut good = bad.clone();
                good[16] = 0x55u8.wrapping_sub(sum(&good[..16]));
                vec![bad, good]
            }
            _ => vec![],
        });
        let r = io.read();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].battery, Some(78));
        assert_eq!(r[0].charging, Some(true));
        assert_eq!(io.writes().len(), 1);
    }
    #[test]
    fn f83_lamzu_is_not_sent_to_bootloader_and_parses_valid_response() {
        let mut active = collection(0x37b0, 0x0010, 2, 0xffff, 1, 1);
        active.feature_len = 65;
        let mut boot = collection(0x37b0, 0x0002, 2, 0xffff, 1, 2);
        boot.feature_len = 65;
        let io = FakeHid::new(vec![active, boot], |_, sent| match sent {
            Sent::GetFeature { id: 0, after } if after[6] == 0x83 => {
                vec![vec![0, 0xa1, 0, 0, 0, 0, 0x83, 1, 67]]
            }
            _ => vec![],
        });
        let r = io.read();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].battery, Some(67));
        assert_eq!(io.writes().len(), 1);
    }
    #[test]
    fn vgn_keyboard_and_nzxt_read_echoed_commands() {
        let k = collection(0x320f, 0x5088, 1, 0xff1c, 1, 1);
        let m = collection(0x1e71, 0x2101, 2, 0xffca, 1, 2);
        let io = FakeHid::new(vec![k, m], |_, sent| match sent {
            Sent::Write(q) if q[0] == 4 => vec![vec![4, 0, 0, 0x1a, 6, 0, 0, 0, 82, 1]],
            Sent::Write(q) if q[0] == 0x4e => {
                let mut r = sized(27, &[0x4e, 2, 0x97]);
                r[17] = 43;
                r[22] = 1;
                vec![r]
            }
            _ => vec![],
        });
        let r = io.read();
        assert_eq!(r.len(), 2);
        assert!(r.iter().any(|r| r.battery == Some(82)));
        assert!(r.iter().any(|r| r.battery == Some(43)));
    }
    #[test]
    fn bitmouse_queries_battery_and_charge_on_same_target() {
        let c = collection(0x373b, 0x1234, 1, 0xff05, 1, 1);
        let io = FakeHid::new(vec![c], |_, sent| match sent {
            Sent::Write(q) if q[6] == 7 => vec![vec![8, 0x72, 0, 0, 1, 7, 3, 89, 0x10, 0x0e]],
            Sent::Write(q) if q[6] == 15 => vec![vec![8, 0x72, 0, 0, 1, 15, 1, 1]],
            _ => vec![],
        });
        let r = io.read();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].battery, Some(89));
        assert_eq!(r[0].charging, Some(true));
    }
}
