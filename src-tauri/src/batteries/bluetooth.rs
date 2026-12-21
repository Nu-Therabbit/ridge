//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck/Native/BluetoothBatteries.cs. Copyright the BrimDeck authors; modified for Ridge.

#[cfg(windows)]
use windows::core::{w, GUID, PCWSTR};
#[cfg(windows)]
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_Get_DevNode_PropertyW, CM_Locate_DevNodeW, CM_GETIDLIST_FILTER_ENUMERATOR,
    CM_GETIDLIST_FILTER_PRESENT, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};
#[cfg(windows)]
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPKEY_Device_HardwareIds, DEVPROPTYPE, DEVPROP_TYPE_BYTE, DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING_LIST,
};
#[cfg(windows)]
use windows::Win32::Foundation::DEVPROPKEY;

/// Battery level Windows reads from Hands-Free indicators or the LE Battery Service (`DEVPROP_TYPE_BYTE`).
#[cfg(windows)]
const DEVPKEY_BLUETOOTH_BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };

/// Battery reading obtained from a Windows Bluetooth device node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevNodeBattery {
    pub level: u8,
    pub charging: Option<bool>,
}

/// Normalizes a Bluetooth MAC address to 12 uppercase hex characters, or `None` if invalid.
pub fn normalize_mac(addr: &str) -> Option<String> {
    let clean: String = addr.chars().filter(|c| c.is_ascii_hexdigit()).map(|c| c.to_ascii_uppercase()).collect();
    (clean.len() == 12).then_some(clean)
}

/// Parses a 48-bit Bluetooth address (`u64`) for `BluetoothLEDevice::FromBluetoothAddressAsync`.
pub fn parse_bluetooth_address(addr: &str) -> Option<u64> {
    let mac = normalize_mac(addr)?;
    u64::from_str_radix(&mac, 16).ok()
}

/// Validates a raw DevNode battery byte (`0..=100`). Values above 100 (such as 255) are treated as unknown.
pub fn parse_devnode_level(byte: u8) -> Option<u8> {
    (byte <= 100).then_some(byte)
}

#[cfg(windows)]
pub fn guid_to_bytes(guid: GUID) -> [u8; 16] {
    guid.to_u128().to_be_bytes()
}

#[cfg(windows)]
pub fn bytes_to_guid(bytes: [u8; 16]) -> GUID {
    GUID::from_u128(u128::from_be_bytes(bytes))
}

/// Reads the battery level from Windows' Bluetooth device nodes (`BTHENUM`, `BTHHFENUM`, `BTHLE`, `BTHLEDEVICE`)
/// without waking or scanning the Bluetooth radio.
#[cfg(windows)]
pub fn read_devnode_battery(address: &str, container: Option<[u8; 16]>) -> Option<DevNodeBattery> {
    device_nodes(address, container, |node| {
        let raw = unsafe { node_prop::<u8>(node, &DEVPKEY_BLUETOOTH_BATTERY, DEVPROP_TYPE_BYTE) }?;
        parse_devnode_level(raw).map(|level| DevNodeBattery { level, charging: None })
    })
}

/// The vendor and product ids a paired device's nodes carry in their hardware ids (`..._VID&0002045e_PID&0b13`).
#[cfg(windows)]
pub fn read_devnode_hardware(address: &str, container: Option<[u8; 16]>) -> Option<(u16, u16)> {
    device_nodes(address, container, |node| unsafe {
        let mut kind = DEVPROPTYPE(0);
        let mut size = 0u32;
        let _ = CM_Get_DevNode_PropertyW(node, &DEVPKEY_Device_HardwareIds, &mut kind, None, &mut size, 0);
        if size == 0 || size > 64 * 1024 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        if CM_Get_DevNode_PropertyW(node, &DEVPKEY_Device_HardwareIds, &mut kind, Some(buf.as_mut_ptr().cast()), &mut size, 0) != CR_SUCCESS
            || kind != DEVPROP_TYPE_STRING_LIST
        {
            return None;
        }
        buf.split(|&c| c == 0).find_map(|id| hardware_from_id(&String::from_utf16_lossy(id)))
    })
}

/// The first answer `read` gives for one of the present Bluetooth device nodes that name the device's address or share its
/// container.
#[cfg(windows)]
fn device_nodes<T>(address: &str, container: Option<[u8; 16]>, mut read: impl FnMut(u32) -> Option<T>) -> Option<T> {
    let mac = normalize_mac(address).unwrap_or_default();
    let container_guid = container.map(bytes_to_guid);
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    for enumerator in [w!("BTHENUM"), w!("BTHHFENUM"), w!("BTHLE"), w!("BTHLEDEVICE")] {
        unsafe {
            let mut len = 0;
            if CM_Get_Device_ID_List_SizeW(&mut len, enumerator, flags) != CR_SUCCESS || len == 0 {
                continue;
            }
            let mut ids = vec![0u16; len as usize];
            if CM_Get_Device_ID_ListW(enumerator, &mut ids, flags) != CR_SUCCESS {
                continue;
            }
            for id in ids.split(|&c| c == 0).filter(|id| !id.is_empty()) {
                let by_address = mac.len() == 12 && String::from_utf16_lossy(id).to_ascii_uppercase().contains(&mac);
                let id_nul: Vec<u16> = id.iter().copied().chain([0]).collect();
                let mut node = 0;
                if CM_Locate_DevNodeW(&mut node, PCWSTR(id_nul.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                    continue;
                }
                if !by_address && (container_guid.is_none() || node_prop::<GUID>(node, &DEVPKEY_Device_ContainerId, DEVPROP_TYPE_GUID) != container_guid) {
                    continue;
                }
                if let Some(found) = read(node) {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// The ids in one hardware id: `vid&0002045e_pid&0b13` (Bluetooth, the last four digits are the vendor) or `vid_045e&pid_0b13`.
pub fn hardware_from_id(id: &str) -> Option<(u16, u16)> {
    let lower = id.to_ascii_lowercase();
    let at = lower.find("vid&").or_else(|| lower.find("vid_"))?;
    let vendor: String = lower[at + 4..].chars().take_while(char::is_ascii_hexdigit).collect();
    let rest = &lower[at + 4 + vendor.len()..];
    let at = rest.find("pid&").or_else(|| rest.find("pid_"))?;
    let product: String = rest[at + 4..].chars().take_while(char::is_ascii_hexdigit).collect();
    if vendor.len() < 4 || product.len() < 4 {
        return None;
    }
    Some((u16::from_str_radix(&vendor[vendor.len() - 4..], 16).ok()?, u16::from_str_radix(&product[..4], 16).ok()?))
}

#[cfg(windows)]
unsafe fn node_prop<T: Default>(node: u32, key: &DEVPROPKEY, kind: DEVPROPTYPE) -> Option<T> {
    let mut value = T::default();
    let mut found = DEVPROPTYPE(0);
    let mut size = size_of::<T>() as u32;
    let ok = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut found, Some(&mut value as *mut T as *mut u8), &mut size, 0) } == CR_SUCCESS;
    (ok && found == kind && size as usize == size_of::<T>()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_mac_and_parses_u64() {
        assert_eq!(normalize_mac("c0:e5:79:36:e7:c6").as_deref(), Some("C0E57936E7C6"));
        assert_eq!(normalize_mac("C0-E5-79-36-E7-C6").as_deref(), Some("C0E57936E7C6"));
        assert_eq!(normalize_mac("invalid"), None);
        assert_eq!(parse_bluetooth_address("c0:e5:79:36:e7:c6"), Some(0xC0E5_7936_E7C6));
        assert_eq!(parse_bluetooth_address(""), None);
    }

    #[test]
    fn hardware_ids_give_vendor_and_product() {
        assert_eq!(hardware_from_id("BTHENUM\\{00001124-0000-1000-8000-00805f9b34fb}_VID&0002045e_PID&0b13"), Some((0x045e, 0x0b13)));
        assert_eq!(hardware_from_id("BTHENUM\\{0000110b-0000-1000-8000-00805f9b34fb}_VID&0001004c_PID&2014"), Some((0x004c, 0x2014)));
        assert_eq!(hardware_from_id("BTHLEDevice\\{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&02045e_PID&0b13_REV&0509"), Some((0x045e, 0x0b13)));
        assert_eq!(hardware_from_id("HID\\VID_045E&PID_028E&IG_00"), Some((0x045e, 0x028e)));
        assert_eq!(hardware_from_id("BTHENUM\\Dev_AABBCCDDEEFF"), None);
        assert_eq!(hardware_from_id("VID&02_PID&0b13"), None);
    }

    #[test]
    fn validates_devnode_battery_range() {
        assert_eq!(parse_devnode_level(0), Some(0));
        assert_eq!(parse_devnode_level(85), Some(85));
        assert_eq!(parse_devnode_level(100), Some(100));
        assert_eq!(parse_devnode_level(101), None);
        assert_eq!(parse_devnode_level(255), None);
    }
}
