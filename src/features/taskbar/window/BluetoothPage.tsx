import { useEffect, useLayoutEffect, useState } from "react";
import { t } from "../../../i18n";
import { btIcon } from "../../../notch/row/status";
import { STATUS_ICON } from "../../../notch/row/statusIcons";
import { taskbar } from "../../../platform/services";
import { RadioSwitch, type SwitchJob } from "../../overview/QuickControls";
import { sizeQuickPage } from "../panel";
import { PAGE_ROW } from "../panelModel";
import { btLine, btPartRows, btRows, btView, type BtDevice } from "../quickPages";
import { QuickPageFrame, away } from "./QuickPage";

/**
 * The quick panel's Bluetooth page: the paired devices, connected first with their battery, each opening Bluetooth in Settings. `on` is
 * null until the radios are read: opened from the Device batteries widget, the panel mounts fresh and has not read them yet.
 */
export function BluetoothPage({ on, job }: { on: boolean | null; job: SwitchJob }) {
  const [devices, setDevices] = useState<BtDevice[] | null>(null);
  const [failed, setFailed] = useState(false);
  // A failed read keeps the last list.
  const read = () =>
    void taskbar.btDevices().then(
      (d) => {
        setDevices(d);
        setFailed(false);
      },
      () => setFailed(true),
    );
  const view = btView(on, devices, failed);

  // Read when the page opens (including when BT is off so 2.4 GHz/wired HID devices still show) and on BT/device changes.
  useEffect(() => {
    read();
  }, [on]);
  useEffect(() => taskbar.onBluetooth(read), []);

  const partRows = btPartRows(devices ?? []);
  useLayoutEffect(() => sizeQuickPage("bluetooth", btRows(view, partRows.length), 0), [view, partRows.length]);

  return (
    <QuickPageFrame
      title={t("Bluetooth")}
      actions={<RadioSwitch kind="bluetooth" on={on === true} job={job} />}
      note={job.note}
      footer={{ label: t("Weitere Bluetooth-Geräte"), onClick: () => away(() => taskbar.settings("bluetooth")) }}
    >
      {view === "off" && <p className="px-1 text-footnote text-label-2">{t("Bluetooth ist ausgeschaltet")}</p>}
      {view === "failed" && <p className="px-1 text-footnote text-label-2">{t("Das hat nicht geklappt")}</p>}
      {view === "empty" && <p className="px-1 text-footnote text-label-2">{t("Keine gekoppelten Geräte")}</p>}
      {view === "list" &&
        partRows.map((d) => {
          const Icon = STATUS_ICON[btIcon(d.categories)];
          const line = btLine(d);
          return (
            <button
              key={d.id}
              onClick={() => away(() => taskbar.settings("bluetooth"))}
              className="flex w-full items-center gap-2.5 rounded-[10px] px-2 hover:bg-fill-1 material:rounded-full"
              style={{ height: PAGE_ROW }}
            >
              <Icon size={16} weight="regular" className={`shrink-0 ${d.connected ? "text-label" : "text-label-3"}`} />
              <span className="flex min-w-0 flex-1 flex-col items-start">
                <span className="w-full truncate text-start text-footnote font-medium text-label">{d.name}</span>
                {line && <span className="w-full truncate text-start text-caption text-label-3">{t(...line)}</span>}
              </span>
            </button>
          );
        })}
    </QuickPageFrame>
  );
}
