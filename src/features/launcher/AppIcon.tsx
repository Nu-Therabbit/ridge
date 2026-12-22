import { createContext, useContext, useEffect, useState } from "react";
import { SquaresFour } from "../../ui/iconset";
import { knownNearBlack, readNearBlack } from "./iconTone";

/** Whether the icons inside lie on a dark surface: a near black one then gets a light plate. The bar and its panel set it (TaskbarWindow). */
export const DarkSurface = createContext(false);

/** An app's icon (a PNG data URL), or a plain tile while it has none. A module of its own, so the bar can draw it without the Launcher. */
export function AppIcon({ src, size }: { src: string | null | undefined; size: number }) {
  const plate = usePlate(src);
  if (src && plate)
    return (
      <span className="flex shrink-0 items-center justify-center forced-color-adjust-none" style={{ width: size, height: size, borderRadius: size * 0.24, background: "rgb(255 255 255 / 0.92)" }}>
        <img src={src} alt="" draggable={false} style={{ width: size * 0.76, height: size * 0.76 }} />
      </span>
    );
  if (src) return <img src={src} alt="" draggable={false} className="shrink-0" style={{ width: size, height: size }} />;
  return (
    <span className="flex shrink-0 items-center justify-center rounded-[8px] bg-fill-2 text-label-3" style={{ width: size, height: size }}>
      <SquaresFour size={size / 2} weight="bold" />
    </span>
  );
}

/** Whether this icon would be lost on the dark surface it lies on; false until its first picture has been read. */
function usePlate(src: string | null | undefined): boolean {
  const dark = useContext(DarkSurface);
  // The answer stays here, not only among the known ones: those are bounded, and an icon on screen must not lose its plate with them.
  const [read, setRead] = useState<{ src: string; black: boolean } | null>(null);
  useEffect(() => {
    if (!dark || !src || read?.src === src) return;
    let gone = false;
    const known = knownNearBlack(src);
    if (known !== undefined) setRead({ src, black: known });
    else void readNearBlack(src).then((black) => !gone && setRead({ src, black }));
    return () => {
      gone = true;
    };
  }, [dark, src]); // eslint-disable-line react-hooks/exhaustive-deps
  if (!dark || !src) return false;
  // A new picture keeps the old one's answer until it has been read, so a tray icon that changes does not jump in size each time.
  return read?.src === src ? read.black : (knownNearBlack(src) ?? read?.black ?? false);
}
