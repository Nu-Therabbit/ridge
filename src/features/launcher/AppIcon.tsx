import { createContext, useContext, useEffect, useState } from "react";
import { SquaresFour } from "../../ui/iconset";
import { knownNearBlack, readNearBlack } from "./iconTone";

/** Whether the icons inside lie on a dark surface: a near black one then gets a light plate. The bar sets it (TaskbarWindow). */
export const DarkSurface = createContext(false);

/** An app's icon (a PNG data URL), or a plain tile while it has none. A module of its own, so the bar can draw it without the Launcher. */
export function AppIcon({ src, size }: { src: string | null | undefined; size: number }) {
  const plate = usePlate(src);
  if (src && plate)
    return (
      <span className="flex shrink-0 items-center justify-center" style={{ width: size, height: size, borderRadius: size * 0.24, background: "rgb(255 255 255 / 0.92)" }}>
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

/** Whether this icon would be lost on the dark surface it lies on; false until its picture has been read. */
function usePlate(src: string | null | undefined): boolean {
  const dark = useContext(DarkSurface);
  // Drawn again once the picture has been read; the answer itself is kept by picture, so an icon drawn anew has it at once.
  const [, setRead] = useState<string | null>(null);
  useEffect(() => {
    if (!dark || !src || knownNearBlack(src) !== undefined) return;
    let gone = false;
    void readNearBlack(src).then(() => !gone && setRead(src));
    return () => {
      gone = true;
    };
  }, [dark, src]);
  return dark && !!src && knownNearBlack(src) === true;
}
