export type ThemeMode = "dark" | "light" | "liquid_glass";

export const THEME_MODES: readonly ThemeMode[] = [
  "dark",
  "light",
  "liquid_glass",
];

export const UI_FONT_FAMILY =
  '"Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", -apple-system, sans-serif';

export const DESIGN_DIMENSIONS = {
  mainPanel: { width: 446, height: 576, radius: 24 },
  settingsDialog: { width: 705, height: 590 },
  sliderHeight: 44,
  chipHeight: 24,
  presetPillHeight: 38,
  spotlightRadius: 100,
  wakeDurationMs: 1500,
  stealthFadeMs: 800,
  hardwareApplyDelayMs: 160,
  displayChangeDebounceMs: 2500,
} as const;
