import { createContext, useContext } from "react";
import { settings } from "../../settings/store";
import type { Hue } from "./themes";

export type { Hue };

/**
 * Icon colours for "Coloured icons" (Settings, Themes): the tool bar, the settings pages, the weather and the Hardware tool.
 * Each hue is a CSS variable the active theme sets (HUE_PALETTE in themes.ts), held to 3:1 on its backgrounds.
 */

export const hueVar = (hue: Hue) => `var(--hue-${hue})`;

/** Whether what is inside belongs to the taskbar, which can have coloured icons of its own: the bar with its panels, and its previews in the settings. */
export const OnBar = createContext(false);

export function useIconColors(): boolean {
  const { themes, taskbar } = settings.use();
  return (useContext(OnBar) ? taskbar.iconColors : null) ?? themes.iconColors;
}

/** The icon's colour while coloured icons are on, else undefined (the icon keeps its text colour). */
export function useHue(hue: Hue | undefined): string | undefined {
  const on = useIconColors();
  return on && hue ? hueVar(hue) : undefined;
}
