//! The quick panel's Bluetooth page: the paired devices, with their connection and battery, from the same read of Windows'
//! device store the status alerts use (sysevents.rs `BT_PAIRED`). Never a watcher on association endpoints, which kept the
//! radio searching for devices and broke Bluetooth audio on some PCs (issue #48). Bars call it for the page, and the notch for the
//! Device batteries widget's source and the closed row's part; no other window (`bar::from_bar`).

use serde::Serialize;
use tauri::WebviewWindow;
#[cfg(test)]
use windows::core::GUID;

use super::bar;

/// One row of the page.
#[derive(Serialize, Debug, PartialEq)]
pub struct BtRow {
    id: String,
    name: String,
    /// Windows' device categories ("Audio.Headphone", "Input.Mouse"), for the icon.
    categories: Vec<String>,
    connected: bool,
    battery: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    charging: Option<bool>,
}

/// One row per device, connected first, then by name. Windows may keep a device as two nodes (classic and LE) in one container:
/// they make one row, the connected node's (else the first), connected if either is, with the battery the first one has.
#[cfg(test)]
fn rows(list: Vec<(BtRow, Option<GUID>)>) -> Vec<BtRow> {
    let mut merged: Vec<(BtRow, Option<GUID>)> = Vec::new();
    for (row, container) in list {
        match merged.iter_mut().find(|(_, c)| container.is_some() && *c == container) {
            Some((kept, _)) => {
                let (connected, battery) = (kept.connected || row.connected, kept.battery.or(row.battery));
                if row.connected && !kept.connected {
                    *kept = row;
                }
                kept.connected = connected;
                kept.battery = battery;
            }
            None => merged.push((row, container)),
        }
    }
    let mut rows: Vec<BtRow> = merged.into_iter().map(|(row, _)| row).collect();
    rows.sort_by_key(|r| (!r.connected, r.name.to_lowercase()));
    rows
}

/// The paired devices, read once from the device store (no watcher, no radio search); the battery only for connected ones.
#[tauri::command]
pub async fn taskbar_bt_devices(window: WebviewWindow) -> Result<Vec<BtRow>, String> {
    // The notch reads the list too, for the Device batteries widget's source and the closed row's part.
    if window.label() != "notch" {
        bar::from_bar(&window)?;
    }
    crate::quick::blocking(|| {
        let list = crate::batteries::read_all_paired()?;
        Ok(list
            .into_iter()
            .map(|d| BtRow {
                id: d.id,
                name: d.name,
                categories: d.categories,
                connected: d.connected,
                battery: d.battery,
                charging: d.charging,
            })
            .collect())
    })
    .await
    .map_err(|_| "failed".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, name: &str, connected: bool, battery: Option<u8>) -> BtRow {
        BtRow { id: id.into(), name: name.into(), categories: vec![], connected, battery, charging: None }
    }

    #[test]
    fn paired_devices_are_one_row_each_connected_first() {
        let buds = GUID::from_u128(1);
        let list = rows(vec![
            (row("a", "Mouse", false, None), None),
            (row("b", "Buds", false, None), Some(buds)), // the classic node
            (row("c", "Buds", true, Some(70)), Some(buds)), // the LE node of the same buds
            (row("d", "keyboard", true, None), None),
        ]);
        assert_eq!(
            list.iter().map(|r| (r.id.as_str(), r.connected, r.battery)).collect::<Vec<_>>(),
            [("c", true, Some(70)), ("d", true, None), ("a", false, None)]
        );
    }

    #[test]
    fn a_merged_device_keeps_the_battery_either_node_has() {
        let g = GUID::from_u128(2);
        let list = rows(vec![(row("x", "Pods", true, None), Some(g)), (row("y", "Pods", false, Some(40)), Some(g))]);
        assert_eq!(list, [BtRow { id: "x".into(), name: "Pods".into(), categories: vec![], connected: true, battery: Some(40), charging: None }]);
    }
}
