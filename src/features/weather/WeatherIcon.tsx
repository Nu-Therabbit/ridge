import { type Icon } from "../../ui/iconset";
import { useHue, type Hue } from "../themes/hues";

/** A weather glyph, in its own colour while coloured icons are on (sun amber, rain blue …), else in `className`'s. */
export function WeatherIcon({ icon: I, hue, size, className, weight = "fill" }: { icon: Icon; hue: Hue; size: number; className: string; weight?: "fill" | "regular" }) {
  const color = useHue(hue);
  return <I size={size} weight={weight} className={color ? undefined : className} style={color ? { color } : undefined} />;
}
