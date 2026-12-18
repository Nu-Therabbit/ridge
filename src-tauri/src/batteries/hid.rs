//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck/Native/Hid.cs and src/BrimDeck/Native/HidBatteries.cs.
//! Ported from device-battery-viewer by CharlesGool (MIT License).
//! Copyright the BrimDeck authors; modified for Ridge.

use std::collections::{HashMap, HashSet};

use super::hid_corsair;
use super::hid_hyperx;
use super::hid_logitech;
use super::hid_razer;
use super::hid_standard;
use super::hid_steelseries;
use super::DeviceReading;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryReportType {
    Input,
    Feature,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HidBatteryField {
    pub report_type: BatteryReportType,
    pub report_id: u8,
    pub usage_page: u16,
    pub usage: u16,
    pub logical_min: i32,
    pub logical_max: i32,
}

impl HidBatteryField {
    pub fn is_charging_usage(&self) -> bool {
        self.usage_page == 0x85 && self.usage == 0x44
    }
}

#[derive(Clone, Debug, Default)]
pub struct HidCollectionInfo {
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input_len: usize,
    pub output_len: usize,
    pub feature_len: usize,
    pub product_name: String,
    pub serial: String,
    pub input_ids: HashSet<u8>,
    pub output_ids: HashSet<u8>,
    pub feature_ids: HashSet<u8>,
    pub battery_fields: Vec<HidBatteryField>,
}

impl HidCollectionInfo {
    pub fn is_bluetooth(&self) -> bool {
        is_bluetooth_path(&self.path)
    }

    pub fn group_key(&self) -> String {
        group_key_from_path(&self.path)
    }
}

pub fn is_bluetooth_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("{00001124-") || lower.contains("{00001812-") || lower.contains("bthledevice")
}

pub fn group_key_from_path(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    let mut base = lower.as_str();
    if let Some(idx) = base.find("#{") {
        base = &base[..idx];
    }
    if let Some(idx) = base.find("&col") {
        base = &base[..idx];
    }
    if let Some(idx) = base.find("&mi_") {
        base = &base[..idx];
    }
    base.to_owned()
}

pub fn hid_device_key(vendor_id: u16, product_id: u16, slot_or_serial: &str) -> String {
    format!("hid:{vendor_id:04x}:{product_id:04x}:{slot_or_serial}")
}

/// Edge seam for HID collection enumeration and report I/O.
pub trait HidIo {
    fn list_collections(&self) -> Vec<HidCollectionInfo>;
    fn read_feature(&self, path: &str, report_id: u8, len: usize) -> Option<Vec<u8>>;
    fn read_input(&self, _path: &str, _len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
        None
    }
    fn exchange_report(&self, path: &str, request: &[u8], expected_len: usize, timeout_ms: u32) -> Option<Vec<u8>>;
}

fn insert_reading(by_key: &mut HashMap<String, DeviceReading>, reading: DeviceReading) {
    by_key
        .entry(reading.key.clone())
        .and_modify(|existing| {
            if existing.battery.is_none() {
                existing.battery = reading.battery;
            }
            if existing.charging.is_none() {
                existing.charging = reading.charging;
            }
        })
        .or_insert(reading);
}

/// Reads battery status across all supported HID / 2.4 GHz collections via `io`.
pub fn read_all_hid(io: &dyn HidIo) -> Vec<DeviceReading> {
    let collections = io.list_collections();
    let mut by_key: HashMap<String, DeviceReading> = HashMap::new();

    for col in &collections {
        if col.is_bluetooth() {
            continue;
        }
        match col.vendor_id {
            hid_logitech::VENDOR_ID => {
                for r in hid_logitech::read_collection(col, io) {
                    insert_reading(&mut by_key, r);
                }
            }
            hid_razer::VENDOR_ID => {
                if let Some(r) = hid_razer::read_collection(col, io) {
                    insert_reading(&mut by_key, r);
                }
            }
            hid_corsair::VENDOR_ID => {
                if let Some(r) = hid_corsair::read_collection(col, io) {
                    insert_reading(&mut by_key, r);
                }
            }
            hid_steelseries::VENDOR_ID => {
                if let Some(r) = hid_steelseries::read_collection(col, io) {
                    insert_reading(&mut by_key, r);
                }
            }
            hid_hyperx::VENDOR_ID_KINGSTON | hid_hyperx::VENDOR_ID_HP => {
                if let Some(r) = hid_hyperx::read_collection(col, io) {
                    insert_reading(&mut by_key, r);
                }
            }
            _ => {}
        }
        if !col.battery_fields.is_empty() && col.usage_page != 0x84 && col.usage_page != 0x85 {
            if let Some(r) = hid_standard::read_collection(col, io) {
                let prefix = format!("hid:{:04x}:{:04x}:", col.vendor_id, col.product_id);
                if !by_key.values().any(|e| e.key.starts_with(&prefix)) {
                    insert_reading(&mut by_key, r);
                }
            }
        }
    }

    let mut out: Vec<DeviceReading> = by_key.into_values().collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

#[cfg(windows)]
pub struct WinHidIo;

#[cfg(windows)]
impl WinHidIo {
    fn open_handle(path: &str, access: u32) -> Option<windows::Win32::Foundation::HANDLE> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};

        let wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain(Some(0)).collect();
        let h = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .ok()?;
        (!h.is_invalid()).then_some(h)
    }

    fn utf16_string(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len]).trim().to_owned()
    }
}

#[cfg(windows)]
impl HidIo for WinHidIo {
    fn list_collections(&self) -> Vec<HidCollectionInfo> {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
            DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
        };
        use windows::Win32::Devices::HumanInterfaceDevice::{
            HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData, HidD_GetProductString,
            HidD_GetSerialNumberString, HidP_GetCaps, HidP_GetValueCaps, HidP_Feature, HidP_Input, HidP_Output, HIDD_ATTRIBUTES,
            HIDP_CAPS, HIDP_VALUE_CAPS,
        };
        use windows::Win32::Foundation::CloseHandle;

        let mut out = Vec::new();
        unsafe {
            let guid = HidD_GetHidGuid();
            let Ok(set) = SetupDiGetClassDevsW(Some(&guid), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else {
                return out;
            };
            if set.is_invalid() {
                return out;
            }
            for i in 0u32.. {
                let mut data = SP_DEVICE_INTERFACE_DATA {
                    cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..Default::default()
                };
                if SetupDiEnumDeviceInterfaces(set, None, &guid, i, &mut data).is_err() {
                    break;
                }
                let mut needed = 0u32;
                let _ = SetupDiGetDeviceInterfaceDetailW(set, &data, None, 0, Some(&mut needed), None);
                if needed == 0 {
                    continue;
                }
                let mut buf = vec![0u8; needed as usize];
                let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                #[cfg(target_pointer_width = "64")]
                {
                    (*detail).cbSize = 8;
                }
                #[cfg(target_pointer_width = "32")]
                {
                    (*detail).cbSize = 6;
                }
                if SetupDiGetDeviceInterfaceDetailW(set, &data, Some(detail), needed, None, None).is_err() {
                    continue;
                }
                let path_ptr = (*detail).DevicePath.as_ptr();
                let mut len = 0usize;
                while *path_ptr.add(len) != 0 {
                    len += 1;
                }
                let path = String::from_utf16_lossy(std::slice::from_raw_parts(path_ptr, len));
                if is_bluetooth_path(&path) {
                    continue;
                }
                let Some(handle) = Self::open_handle(&path, 0) else {
                    continue;
                };
                let mut attrs = HIDD_ATTRIBUTES {
                    Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
                    ..Default::default()
                };
                let ok = HidD_GetAttributes(handle, &mut attrs);
                if !ok {
                    let _ = CloseHandle(handle);
                    continue;
                }
                let mut info = HidCollectionInfo {
                    path,
                    vendor_id: attrs.VendorID,
                    product_id: attrs.ProductID,
                    ..Default::default()
                };
                let mut preparsed = Default::default();
                if HidD_GetPreparsedData(handle, &mut preparsed) {
                    let mut caps = HIDP_CAPS::default();
                    if HidP_GetCaps(preparsed, &mut caps).is_ok() {
                        info.usage_page = caps.UsagePage;
                        info.usage = caps.Usage;
                        info.input_len = caps.InputReportByteLength as usize;
                        info.output_len = caps.OutputReportByteLength as usize;
                        info.feature_len = caps.FeatureReportByteLength as usize;

                        for (kind, count, ids_set) in [
                            (HidP_Input, caps.NumberInputValueCaps, &mut info.input_ids),
                            (HidP_Output, caps.NumberOutputValueCaps, &mut info.output_ids),
                            (HidP_Feature, caps.NumberFeatureValueCaps, &mut info.feature_ids),
                        ] {
                            if count > 0 {
                                let mut n = count;
                                let mut vcaps = vec![HIDP_VALUE_CAPS::default(); count as usize];
                                if HidP_GetValueCaps(kind, vcaps.as_mut_ptr(), &mut n, preparsed).is_ok() {
                                    for vc in &vcaps[..n as usize] {
                                        ids_set.insert(vc.ReportID);
                                        if kind != HidP_Output && !vc.IsRange {
                                            let up = vc.UsagePage;
                                            let u = vc.Anonymous.NotRange.Usage;
                                            if hid_standard::is_battery_usage(up, u) || (up == 0x85 && u == 0x44) {
                                                info.battery_fields.push(HidBatteryField {
                                                    report_type: if kind == HidP_Feature {
                                                        BatteryReportType::Feature
                                                    } else {
                                                        BatteryReportType::Input
                                                    },
                                                    report_id: vc.ReportID,
                                                    usage_page: up,
                                                    usage: u,
                                                    logical_min: vc.LogicalMin,
                                                    logical_max: vc.LogicalMax,
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let _ = HidD_FreePreparsedData(preparsed);
                }
                let mut name_buf = [0u16; 128];
                if HidD_GetProductString(handle, name_buf.as_mut_ptr() as *mut _, (name_buf.len() * 2) as u32) {
                    info.product_name = Self::utf16_string(&name_buf);
                }
                let mut serial_buf = [0u16; 128];
                if HidD_GetSerialNumberString(handle, serial_buf.as_mut_ptr() as *mut _, (serial_buf.len() * 2) as u32) {
                    info.serial = Self::utf16_string(&serial_buf);
                }
                let _ = CloseHandle(handle);
                out.push(info);
            }
            let _ = SetupDiDestroyDeviceInfoList(set);
        }
        out
    }

    fn read_feature(&self, path: &str, report_id: u8, len: usize) -> Option<Vec<u8>> {
        use windows::Win32::Devices::HumanInterfaceDevice::HidD_GetFeature;
        use windows::Win32::Foundation::CloseHandle;

        if len == 0 {
            return None;
        }
        let handle = Self::open_handle(path, 0)?;
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        let ok = unsafe { HidD_GetFeature(handle, buf.as_mut_ptr() as *mut _, len as u32) };
        unsafe {
            let _ = CloseHandle(handle);
        }
        ok.then_some(buf)
    }

    fn exchange_report(&self, path: &str, request: &[u8], expected_len: usize, timeout_ms: u32) -> Option<Vec<u8>> {
        use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE};
        use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};

        let access = GENERIC_READ.0 | GENERIC_WRITE.0;
        let handle = Self::open_handle(path, access)?;
        let mut written = 0u32;
        let wrote = unsafe { WriteFile(handle, Some(request), Some(&mut written), None) }.is_ok();
        if !wrote {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return None;
        }
        let _ = timeout_ms;
        let mut buf = vec![0u8; expected_len.max(64)];
        let mut read = 0u32;
        let ok = unsafe { ReadFile(handle, Some(&mut buf), Some(&mut read), None) }.is_ok();
        unsafe {
            let _ = CloseHandle(handle);
        }
        if ok && read > 0 {
            buf.truncate(read as usize);
            Some(buf)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeHidIo {
        cols: Vec<HidCollectionInfo>,
        features: HashMap<(String, u8), Vec<u8>>,
        replies: HashMap<String, Vec<u8>>,
    }

    impl HidIo for FakeHidIo {
        fn list_collections(&self) -> Vec<HidCollectionInfo> {
            self.cols.clone()
        }

        fn read_feature(&self, path: &str, report_id: u8, _len: usize) -> Option<Vec<u8>> {
            self.features.get(&(path.to_owned(), report_id)).cloned()
        }

        fn exchange_report(&self, path: &str, _request: &[u8], _expected_len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            self.replies.get(path).cloned()
        }
    }

    #[test]
    fn read_all_hid_dispatches_across_brands_and_skips_bluetooth_paths() {
        let mut razer_col = HidCollectionInfo {
            path: "\\\\?\\hid#vid_1532&pid_00b9&mi_00#7&1234#{4d1e55b2}".into(),
            vendor_id: 0x1532,
            product_id: 0x00B9,
            feature_len: 90,
            product_name: "Razer Viper V3 Pro".into(),
            ..Default::default()
        };
        razer_col.feature_ids.insert(0);

        let bt_col = HidCollectionInfo {
            path: "\\\\?\\hid#{00001812-0000-1000-8000-00805f9b34fb}&vid_1532&pid_00b9".into(),
            vendor_id: 0x1532,
            product_id: 0x00B9,
            feature_len: 90,
            ..Default::default()
        };

        let mut feature = vec![0u8; 90];
        feature[0] = hid_razer::SUCCESS;
        feature[6] = 0x07;
        feature[7] = 0x80;
        feature[9] = 128; // ~50%
        feature[88] = hid_razer::checksum(&feature);

        let mut features = HashMap::new();
        features.insert((razer_col.path.clone(), 0), feature);

        let io = FakeHidIo {
            cols: vec![razer_col, bt_col],
            features,
            replies: HashMap::new(),
        };

        let list = read_all_hid(&io);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Razer Viper V3 Pro");
        assert_eq!(list[0].battery, Some(50));
        assert!(list[0].connected);
    }
}
