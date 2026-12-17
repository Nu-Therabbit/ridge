export const POWER_ACTIONS = ["lock", "displayOff", "sleep", "hibernate", "restart", "shutdown"] as const;
export type OverviewPowerAction = (typeof POWER_ACTIONS)[number];
export type OverviewPowerButton = { id: OverviewPowerAction; visible: boolean };

// Display off is opt-in; keep the existing actions on when no preference was saved.
const defaultVisibility = (id: OverviewPowerAction) => id !== "displayOff";

export function normalizeOverviewPowerButtons(saved: unknown): OverviewPowerButton[] {
  const buttons = new Map<OverviewPowerAction, OverviewPowerButton>();
  if (Array.isArray(saved)) {
    for (const entry of saved) {
      if (!entry || !POWER_ACTIONS.includes(entry.id) || buttons.has(entry.id)) continue;
      buttons.set(entry.id, { id: entry.id, visible: typeof entry.visible === "boolean" ? entry.visible : defaultVisibility(entry.id) });
    }
  }
  // Keep saved order and visibility, and add any actions introduced since the settings were saved.
  for (const id of POWER_ACTIONS) {
    if (!buttons.has(id)) buttons.set(id, { id, visible: defaultVisibility(id) });
  }
  return [...buttons.values()];
}

export function supportsOverviewPowerButton(id: OverviewPowerAction, hibernateAvailable: boolean): boolean {
  return id !== "hibernate" || hibernateAvailable;
}

export function visibleOverviewPowerButtons(buttons: OverviewPowerButton[], hibernateAvailable: boolean): OverviewPowerButton[] {
  return buttons.filter(({ id, visible }) =>
    visible && supportsOverviewPowerButton(id, hibernateAvailable),
  );
}

export function reorderOverviewPowerButtons(
  buttons: OverviewPowerButton[], ids: OverviewPowerAction[], hibernateAvailable: boolean,
): OverviewPowerButton[] {
  const byId = new Map(buttons.map((button) => [button.id, button]));
  const ordered = ids.map((id) => byId.get(id)).values();
  // Keep unavailable actions in their saved slots so they return in place when available.
  return buttons.map((button) =>
    supportsOverviewPowerButton(button.id, hibernateAvailable) ? ordered.next().value ?? button : button,
  );
}
