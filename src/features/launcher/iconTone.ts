/** Share of an icon's visible pixels that must be near black before it is lost on a dark surface: below it, its lighter parts still draw its shape. */
const DARK_SHARE = 0.9;

/**
 * Whether an icon's pixels (`rgba`, 4 bytes each, as ImageData holds them) are near black almost throughout, as the icons Store apps
 * bring for a light taskbar: Windows hands those out in its light mode, whatever the colour of the bar they are drawn on.
 */
export function nearBlack(rgba: ArrayLike<number>): boolean {
  let seen = 0, dark = 0;
  for (let i = 0; i < rgba.length; i += 4) {
    // Shadows and antialiased edges do not carry the shape.
    if (rgba[i + 3] < 128) continue;
    seen++;
    if (Math.max(rgba[i], rgba[i + 1], rgba[i + 2]) < 80) dark++;
  }
  return seen > 0 && dark / seen >= DARK_SHARE;
}

/** A picture's pixels at its own size, or null when it cannot be read. */
export async function pixels(url: string): Promise<Uint8ClampedArray | null> {
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    const canvas = new OffscreenCanvas(img.naturalWidth, img.naturalHeight);
    const ctx = canvas.getContext("2d");
    if (!ctx) return null;
    ctx.drawImage(img, 0, 0);
    return ctx.getImageData(0, 0, canvas.width, canvas.height).data;
  } catch {
    return null;
  }
}

/** The answers so far by picture, the newest last; bounded, as a tray icon can change its picture for as long as Ridge runs. */
const known = new Map<string, boolean>();
const KNOWN_MAX = 200;

export const knownNearBlack = (url: string): boolean | undefined => known.get(url);

export async function readNearBlack(url: string): Promise<boolean> {
  const rgba = await pixels(url);
  // A picture that cannot be read is drawn as it is.
  const dark = rgba !== null && nearBlack(rgba);
  known.set(url, dark);
  if (known.size > KNOWN_MAX) known.delete(known.keys().next().value!);
  return dark;
}
