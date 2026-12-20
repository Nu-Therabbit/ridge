//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck/Native/Hid.cs. Copyright the BrimDeck authors; modified for Ridge.
//!
//! The Windows side of `HidIo`: SetupDi enumeration, and overlapped reads, writes and feature IOCTLs, each
//! with a timeout so that a sleeping device cannot hold the others' readings.

use std::time::{Duration, Instant};

use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};

use super::hid::{is_bluetooth_path, BatteryReportType, HidBatteryField, HidChannel, HidCollectionInfo, HidIo};
use super::hid_standard::is_battery_usage;

const IOCTL_HID_SET_FEATURE: u32 = 0x000B_0191;
const IOCTL_HID_GET_FEATURE: u32 = 0x000B_0192;
const IOCTL_HID_GET_INPUT_REPORT: u32 = 0x000B_01A2;
const WRITE_TIMEOUT_MS: u32 = 1000;
const CONTROL_TIMEOUT_MS: u32 = 500;
/// The container Windows gives every device built into the machine; it tells none of them apart.
const INTERNAL_CONTAINER: GUID = GUID::from_u128(0x00000000_0000_0000_ffff_ffffffffffff);

/// An overlapped operation's event and state, at a fixed address while the operation is pending.
struct Overlapped(Box<OVERLAPPED>);

impl Overlapped {
    fn new() -> Option<Self> {
        let event = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        Some(Self(Box::new(OVERLAPPED { hEvent: event, ..Default::default() })))
    }

    /// Waits for an operation just `started` on `handle`; cancels it after `timeout_ms`. The bytes moved.
    fn finish(&mut self, handle: HANDLE, started: windows::core::Result<()>, timeout_ms: u32) -> Option<usize> {
        if started.is_err_and(|e| e.code() != ERROR_IO_PENDING.to_hresult()) {
            return None;
        }
        let mut moved = 0u32;
        if unsafe { WaitForSingleObject(self.0.hEvent, timeout_ms) } != WAIT_OBJECT_0 {
            self.cancel(handle);
            return None;
        }
        unsafe { GetOverlappedResult(handle, &*self.0, &mut moved, false) }.ok()?;
        Some(moved as usize)
    }

    /// Cancels and waits until the driver has let go of the buffers.
    fn cancel(&mut self, handle: HANDLE) {
        let mut moved = 0u32;
        unsafe {
            let _ = CancelIoEx(handle, Some(&*self.0));
            let _ = GetOverlappedResult(handle, &*self.0, &mut moved, true);
        }
    }
}

impl Drop for Overlapped {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0.hEvent);
        }
    }
}

fn open(path: &str, access: u32) -> Option<HANDLE> {
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    let handle = unsafe {
        CreateFileW(PCWSTR(wide.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None)
    }
    .ok()?;
    (!handle.is_invalid()).then_some(handle)
}

/// One open collection, with at most one input read pending.
struct Device {
    handle: HANDLE,
    output_len: usize,
    overlapped: Overlapped,
    buffer: Vec<u8>,
    reading: bool,
}

impl Device {
    fn new(handle: HANDLE, input_len: usize, output_len: usize) -> Option<Self> {
        let Some(overlapped) = Overlapped::new() else {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return None;
        };
        let input_len = if input_len > 0 { input_len } else { 64 };
        Some(Self { handle, output_len, overlapped, buffer: vec![0; input_len], reading: false })
    }

    /// Starts a read, if none is pending.
    fn arm(&mut self) -> bool {
        if self.reading {
            return true;
        }
        unsafe {
            let _ = ResetEvent(self.overlapped.0.hEvent);
        }
        let started = unsafe { ReadFile(self.handle, Some(&mut self.buffer), None, Some(&mut *self.overlapped.0)) };
        self.reading = !started.is_err_and(|e| e.code() != ERROR_IO_PENDING.to_hresult());
        self.reading
    }

    fn cancel_read(&mut self) {
        if std::mem::take(&mut self.reading) {
            self.overlapped.cancel(self.handle);
        }
    }

    fn take_report(&mut self) -> Option<Vec<u8>> {
        self.reading = false;
        let mut moved = 0u32;
        unsafe { GetOverlappedResult(self.handle, &*self.overlapped.0, &mut moved, false) }.ok()?;
        (moved > 0).then(|| self.buffer[..moved as usize].to_vec())
    }

    fn write(&self, data: &[u8]) -> bool {
        let mut buffer = data.to_vec();
        buffer.resize(self.output_len.max(data.len()), 0);
        let Some(mut overlapped) = Overlapped::new() else { return false };
        let started = unsafe { WriteFile(self.handle, Some(&buffer), None, Some(&mut *overlapped.0)) };
        overlapped.finish(self.handle, started, WRITE_TIMEOUT_MS).is_some()
    }

    fn control(&self, code: u32, input: Option<&[u8]>, output: Option<&mut [u8]>) -> Option<usize> {
        let mut overlapped = Overlapped::new()?;
        let in_len = input.map_or(0, |b| b.len() as u32);
        let out_len = output.as_ref().map_or(0, |b| b.len() as u32);
        let started = unsafe {
            DeviceIoControl(
                self.handle,
                code,
                input.map(|b| b.as_ptr().cast()),
                in_len,
                output.map(|b| b.as_mut_ptr().cast()),
                out_len,
                None,
                Some(&mut *overlapped.0),
            )
        };
        overlapped.finish(self.handle, started, CONTROL_TIMEOUT_MS)
    }

    /// The report, at the length asked, and the bytes the device returned.
    fn get_report(&self, code: u32, report_id: u8, len: usize) -> Option<(Vec<u8>, usize)> {
        let mut buffer = vec![0; len.max(2)];
        buffer[0] = report_id;
        let moved = self.control(code, None, Some(&mut buffer))?;
        Some((buffer, moved))
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.cancel_read();
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

struct WinChannel {
    devices: Vec<Device>,
    feature_len: usize,
    /// The bytes the last feature or input report asked for brought, the report id's place included.
    received: usize,
}

impl WinChannel {
    fn get_report(&mut self, code: u32, report_id: u8, len: usize) -> Option<Vec<u8>> {
        let (report, moved) = self.devices.first()?.get_report(code, report_id, len)?;
        // Windows leaves an unnumbered report's empty id out of its count.
        self.received = if report_id == 0 { (moved + 1).min(report.len()) } else { moved };
        Some(report)
    }
}

/// A field of a report that came short counts only if none of its bits depend on the bytes that did not
/// arrive: it must read the same whatever stands there.
fn received_value(report: &[u8], received: usize, mut parse: impl FnMut(&mut [u8]) -> Option<i32>) -> Option<i32> {
    if received < 2 {
        return None;
    }
    let mut bytes = report.to_vec();
    if received >= bytes.len() {
        return parse(&mut bytes);
    }
    bytes[received..].fill(0);
    let value = parse(&mut bytes)?;
    bytes[received..].fill(0xFF);
    (parse(&mut bytes) == Some(value)).then_some(value)
}

impl HidChannel for WinChannel {
    fn flush(&mut self) {
        for device in &mut self.devices {
            device.cancel_read();
            unsafe {
                let _ = HidD_FlushQueue(device.handle);
            }
        }
    }

    fn write(&mut self, index: usize, data: &[u8]) -> bool {
        self.devices.get(index).is_some_and(|d| d.write(data))
    }

    fn read(&mut self, timeout: Duration) -> Option<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        loop {
            let mut armed = Vec::new();
            let mut events = Vec::new();
            for (i, device) in self.devices.iter_mut().enumerate() {
                if device.arm() {
                    armed.push(i);
                    events.push(device.overlapped.0.hEvent);
                }
            }
            if events.is_empty() {
                return None;
            }
            let left = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
            let signaled = unsafe { WaitForMultipleObjects(&events, false, left) }.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            // Timed out or failed: the pending reads stay armed for the next call.
            let &index = armed.get(signaled)?;
            if let Some(report) = self.devices[index].take_report() {
                self.received = report.len();
                return Some(report);
            }
            if left == 0 {
                return None;
            }
        }
    }

    fn get_feature(&mut self, report_id: u8, len: usize) -> Option<Vec<u8>> {
        self.get_report(IOCTL_HID_GET_FEATURE, report_id, len)
    }

    fn set_feature(&mut self, data: &[u8]) -> bool {
        let mut buffer = data.to_vec();
        buffer.resize(self.feature_len.max(data.len()), 0);
        self.devices.first().is_some_and(|d| d.control(IOCTL_HID_SET_FEATURE, Some(&buffer), None).is_some())
    }

    fn get_input(&mut self, report_id: u8, len: usize) -> Option<Vec<u8>> {
        self.get_report(IOCTL_HID_GET_INPUT_REPORT, report_id, len)
    }

    fn usage_value(&mut self, field: &HidBatteryField, report: &[u8]) -> Option<i32> {
        let handle = self.devices.first()?.handle;
        let kind = match field.report_type {
            BatteryReportType::Feature => HidP_Feature,
            BatteryReportType::Input => HidP_Input,
        };
        let mut preparsed = PHIDP_PREPARSED_DATA::default();
        if !unsafe { HidD_GetPreparsedData(handle, &mut preparsed) } {
            return None;
        }
        let value = received_value(report, self.received, |bytes| {
            if field.button {
                let max = unsafe { HidP_MaxUsageListLength(kind, Some(field.usage_page), preparsed) };
                let mut usages = vec![0u16; max as usize];
                let mut count = max;
                (max > 0
                    && unsafe {
                        HidP_GetUsages(kind, field.usage_page, None, usages.as_mut_ptr(), &mut count, preparsed, bytes)
                    }
                    .is_ok())
                .then(|| i32::from(usages[..count as usize].contains(&field.usage)))
            } else {
                let mut value = 0u32;
                unsafe { HidP_GetUsageValue(kind, field.usage_page, None, field.usage, &mut value, preparsed, bytes) }
                    .is_ok()
                    .then_some(value as i32)
            }
        });
        unsafe {
            let _ = HidD_FreePreparsedData(preparsed);
        }
        value
    }
}

fn utf16_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_owned()
}

/// The battery and charging usages among `min..=max` of `page`.
fn wanted_usages(page: u16, min: u16, max: u16) -> Vec<u16> {
    [0x20, 0x3B, 0x44, 0x64, 0x65, 0x66]
        .into_iter()
        .filter(|&u| (min..=max).contains(&u) && (is_battery_usage(page, u) || (page == 0x85 && u == 0x44)))
        .collect()
}

/// Fills the usage, report lengths, report ids and battery fields from the collection's report descriptor.
unsafe fn describe(preparsed: PHIDP_PREPARSED_DATA, info: &mut HidCollectionInfo) {
    let mut caps = HIDP_CAPS::default();
    if unsafe { HidP_GetCaps(preparsed, &mut caps) }.is_err() {
        return;
    }
    info.usage_page = caps.UsagePage;
    info.usage = caps.Usage;
    info.input_len = caps.InputReportByteLength as usize;
    info.output_len = caps.OutputReportByteLength as usize;
    info.feature_len = caps.FeatureReportByteLength as usize;

    let kinds = [
        (HidP_Input, caps.NumberInputValueCaps, caps.NumberInputButtonCaps, Some(BatteryReportType::Input)),
        (HidP_Output, caps.NumberOutputValueCaps, caps.NumberOutputButtonCaps, None),
        (HidP_Feature, caps.NumberFeatureValueCaps, caps.NumberFeatureButtonCaps, Some(BatteryReportType::Feature)),
    ];
    for (kind, value_count, button_count, report_type) in kinds {
        let ids = match report_type {
            Some(BatteryReportType::Input) => &mut info.input_ids,
            Some(BatteryReportType::Feature) => &mut info.feature_ids,
            None => &mut info.output_ids,
        };
        let mut field = |report_id, usage_page, usage, logical_min, logical_max, button| {
            if let Some(report_type) = report_type {
                info.battery_fields.push(HidBatteryField { report_type, report_id, usage_page, usage, logical_min, logical_max, button });
            }
        };
        if value_count > 0 {
            let mut n = value_count;
            let mut values = vec![HIDP_VALUE_CAPS::default(); value_count as usize];
            if unsafe { HidP_GetValueCaps(kind, values.as_mut_ptr(), &mut n, preparsed) }.is_ok() {
                for cap in &values[..n as usize] {
                    ids.insert(cap.ReportID);
                    let (min, max) = unsafe {
                        if cap.IsRange {
                            (cap.Anonymous.Range.UsageMin, cap.Anonymous.Range.UsageMax)
                        } else {
                            (cap.Anonymous.NotRange.Usage, cap.Anonymous.NotRange.Usage)
                        }
                    };
                    for usage in wanted_usages(cap.UsagePage, min, max) {
                        field(cap.ReportID, cap.UsagePage, usage, cap.LogicalMin, cap.LogicalMax, false);
                    }
                }
            }
        }
        if button_count > 0 {
            let mut n = button_count;
            let mut buttons = vec![HIDP_BUTTON_CAPS::default(); button_count as usize];
            if unsafe { HidP_GetButtonCaps(kind, buttons.as_mut_ptr(), &mut n, preparsed) }.is_ok() {
                for cap in &buttons[..n as usize] {
                    ids.insert(cap.ReportID);
                    let (min, max) = unsafe {
                        if cap.IsRange {
                            (cap.Anonymous.Range.UsageMin, cap.Anonymous.Range.UsageMax)
                        } else {
                            (cap.Anonymous.NotRange.Usage, cap.Anonymous.NotRange.Usage)
                        }
                    };
                    // A button says on or off: of these only the charging state is one.
                    for usage in wanted_usages(cap.UsagePage, min, max) {
                        if cap.UsagePage == 0x85 && usage == 0x44 {
                            field(cap.ReportID, cap.UsagePage, usage, 0, 1, true);
                        }
                    }
                }
            }
        }
    }
}

pub struct WinHidIo;

impl HidIo for WinHidIo {
    fn list_collections(&self) -> Vec<HidCollectionInfo> {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{CM_Get_DevNode_PropertyW, CR_SUCCESS};
        use windows::Win32::Devices::Properties::{DEVPKEY_Device_ContainerId, DEVPROPTYPE, DEVPROP_TYPE_GUID};

        let mut out = Vec::new();
        for_each_interface(|path, dev_info| unsafe {
            if is_bluetooth_path(&path) && !path_ids(&path).is_some_and(|(vid, pid)| super::hid_controllers::playstation(vid, pid)) {
                // Listed by name only, so that a machine whose only HID devices are Bluetooth ones is not
                // taken for a failed listing.
                out.push(HidCollectionInfo { path, ..Default::default() });
                return;
            }
            let Some(handle) = open(&path, 0) else { return };
            let mut attrs = HIDD_ATTRIBUTES { Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32, ..Default::default() };
            if !HidD_GetAttributes(handle, &mut attrs) {
                let _ = CloseHandle(handle);
                return;
            }
            let mut info =
                HidCollectionInfo { path, vendor_id: attrs.VendorID, product_id: attrs.ProductID, ..Default::default() };
            let mut container = GUID::zeroed();
            let mut prop_type = DEVPROPTYPE(0);
            let mut prop_size = std::mem::size_of::<GUID>() as u32;
            if CM_Get_DevNode_PropertyW(
                dev_info.DevInst,
                &DEVPKEY_Device_ContainerId,
                &mut prop_type,
                Some(&mut container as *mut GUID as *mut u8),
                &mut prop_size,
                0,
            ) == CR_SUCCESS
                && prop_type == DEVPROP_TYPE_GUID
                && prop_size as usize == std::mem::size_of::<GUID>()
                && container != GUID::zeroed()
                && container != INTERNAL_CONTAINER
            {
                info.container = Some(super::bluetooth::guid_to_bytes(container));
            }
            let mut preparsed = PHIDP_PREPARSED_DATA::default();
            if HidD_GetPreparsedData(handle, &mut preparsed) {
                describe(preparsed, &mut info);
                let _ = HidD_FreePreparsedData(preparsed);
            }
            let mut name = [0u16; 128];
            if HidD_GetProductString(handle, name.as_mut_ptr().cast(), (name.len() * 2) as u32) {
                info.product_name = utf16_string(&name);
            }
            let mut serial = [0u16; 128];
            if HidD_GetSerialNumberString(handle, serial.as_mut_ptr().cast(), (serial.len() * 2) as u32) {
                info.serial = utf16_string(&serial);
            }
            let _ = CloseHandle(handle);
            out.push(info);
        });
        out
    }

    fn open<'a>(&'a self, collections: &[&HidCollectionInfo], read_write: bool) -> Option<Box<dyn HidChannel + 'a>> {
        let access = if read_write { GENERIC_READ.0 | GENERIC_WRITE.0 } else { 0 };
        Some(open_channel(collections, access)?)
    }

    fn open_input<'a>(&'a self, collection: &HidCollectionInfo) -> Option<Box<dyn HidChannel + 'a>> {
        Some(open_channel(&[collection], GENERIC_READ.0)?)
    }
}

/// Every present HID interface: its path and device node.
fn for_each_interface(mut each: impl FnMut(String, &windows::Win32::Devices::DeviceAndDriverInstallation::SP_DEVINFO_DATA)) {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
    };
    unsafe {
        let guid = HidD_GetHidGuid();
        let Ok(set) = SetupDiGetClassDevsW(Some(&guid), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else {
            return;
        };
        if set.is_invalid() {
            return;
        }
        for i in 0u32.. {
            let mut data =
                SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(set, None, &guid, i, &mut data).is_err() {
                break;
            }
            let mut needed = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(set, &data, None, 0, Some(&mut needed), None);
            if needed == 0 {
                continue;
            }
            // u32 elements keep the struct's alignment.
            let mut buf = vec![0u32; (needed as usize).div_ceil(4)];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            let mut dev_info = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiGetDeviceInterfaceDetailW(set, &data, Some(detail), needed, None, Some(&mut dev_info)).is_err() {
                continue;
            }
            let path_ptr = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
            let mut len = 0usize;
            while *path_ptr.add(len) != 0 {
                len += 1;
            }
            each(String::from_utf16_lossy(std::slice::from_raw_parts(path_ptr, len)), &dev_info);
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
}

/// The product strings of the wired or 2.4 GHz HID collections with these ids, each opened with no access and asked once a run
/// (BrimDeck's GamingBatteries.HidName): Windows.Gaming.Input names a pad on an Xbox 360 id as Windows' own, the collection as its maker.
pub fn product_names(vendor: u16, product: u16) -> Vec<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static NAMES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let mut names = Vec::new();
    let Ok(mut known) = NAMES.get_or_init(Mutex::default).lock() else { return names };
    for_each_interface(|path, _| {
        if is_bluetooth_path(&path) || path_ids(&path) != Some((vendor, product)) {
            return;
        }
        if let Some(name) = known.get(&path) {
            names.push(name.clone());
            return;
        }
        let Some(handle) = open(&path, 0) else { return };
        let mut name = [0u16; 128];
        let read = unsafe { HidD_GetProductString(handle, name.as_mut_ptr().cast(), (name.len() * 2) as u32) };
        let _ = unsafe { CloseHandle(handle) };
        if read {
            let name = utf16_string(&name);
            if !name.is_empty() {
                known.insert(path, name.clone());
                names.push(name);
            }
        }
    });
    names
}

/// Windows USB and Bluetooth paths name their VID/PID as `vid_05ac&pid_...` or `vid&000205ac_pid&...`.
fn path_ids(path: &str) -> Option<(u16, u16)> {
    let lower = path.to_ascii_lowercase();
    let (_, ids) = lower.split_once("vid").filter(|(_, rest)| rest.starts_with(['_', '&']))?;
    let (vendor, product) = ids.trim_start_matches(['_', '&']).split_once("pid")?;
    let vendor = vendor.trim_end_matches(['_', '&']);
    let product = product.trim_start_matches(['_', '&']);
    Some((u16::from_str_radix(vendor.get(vendor.len().checked_sub(4)?..)?, 16).ok()?, u16::from_str_radix(product.get(..4)?, 16).ok()?))
}

fn open_channel(collections: &[&HidCollectionInfo], access: u32) -> Option<Box<WinChannel>> {
    let mut devices = Vec::new();
    for (i, col) in collections.iter().enumerate() {
        match open(&col.path, access).and_then(|h| Device::new(h, col.input_len, col.output_len)) {
            Some(device) => devices.push(device),
            None if i == 0 => return None,
            None => {}
        }
    }
    Some(Box::new(WinChannel { devices, feature_len: collections.first()?.feature_len, received: 0 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_report_gives_only_the_fields_that_arrived() {
        let second = |b: &mut [u8]| Some(i32::from(b[1]));
        let fourth = |b: &mut [u8]| Some(i32::from(b[3]));
        let report = [5, 60, 0, 0];
        assert_eq!(received_value(&report, 2, second), Some(60));
        assert_eq!(received_value(&report, 2, fourth), None);
        assert_eq!(received_value(&report, 4, fourth), Some(0));
        assert_eq!(received_value(&report, 1, second), None);
    }

    #[test]
    fn a_read_times_out_and_cancels_cleanly() {
        use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT};

        let pipe_name = format!(r"\\.\pipe\ridge-hid-overlapped-test-{}", std::process::id());
        let wide: Vec<u16> = pipe_name.encode_utf16().chain(Some(0)).collect();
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
        let client = open(&pipe_name, GENERIC_READ.0 | GENERIC_WRITE.0).unwrap();
        let mut channel = WinChannel { devices: vec![Device::new(client, 32, 32).unwrap()], feature_len: 0, received: 0 };

        let start = Instant::now();
        assert_eq!(channel.read(Duration::from_millis(40)), None);
        assert!(start.elapsed() < Duration::from_millis(500), "read took {:?}", start.elapsed());

        // The read left pending is cancelled with the channel.
        drop(channel);
        unsafe {
            let _ = CloseHandle(server);
        }
    }
}
