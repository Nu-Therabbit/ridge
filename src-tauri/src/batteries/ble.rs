//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck/Native/BleBatteries.cs. Copyright the BrimDeck authors; modified for Ridge.

#[cfg(windows)]
use windows::core::{GUID, HSTRING};
#[cfg(windows)]
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristic, GattCommunicationStatus, GattDeviceService,
};
#[cfg(windows)]
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice};
#[cfg(windows)]
use windows::Storage::Streams::DataReader;

/// Standard Bluetooth GATT Battery Service UUID (`0x180F`).
pub const GATT_BATTERY_SERVICE_UUID_U128: u128 = 0x0000_180F_0000_1000_8000_00805F9B34FB;
/// Battery Level characteristic (`0x2A19`).
pub const GATT_BATTERY_LEVEL_CHAR_UUID_U128: u128 = 0x0000_2A19_0000_1000_8000_00805F9B34FB;
/// Battery Power State characteristic (`0x2A1A`).
pub const GATT_BATTERY_POWER_STATE_CHAR_UUID_U128: u128 = 0x0000_2A1A_0000_1000_8000_00805F9B34FB;
/// Battery Level Status characteristic (`0x2BED`, BAS v1.1).
pub const GATT_BATTERY_LEVEL_STATUS_CHAR_UUID_U128: u128 = 0x0000_2BED_0000_1000_8000_00805F9B34FB;

/// Raw bytes read from a BLE GATT Battery Service.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BleBatteryReport {
    pub level_bytes: Vec<u8>,
    pub power_state_bytes: Option<Vec<u8>>,
    pub level_status_bytes: Option<Vec<u8>>,
}

/// Parses GATT `0x2A19` Battery Level (`0..=100`).
pub fn parse_ble_battery_level(bytes: &[u8]) -> Option<u8> {
    let &b = bytes.first()?;
    (b <= 100).then_some(b)
}

/// Parses GATT `0x2A1A` Battery Power State 1-byte bitfield.
/// Bits 4..=5 represent Charging State: `0b11` (3) = charging, `0b10` (2) = not charging, `0b00`/`0b01` = unknown/not chargeable.
pub fn parse_ble_power_state(bytes: &[u8]) -> Option<bool> {
    let &b = bytes.first()?;
    match (b >> 4) & 0b11 {
        3 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Parses GATT `0x2BED` Battery Level Status characteristic (BAS v1.1).
/// Byte 0 is flags, bytes 1..=2 are a 16-bit LE power-state field where bits 5..=6 encode charge state:
/// `1` = charging, `2` = discharging, `3` = not charging, `0` = unknown.
pub fn parse_ble_level_status_charging(bytes: &[u8]) -> Option<bool> {
    if bytes.len() < 3 {
        return None;
    }
    let power_state = u16::from_le_bytes([bytes[1], bytes[2]]);
    match (power_state >> 5) & 0b11 {
        1 => Some(true),
        2 | 3 => Some(false),
        _ => None,
    }
}

/// Combines raw GATT Battery Service characteristic payloads into `(level, charging)`.
pub fn parse_gatt_report(report: &BleBatteryReport) -> Option<(u8, Option<bool>)> {
    let level = parse_ble_battery_level(&report.level_bytes)?;
    let charging = report
        .power_state_bytes
        .as_deref()
        .and_then(parse_ble_power_state)
        .or_else(|| report.level_status_bytes.as_deref().and_then(parse_ble_level_status_charging));
    Some((level, charging))
}

/// Reads the BLE GATT Battery Service for an already-connected paired device using cached GATT handles
/// (never initiates radio scanning or association-endpoint watchers).
#[cfg(windows)]
pub fn read_ble_gatt_cached(id: &str, address: &str) -> Option<BleBatteryReport> {
    if crate::standby::asleep() {
        return None;
    }
    let device = open_connected_le_device(id, address)?;
    let report = read_device_battery_service(&device);
    let _ = device.Close();
    report
}

#[cfg(windows)]
fn open_connected_le_device(id: &str, address: &str) -> Option<BluetoothLEDevice> {
    let from_id = (!id.is_empty())
        .then(|| BluetoothLEDevice::FromIdAsync(&HSTRING::from(id)).and_then(|op| op.join()).ok())
        .flatten();
    let device = from_id.or_else(|| {
        let addr = super::bluetooth::parse_bluetooth_address(address)?;
        BluetoothLEDevice::FromBluetoothAddressAsync(addr).and_then(|op| op.join()).ok()
    })?;
    if device.ConnectionStatus().ok() != Some(BluetoothConnectionStatus::Connected) {
        let _ = device.Close();
        return None;
    }
    Some(device)
}

#[cfg(windows)]
fn read_device_battery_service(device: &BluetoothLEDevice) -> Option<BleBatteryReport> {
    let service_uuid = GUID::from_u128(GATT_BATTERY_SERVICE_UUID_U128);
    let services_res = device
        .GetGattServicesForUuidWithCacheModeAsync(service_uuid, BluetoothCacheMode::Cached)
        .and_then(|op| op.join())
        .ok()?;
    if services_res.Status().ok() != Some(GattCommunicationStatus::Success) {
        return None;
    }
    let services = services_res.Services().ok()?;
    let service: GattDeviceService = services.First().ok()?.next()?;

    let level_bytes = read_char_bytes(&service, GATT_BATTERY_LEVEL_CHAR_UUID_U128, true).unwrap_or_default();
    let power_state_bytes = read_char_bytes(&service, GATT_BATTERY_POWER_STATE_CHAR_UUID_U128, false);
    let level_status_bytes = read_char_bytes(&service, GATT_BATTERY_LEVEL_STATUS_CHAR_UUID_U128, false);

    let _ = service.Close();
    if level_bytes.is_empty() {
        return None;
    }
    Some(BleBatteryReport {
        level_bytes,
        power_state_bytes,
        level_status_bytes,
    })
}

#[cfg(windows)]
fn read_char_bytes(service: &GattDeviceService, uuid: u128, allow_uncached_fallback: bool) -> Option<Vec<u8>> {
    let chars_res = service
        .GetCharacteristicsForUuidWithCacheModeAsync(GUID::from_u128(uuid), BluetoothCacheMode::Cached)
        .and_then(|op| op.join())
        .ok()?;
    if chars_res.Status().ok() != Some(GattCommunicationStatus::Success) {
        return None;
    }
    let ch: GattCharacteristic = chars_res.Characteristics().ok()?.First().ok()?.next()?;
    let cached = read_gatt_value(&ch, BluetoothCacheMode::Cached);
    if cached.is_some() || !allow_uncached_fallback {
        return cached;
    }
    read_gatt_value(&ch, BluetoothCacheMode::Uncached)
}

#[cfg(windows)]
fn read_gatt_value(ch: &GattCharacteristic, mode: BluetoothCacheMode) -> Option<Vec<u8>> {
    let res = ch.ReadValueWithCacheModeAsync(mode).and_then(|op| op.join()).ok()?;
    if res.Status().ok() != Some(GattCommunicationStatus::Success) {
        return None;
    }
    let buf = res.Value().ok()?;
    let len = buf.Length().ok()? as usize;
    if len == 0 {
        return None;
    }
    let reader = DataReader::FromBuffer(&buf).ok()?;
    let mut bytes = vec![0u8; len];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ble_battery_level_bytes() {
        assert_eq!(parse_ble_battery_level(&[]), None);
        assert_eq!(parse_ble_battery_level(&[0]), Some(0));
        assert_eq!(parse_ble_battery_level(&[72]), Some(72));
        assert_eq!(parse_ble_battery_level(&[100, 0x01]), Some(100));
        assert_eq!(parse_ble_battery_level(&[101]), None);
        assert_eq!(parse_ble_battery_level(&[255]), None);
    }

    #[test]
    fn parses_ble_power_state_charging_bits() {
        assert_eq!(parse_ble_power_state(&[]), None);
        assert_eq!(parse_ble_power_state(&[0b0011_0000]), Some(true));
        assert_eq!(parse_ble_power_state(&[0b0010_0000]), Some(false));
        assert_eq!(parse_ble_power_state(&[0b0001_0000]), None);
        assert_eq!(parse_ble_power_state(&[0b0000_0000]), None);
    }

    #[test]
    fn parses_ble_level_status_charging_bits() {
        assert_eq!(parse_ble_level_status_charging(&[0x01, 0x00]), None);
        let charging = (1u16 << 5).to_le_bytes();
        assert_eq!(parse_ble_level_status_charging(&[0x01, charging[0], charging[1]]), Some(true));
        let discharging = (2u16 << 5).to_le_bytes();
        assert_eq!(parse_ble_level_status_charging(&[0x01, discharging[0], discharging[1]]), Some(false));
        let not_charging = (3u16 << 5).to_le_bytes();
        assert_eq!(parse_ble_level_status_charging(&[0x01, not_charging[0], not_charging[1]]), Some(false));
    }

    #[test]
    fn combines_gatt_report() {
        let report = BleBatteryReport {
            level_bytes: vec![80],
            power_state_bytes: Some(vec![0b0011_0000]),
            level_status_bytes: None,
        };
        assert_eq!(parse_gatt_report(&report), Some((80, Some(true))));

        let fallback = BleBatteryReport {
            level_bytes: vec![19],
            power_state_bytes: None,
            level_status_bytes: Some(vec![0x01, 0x40, 0x00]),
        };
        assert_eq!(parse_gatt_report(&fallback), Some((19, Some(false))));
    }
}
