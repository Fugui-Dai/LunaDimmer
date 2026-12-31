import type { I18nKey } from "@luna/i18n";
import type { ThemeMode } from "@luna/tokens";

export type Locale = "zh-CN" | "en-US";
export type DisplayScope = "sync" | "primary" | "secondary";
export type CircadianMode = "both" | "warmth_only";
export type PresetKey =
  | "work"
  | "night"
  | "sleep"
  | "noon"
  | "custom_1"
  | "custom_2";
export type HotkeyAction =
  | "brightness_up"
  | "brightness_down"
  | "toggle_sleep"
  | "toggle_stealth"
  | "toggle_panel"
  | "open_settings"
  | "toggle_spotlight"
  | "panic_restore";

export const PRESET_KEYS: readonly PresetKey[] = [
  "work",
  "night",
  "sleep",
  "noon",
  "custom_1",
  "custom_2",
];

export const HOTKEY_ACTIONS: readonly HotkeyAction[] = [
  "brightness_up",
  "brightness_down",
  "toggle_sleep",
  "toggle_stealth",
  "toggle_spotlight",
  "toggle_panel",
  "open_settings",
  "panic_restore",
];

export const HOTKEY_LABEL_KEYS: Record<
  HotkeyAction,
  readonly [I18nKey, I18nKey]
> = {
  brightness_up: ["hk_up", "hk_up_sub"],
  brightness_down: ["hk_down", "hk_down_sub"],
  toggle_sleep: ["hk_sleep", "hk_sleep_sub"],
  toggle_stealth: ["hk_stealth", "hk_stealth_sub"],
  toggle_panel: ["hk_panel", "hk_panel_sub"],
  open_settings: ["hk_settings", "hk_settings_sub"],
  toggle_spotlight: ["hk_spotlight", "hk_spotlight_sub"],
  panic_restore: ["hk_emergency", "hk_emergency_sub"],
};

export interface ScenePreset {
  key: PresetKey;
  name: string;
  icon: string;
  brightness: number;
  warmth: number;
  boost2x: boolean;
}

export interface AppSettings {
  theme: ThemeMode;
  language: Locale;
  autostart: boolean;
  rememberWindowPosition: boolean;
  autoUpdate: boolean;
  smoothWake: boolean;
  fullscreenGuard: boolean;
  circadianEnabled: boolean;
  circadianMode: CircadianMode;
  circadianWakeHour: number;
  circadianSleepHour: number;
  eyecareEnabled: boolean;
  eyecareIntervalMinutes: number;
  appExclusionEnabled: boolean;
  excludedApps: string[];
}

export type UpdateStatus =
  | "idle"
  | "checking"
  | "available"
  | "latest"
  | "downloading"
  | "ready"
  | "error";

export interface UpdateSnapshot {
  status: UpdateStatus;
  currentVersion: string;
  latestVersion?: string;
  releaseNotes?: string;
  releaseDate?: string;
  fileSize?: string;
  isCritical?: boolean;
  downloadUrl?: string;
  progress?: number;
  downloadedBytes?: number;
  totalBytes?: number;
  bytesPerSec?: number;
  error?: string;
}

export interface DisplaySnapshot {
  brightness: number;
  warmth: number;
  enhanced2x: boolean;
  theme: ThemeMode;
  locale: Locale;
  displayScope: DisplayScope;
  secondaryDisplayIndex: number;
  displayCount: number;
  stealthActive: boolean;
  spotlightEnabled: boolean;
  hardwareAvailable: boolean;
  hardwareChannel: "hardware" | "software";
  hdrActive: boolean;
  fullscreenExempt: boolean;
  sessionRecovered: boolean;
  previewingPreset: PresetKey | null;
  settings: AppSettings;
  presets: ScenePreset[];
  hotkeys: Record<HotkeyAction, string>;
  update: UpdateSnapshot;
}

export interface HotkeyTestResult {
  available: boolean;
  code?: number;
  message?: string;
}

export interface FeedbackProofOfWork {
  challenge: string;
  nonce: string;
  difficulty: number;
}

export interface FeedbackDiagnostics {
  version: string;
  osName: string;
  screenCount: number;
  hardwareChannel: "hardware" | "software";
  timestamp: string;
}

export interface FeedbackSubmission {
  type: string;
  description: string;
  contact: string;
  diagnostics: FeedbackDiagnostics | null;
  pow: FeedbackProofOfWork;
}

export interface DisplayBridge {
  getSnapshot(): DisplaySnapshot;
  subscribe(listener: (snapshot: DisplaySnapshot) => void): () => void;
  setBrightness(value: number, source?: "manual" | "system"): Promise<void>;
  setWarmth(value: number, source?: "manual" | "system"): Promise<void>;
  setEnhanced2x(enabled: boolean): Promise<void>;
  setDisplayScope(
    scope: DisplayScope,
    secondaryIndex?: number,
  ): Promise<void>;
  resetToSystemDefault(): Promise<void>;
  setTheme(theme: ThemeMode): Promise<void>;
  setLocale(locale: Locale): Promise<void>;
  setStealth(enabled: boolean): Promise<void>;
  setSpotlight(enabled: boolean): Promise<void>;
  saveSettings(patch: Partial<AppSettings>): Promise<void>;
  applyPreset(key: PresetKey): Promise<void>;
  previewPreset(key: PresetKey, draft: ScenePreset): Promise<void>;
  cancelPresetPreview(): Promise<void>;
  savePreset(preset: ScenePreset, apply: boolean): Promise<void>;
  resetPreset(key: PresetKey): Promise<ScenePreset>;
  captureCurrent(brightness: number, warmth: number): void;
  importLegacyConfig(): Promise<boolean>;
  resetFactoryDefaults(): Promise<void>;
  setHotkey(action: HotkeyAction, accelerator: string): Promise<boolean>;
  testHotkey(
    accelerator: string,
    currentAccelerator?: string,
  ): Promise<HotkeyTestResult>;
  resetHotkeys(): Promise<void>;
  checkForUpdate(): Promise<UpdateSnapshot>;
  downloadUpdate(): Promise<void>;
  cancelUpdate(): Promise<void>;
  applyUpdateAndRestart(): Promise<void>;
  openUpdateDownload(url?: string): Promise<void>;
  openExternal(url: string): Promise<void>;
  copyText(text: string, sensitive?: boolean): Promise<void>;
  copyDiagnostics(): Promise<string>;
  submitFeedback(payload: FeedbackSubmission): Promise<void>;
  archiveFeedback(text: string, priorError: string): Promise<void>;
  minimizeWindow(): Promise<void>;
  closeWindow(): Promise<void>;
  toggleVisibility(): Promise<void>;
}

export interface DisplayBridgeProps {
  bridge: DisplayBridge;
}
