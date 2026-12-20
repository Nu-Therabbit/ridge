//! The quick panel's Bluetooth page: the paired devices, with their connection and battery, from the same read of Windows'
//! device store the status alerts use (sysevents.rs `BT_PAIRED`). Never a watcher on association endpoints, which kept the
//! radio searching for devices and broke Bluetooth audio on some PCs (issue #48). AirPods' and Beats' own levels are the one
//! exception: a short passive advertisement scan while one is connected (batteries/apple.rs). Bars call it for the page, and the notch for the
//! Device batteries widget's source and the closed row's part; no other window (`bar::from_bar`).

use serde::Serialize;
use tauri::WebviewWindow;

use super::bar;

/// One row of the page.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BtRow {
    id: String,
    name: String,
    /// Windows' device categories ("Audio.Headphone", "Input.Mouse"), for the icon.
    categories: Vec<String>,
    connected: bool,
    battery: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    charging: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    time_left_mins: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    time_to_full_mins: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    parts: Vec<crate::batteries::apple::PartBattery>,
}

impl BtRow {
    fn from_reading(d: crate::batteries::DeviceReading) -> Self {
        Self {
            id: d.id,
            name: d.name,
            categories: d.categories,
            connected: d.connected,
            battery: d.battery,
            charging: d.charging,
            time_left_mins: d.time_left_mins,
            time_to_full_mins: d.time_to_full_mins,
            parts: d.parts,
        }
    }
}

/// The paired devices, read once from the device store (no association-endpoint watcher; a passive scan only for connected
/// AirPods or Beats); the battery only for connected ones.
#[tauri::command]
pub async fn taskbar_bt_devices(window: WebviewWindow) -> Result<Vec<BtRow>, String> {
    // The notch reads the list too, for the Device batteries widget's source and the closed row's part.
    if window.label() != "notch" {
        bar::from_bar(&window)?;
    }
    crate::quick::blocking(|| {
        let list = crate::batteries::read_all_paired()?;
        Ok(list.into_iter().map(BtRow::from_reading).collect())
    })
    .await
    .map_err(|_| "failed".to_string())?
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::batteries::ble::BleBatteryReport;
    use crate::batteries::bluetooth::DevNodeBattery;
    use crate::batteries::{merge_and_read, DeviceSeam, PairedNode};

    struct Seam {
        nodes: Vec<PairedNode>,
        devnode: HashMap<String, DevNodeBattery>,
    }

    impl DeviceSeam for Seam {
        fn list_paired(&self) -> Vec<PairedNode> {
            self.nodes.clone()
        }

        fn read_devnode_battery(&self, address: &str, _container: Option<[u8; 16]>) -> Option<DevNodeBattery> {
            crate::batteries::bluetooth::normalize_mac(address).and_then(|m| self.devnode.get(&m).copied())
        }

        fn read_ble_gatt(&self, _id: &str, _address: &str) -> Option<BleBatteryReport> {
            None
        }
    }

    fn node(id: &str, name: &str, mac: &str, container: Option<u128>, connected: bool) -> PairedNode {
        PairedNode {
            id: id.into(),
            name: name.into(),
            categories: vec![],
            address: mac.into(),
            container: container.map(u128::to_be_bytes),
            connected,
            is_le: false,
        }
    }

    #[test]
    fn paired_devices_are_one_row_each_connected_first() {
        let mut seam = Seam {
            nodes: vec![
                node("a", "Mouse", "aa:00:00:00:00:01", None, false),
                node("b", "Buds", "bb:00:00:00:00:02", Some(1), false),
                node("c", "Buds", "bb:00:00:00:00:02", Some(1), true),
                node("d", "keyboard", "cc:00:00:00:00:03", None, true),
            ],
            devnode: HashMap::new(),
        };
        seam.devnode.insert("BB0000000002".into(), DevNodeBattery { level: 70, charging: None });

        let list: Vec<BtRow> = merge_and_read(&seam).into_iter().map(BtRow::from_reading).collect();
        assert_eq!(
            list.iter().map(|r| (r.id.as_str(), r.connected, r.battery)).collect::<Vec<_>>(),
            [("c", true, Some(70)), ("d", true, None), ("a", false, None)]
        );
    }

    #[test]
    fn a_merged_device_keeps_the_battery_either_node_has() {
        let mut seam = Seam {
            nodes: vec![
                node("x", "Pods", "dd:00:00:00:00:04", Some(2), true),
                node("y", "Pods", "dd:00:00:00:00:04", Some(2), false),
            ],
            devnode: HashMap::new(),
        };
        seam.devnode.insert("DD0000000004".into(), DevNodeBattery { level: 40, charging: None });

        let list: Vec<BtRow> = merge_and_read(&seam).into_iter().map(BtRow::from_reading).collect();
        assert_eq!(
            list,
            [BtRow {
                id: "x".into(),
                name: "Pods".into(),
                categories: vec![],
                connected: true,
                battery: Some(40),
                charging: None,
                time_left_mins: None,
                time_to_full_mins: None,
                parts: Vec::new(),
            }]
        );
    }
}
