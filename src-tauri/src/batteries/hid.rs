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
    pub byte_offset: usize,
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
    pub container: Option<[u8; 16]>,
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
    let mut parts = lower.split('#');
    let prefix = parts.next().unwrap_or("");
    let hw = parts.next().unwrap_or("");
    let inst = parts.next().unwrap_or("");

    // Strip &colXX / &mi_XX only from the hardware ID segment so distinct USB ports/instances stay distinct.
    let mut hw_base = hw;
    if let Some(idx) = hw_base.find("&col") {
        hw_base = &hw_base[..idx];
    }
    if let Some(idx) = hw_base.find("&mi_") {
        hw_base = &hw_base[..idx];
    }
    let inst_base = if hw.contains("&col") {
        let segs: Vec<&str> = inst.split('&').collect();
        if segs.len() >= 4 {
            segs[..3].join("&")
        } else {
            inst.to_owned()
        }
    } else {
        inst.to_owned()
    };
    if hw_base.is_empty() && inst_base.is_empty() {
        prefix.to_owned()
    } else {
        format!("{prefix}#{hw_base}#{inst_base}")
    }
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
    /// Actively queries an Input Report by Report ID (works even when the device is idle).
    fn read_input_report(&self, _path: &str, _report_id: u8, _len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
        None
    }
    fn read_input_for_report(&self, path: &str, len: usize, report_id: u8, timeout_ms: u32) -> Option<Vec<u8>> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(u64::from(timeout_ms));
        loop {
            let now = std::time::Instant::now();
            if now >= deadline {
                return None;
            }
            let remaining = (deadline - now).as_millis().max(1) as u32;
            let bytes = self.read_input(path, len, remaining)?;
            if report_id == 0 || bytes.first().copied().unwrap_or(0) == report_id {
                return Some(bytes);
            }
        }
    }
    fn exchange_feature(&self, path: &str, request: &[u8], reply_len: usize, _delay_ms: u32) -> Option<Vec<u8>> {
        let report_id = *request.first().unwrap_or(&0);
        self.read_feature(path, report_id, reply_len)
    }
    fn extract_usage_value(&self, _path: &str, field: &HidBatteryField, report: &[u8]) -> Option<i32> {
        let off = field.byte_offset.max(1);
        report.get(off).map(|&b| i32::from(b))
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
            if existing.container.is_none() {
                existing.container = reading.container;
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
                let already_same_instance = by_key.contains_key(&r.key)
                    || by_key.values().any(|e| group_key_from_path(&e.id) == col.group_key());
                if !already_same_instance {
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
const IOCTL_HID_SET_FEATURE: u32 = 0x000B_0191;
#[cfg(windows)]
const IOCTL_HID_GET_FEATURE: u32 = 0x000B_0192;
#[cfg(windows)]
const IOCTL_HID_GET_INPUT_REPORT: u32 = 0x000B_01A2;

#[cfg(windows)]
pub struct WinHidIo;

#[cfg(windows)]
impl WinHidIo {
    fn open_handle(path: &str, access: u32) -> Option<windows::Win32::Foundation::HANDLE> {
        Self::open_handle_flags(path, access, windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0))
    }

    fn open_handle_flags(
        path: &str,
        access: u32,
        flags: windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES,
    ) -> Option<windows::Win32::Foundation::HANDLE> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};

        let wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain(Some(0)).collect();
        let h = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                flags,
                None,
            )
        }
        .ok()?;
        (!h.is_invalid()).then_some(h)
    }

    fn read_overlapped(handle: windows::Win32::Foundation::HANDLE, buf: &mut [u8], timeout_ms: u32) -> Option<usize> {
        use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, WAIT_OBJECT_0};
        use windows::Win32::Storage::FileSystem::ReadFile;
        use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
        use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let event = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        let mut ov = OVERLAPPED { hEvent: event, ..Default::default() };
        let mut transferred = 0u32;
        let res = unsafe { ReadFile(handle, Some(buf), Some(&mut transferred), Some(&mut ov)) };
        let ok = if res.is_ok() {
            true
        } else if unsafe { windows::Win32::Foundation::GetLastError() } == ERROR_IO_PENDING {
            let wait = unsafe { WaitForSingleObject(event, timeout_ms) };
            if wait == WAIT_OBJECT_0 {
                unsafe { GetOverlappedResult(handle, &ov, &mut transferred, false) }.is_ok()
            } else {
                let _ = unsafe { CancelIoEx(handle, Some(&ov)) };
                let _ = unsafe { GetOverlappedResult(handle, &ov, &mut transferred, true) };
                false
            }
        } else {
            false
        };
        unsafe {
            let _ = CloseHandle(event);
        }
        (ok && transferred > 0).then_some(transferred as usize)
    }

    fn write_overlapped(handle: windows::Win32::Foundation::HANDLE, data: &[u8], timeout_ms: u32) -> bool {
        use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, WAIT_OBJECT_0};
        use windows::Win32::Storage::FileSystem::WriteFile;
        use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
        use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let Ok(event) = (unsafe { CreateEventW(None, true, false, None) }) else {
            return false;
        };
        let mut ov = OVERLAPPED { hEvent: event, ..Default::default() };
        let mut transferred = 0u32;
        let res = unsafe { WriteFile(handle, Some(data), Some(&mut transferred), Some(&mut ov)) };
        let ok = if res.is_ok() {
            true
        } else if unsafe { windows::Win32::Foundation::GetLastError() } == ERROR_IO_PENDING {
            let wait = unsafe { WaitForSingleObject(event, timeout_ms) };
            if wait == WAIT_OBJECT_0 {
                unsafe { GetOverlappedResult(handle, &ov, &mut transferred, false) }.is_ok()
            } else {
                let _ = unsafe { CancelIoEx(handle, Some(&ov)) };
                let _ = unsafe { GetOverlappedResult(handle, &ov, &mut transferred, true) };
                false
            }
        } else {
            false
        };
        unsafe {
            let _ = CloseHandle(event);
        }
        ok
    }

    fn ioctl_overlapped(
        handle: windows::Win32::Foundation::HANDLE,
        code: u32,
        in_buf: Option<&[u8]>,
        mut out_buf: Option<&mut [u8]>,
        timeout_ms: u32,
    ) -> Option<usize> {
        use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, WAIT_OBJECT_0};
        use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};
        use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let event = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        let mut ov = OVERLAPPED { hEvent: event, ..Default::default() };
        let mut returned = 0u32;
        let in_ptr = in_buf.map(|b| b.as_ptr() as *const std::ffi::c_void);
        let in_len = in_buf.map_or(0, |b| b.len() as u32);
        let out_ptr = out_buf.as_mut().map(|b| b.as_mut_ptr() as *mut std::ffi::c_void);
        let out_len = out_buf.as_ref().map_or(0, |b| b.len() as u32);
        let res = unsafe {
            DeviceIoControl(
                handle,
                code,
                in_ptr,
                in_len,
                out_ptr,
                out_len,
                Some(&mut returned),
                Some(&mut ov),
            )
        };
        let ok = if res.is_ok() {
            true
        } else if unsafe { windows::Win32::Foundation::GetLastError() } == ERROR_IO_PENDING {
            let wait = unsafe { WaitForSingleObject(event, timeout_ms) };
            if wait == WAIT_OBJECT_0 {
                unsafe { GetOverlappedResult(handle, &ov, &mut returned, false) }.is_ok()
            } else {
                let _ = unsafe { CancelIoEx(handle, Some(&ov)) };
                let _ = unsafe { GetOverlappedResult(handle, &ov, &mut returned, true) };
                false
            }
        } else {
            false
        };
        unsafe {
            let _ = CloseHandle(event);
        }
        ok.then_some(returned as usize)
    }

    fn utf16_string(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len]).trim().to_owned()
    }
}

#[cfg(windows)]
impl HidIo for WinHidIo {
    fn list_collections(&self) -> Vec<HidCollectionInfo> {
        use windows::core::GUID;
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            CM_Get_DevNode_PropertyW, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
            SetupDiGetDeviceInterfaceDetailW, CR_SUCCESS, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
            SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
        };
        use windows::Win32::Devices::HumanInterfaceDevice::{
            HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData, HidD_GetProductString,
            HidD_GetSerialNumberString, HidP_GetCaps, HidP_GetValueCaps, HidP_Feature, HidP_Input, HidP_Output, HIDD_ATTRIBUTES,
            HIDP_CAPS, HIDP_VALUE_CAPS,
        };
        use windows::Win32::Devices::Properties::{DEVPKEY_Device_ContainerId, DEVPROPTYPE, DEVPROP_TYPE_GUID};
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
                let mut dev_info = SP_DEVINFO_DATA {
                    cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                    ..Default::default()
                };
                if SetupDiGetDeviceInterfaceDetailW(set, &data, Some(detail), needed, None, Some(&mut dev_info)).is_err() {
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
                let mut container_guid = GUID::zeroed();
                let mut prop_type = DEVPROPTYPE(0);
                let mut prop_size = std::mem::size_of::<GUID>() as u32;
                if CM_Get_DevNode_PropertyW(
                    dev_info.DevInst,
                    &DEVPKEY_Device_ContainerId,
                    &mut prop_type,
                    Some(&mut container_guid as *mut GUID as *mut u8),
                    &mut prop_size,
                    0,
                ) == CR_SUCCESS
                    && prop_type == DEVPROP_TYPE_GUID
                    && prop_size as usize == std::mem::size_of::<GUID>()
                    && container_guid != GUID::zeroed()
                {
                    info.container = Some(super::bluetooth::guid_to_bytes(container_guid));
                }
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
                                                    byte_offset: 1,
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
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;

        if len == 0 {
            return None;
        }
        let handle = Self::open_handle_flags(path, 0, FILE_FLAG_OVERLAPPED)?;
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        let ok = Self::ioctl_overlapped(handle, IOCTL_HID_GET_FEATURE, None, Some(&mut buf), 500).is_some();
        unsafe {
            let _ = CloseHandle(handle);
        }
        ok.then_some(buf)
    }

    fn read_input(&self, path: &str, len: usize, timeout_ms: u32) -> Option<Vec<u8>> {
        use windows::Win32::Foundation::{CloseHandle, GENERIC_READ};
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;

        if len == 0 {
            return None;
        }
        let handle = Self::open_handle_flags(path, GENERIC_READ.0, FILE_FLAG_OVERLAPPED)?;
        let mut buf = vec![0u8; len.max(64)];
        let read = Self::read_overlapped(handle, &mut buf, timeout_ms);
        unsafe {
            let _ = CloseHandle(handle);
        }
        read.map(|n| {
            buf.truncate(n);
            buf
        })
    }

    fn read_input_report(&self, path: &str, report_id: u8, len: usize, timeout_ms: u32) -> Option<Vec<u8>> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;

        if len == 0 {
            return None;
        }
        let handle = Self::open_handle_flags(path, 0, FILE_FLAG_OVERLAPPED)?;
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        let ok = Self::ioctl_overlapped(handle, IOCTL_HID_GET_INPUT_REPORT, None, Some(&mut buf), timeout_ms).is_some();
        unsafe {
            let _ = CloseHandle(handle);
        }
        ok.then_some(buf)
    }

    fn exchange_feature(&self, path: &str, request: &[u8], reply_len: usize, delay_ms: u32) -> Option<Vec<u8>> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;

        if request.is_empty() || reply_len == 0 {
            return None;
        }
        let handle = Self::open_handle_flags(path, 0, FILE_FLAG_OVERLAPPED)?;
        let set_ok = Self::ioctl_overlapped(handle, IOCTL_HID_SET_FEATURE, Some(request), None, 500).is_some();
        if !set_ok {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return None;
        }
        if delay_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(delay_ms)));
        }
        let mut buf = vec![0u8; reply_len];
        buf[0] = request[0];
        let get_ok = Self::ioctl_overlapped(handle, IOCTL_HID_GET_FEATURE, None, Some(&mut buf), 500).is_some();
        unsafe {
            let _ = CloseHandle(handle);
        }
        get_ok.then_some(buf)
    }

    fn extract_usage_value(&self, path: &str, field: &HidBatteryField, report: &[u8]) -> Option<i32> {
        use windows::Win32::Devices::HumanInterfaceDevice::{
            HidD_FreePreparsedData, HidD_GetPreparsedData, HidP_Feature, HidP_GetUsageValue, HidP_Input,
        };
        use windows::Win32::Foundation::CloseHandle;

        let handle = Self::open_handle(path, 0)?;
        let mut preparsed = Default::default();
        let mut out = None;
        if unsafe { HidD_GetPreparsedData(handle, &mut preparsed) } {
            let rtype = match field.report_type {
                BatteryReportType::Feature => HidP_Feature,
                BatteryReportType::Input => HidP_Input,
            };
            let mut val = 0u32;
            if unsafe { HidP_GetUsageValue(rtype, field.usage_page, None, field.usage, &mut val, preparsed, report) }.is_ok() {
                out = Some(val as i32);
            }
            let _ = unsafe { HidD_FreePreparsedData(preparsed) };
        }
        unsafe {
            let _ = CloseHandle(handle);
        }
        out
    }

    fn exchange_report(&self, path: &str, request: &[u8], expected_len: usize, timeout_ms: u32) -> Option<Vec<u8>> {
        use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE};
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;

        let access = GENERIC_READ.0 | GENERIC_WRITE.0;
        let handle = Self::open_handle_flags(path, access, FILE_FLAG_OVERLAPPED)?;
        if !Self::write_overlapped(handle, request, timeout_ms.max(50)) {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return None;
        }
        let mut buf = vec![0u8; expected_len.max(64)];
        let read = Self::read_overlapped(handle, &mut buf, timeout_ms.max(50));
        unsafe {
            let _ = CloseHandle(handle);
        }
        read.map(|n| {
            buf.truncate(n);
            buf
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeHidIo {
        cols: Vec<HidCollectionInfo>,
        features: HashMap<(String, u8), Vec<u8>>,
        replies: HashMap<String, Vec<u8>>,
        sent_features: std::cell::RefCell<Vec<(String, Vec<u8>)>>,
    }

    impl HidIo for FakeHidIo {
        fn list_collections(&self) -> Vec<HidCollectionInfo> {
            self.cols.clone()
        }

        fn read_feature(&self, path: &str, report_id: u8, _len: usize) -> Option<Vec<u8>> {
            self.features.get(&(path.to_owned(), report_id)).cloned()
        }

        fn exchange_feature(&self, path: &str, request: &[u8], _reply_len: usize, _delay_ms: u32) -> Option<Vec<u8>> {
            self.sent_features.borrow_mut().push((path.to_owned(), request.to_vec()));
            self.features.get(&(path.to_owned(), *request.first().unwrap_or(&0))).cloned()
        }

        fn exchange_report(&self, path: &str, _request: &[u8], _expected_len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            self.replies.get(path).cloned()
        }
    }

    #[test]
    fn read_all_hid_dispatches_across_brands_and_skips_bluetooth_paths() {
        let mut razer_col = HidCollectionInfo {
            path: "\\\\?\\hid#vid_1532&pid_00b9&mi_00#7&1234&0&0000#{4d1e55b2}".into(),
            vendor_id: 0x1532,
            product_id: 0x00B9,
            feature_len: 90,
            product_name: "Razer Viper V3 Pro".into(),
            container: Some(77u128.to_be_bytes()),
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
            cols: vec![razer_col.clone(), bt_col],
            features,
            replies: HashMap::new(),
            sent_features: std::cell::RefCell::new(Vec::new()),
        };

        let list = read_all_hid(&io);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Razer Viper V3 Pro");
        assert_eq!(list[0].battery, Some(50));
        assert_eq!(list[0].container, Some(77u128.to_be_bytes()));
        assert!(list[0].connected);
        assert_eq!(io.sent_features.borrow().len(), 2);
        assert_eq!(io.sent_features.borrow()[0].1[1], 0x1F);
        assert_eq!(io.sent_features.borrow()[0].1[6], 0x07);
        assert_eq!(io.sent_features.borrow()[0].1[7], 0x80);
        assert_eq!(io.sent_features.borrow()[1].1[7], 0x84);
    }

    #[test]
    fn two_physical_devices_with_same_vid_pid_stay_distinct() {
        let mut dev1 = HidCollectionInfo {
            path: "\\\\?\\hid#vid_1532&pid_00b9&mi_00#7&1111&0&0000#{4d1e55b2}".into(),
            vendor_id: 0x1532,
            product_id: 0x00B9,
            feature_len: 90,
            product_name: "Razer 1".into(),
            ..Default::default()
        };
        dev1.feature_ids.insert(0);

        let mut dev2 = HidCollectionInfo {
            path: "\\\\?\\hid#vid_1532&pid_00b9&mi_00#7&2222&0&0000#{4d1e55b2}".into(),
            vendor_id: 0x1532,
            product_id: 0x00B9,
            feature_len: 90,
            product_name: "Razer 2".into(),
            ..Default::default()
        };
        dev2.feature_ids.insert(0);

        let make_feature = |raw: u8| {
            let mut f = vec![0u8; 90];
            f[0] = hid_razer::SUCCESS;
            f[6] = 0x07;
            f[7] = 0x80;
            f[9] = raw;
            f[88] = hid_razer::checksum(&f);
            f
        };

        let mut features = HashMap::new();
        features.insert((dev1.path.clone(), 0), make_feature(255));
        features.insert((dev2.path.clone(), 0), make_feature(102));

        let io = FakeHidIo {
            cols: vec![dev1, dev2],
            features,
            replies: HashMap::new(),
            sent_features: std::cell::RefCell::new(Vec::new()),
        };

        let list = read_all_hid(&io);
        assert_eq!(list.len(), 2);
        assert_ne!(list[0].key, list[1].key);
    }

    #[cfg(windows)]
    #[test]
    fn overlapped_read_times_out_and_cancels_cleanly() {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE};
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
        };
        use windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT};

        let pipe_name = format!(
            r"\\.\pipe\ridge-hid-overlapped-test-{}",
            std::process::id()
        );
        let wide: Vec<u16> = std::ffi::OsStr::new(&pipe_name).encode_wide().chain(Some(0)).collect();
        let server = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                1,
                64,
                64,
                0,
                None,
            )
        };
        assert!(!server.is_invalid());

        let client = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .unwrap();

        let mut buf = [0u8; 32];
        let start = std::time::Instant::now();
        let res = WinHidIo::read_overlapped(client, &mut buf, 40);
        let elapsed = start.elapsed();

        unsafe {
            let _ = CloseHandle(client);
            let _ = CloseHandle(server);
        }

        assert_eq!(res, None);
        assert!(elapsed < std::time::Duration::from_millis(500), "overlapped timeout took {elapsed:?}");
    }
}
