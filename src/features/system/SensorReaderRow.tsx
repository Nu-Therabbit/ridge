import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { sensorReader, type SensorReader } from "../../platform/services";
import { Button, Row, Switch } from "../../ui/controls";
import { readerHint, type ReaderStep } from "./sensorReader";

/** Ridge's own reader for the CPU's temperature and the fans. Windows asks for administrator rights at each change of the switch. */
export function SensorReaderRow() {
  const [reader, setReader] = useState<SensorReader | null>(null);
  const [step, setStep] = useState<ReaderStep>("idle");
  // Asked again while the page shows: its first readings, or what keeps them away, come some seconds after the switch.
  useEffect(() => {
    let gone = false;
    const ask = () => void sensorReader.status().then((r) => !gone && setReader(r), () => {});
    ask();
    const timer = setInterval(ask, 4000);
    return () => {
      gone = true;
      clearInterval(timer);
    };
  }, []);
  if (!reader?.available) return null;

  const set = (on: boolean) => {
    setStep("busy");
    void sensorReader
      .set(on)
      .catch(() => "failed" as const)
      .then(async (result) => {
        setReader(await sensorReader.status().catch(() => reader));
        setStep(result === "ok" ? "idle" : result);
      });
  };
  const label = t("CPU-Temperatur und Lüfter lesen");
  return (
    <Row icon="thermometer" label={label} hint={t(readerHint(reader, step))}>
      <div className="flex items-center gap-2">
        {!reader.driver && <Button onClick={sensorReader.driverPage}>{t("PawnIO holen")}</Button>}
        {reader.outdated && (
          <Button disabled={step === "busy"} onClick={() => set(true)}>
            {t("Aktualisieren")}
          </Button>
        )}
        {(reader.on || (reader.driver && reader.administrator)) && <Switch label={label} checked={reader.on} onChange={(on) => step !== "busy" && set(on)} />}
      </div>
    </Row>
  );
}
