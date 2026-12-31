import { translate, type I18nKey } from "@luna/i18n";
import type {
  AppSettings,
  DisplayBridge,
  DisplayScope,
  DisplaySnapshot,
  FeedbackSubmission,
  HotkeyAction,
  HotkeyTestResult,
  Locale,
  PresetKey,
  ScenePreset,
  UpdateSnapshot,
} from "@luna/ui";
import type { ThemeMode } from "@luna/tokens";

const STORAGE_KEY = "luna-dimmer-web-state";
const LEGACY_KEY = "luna-dimmer-v1-config";
const RELEASE_API =
  "https://api.github.com/repos/Fugui-Dai/LunaDimmer/releases/latest";
const RELEASE_PAGE =
  "https://github.com/Fugui-Dai/LunaDimmer/releases/latest";
const FEEDBACK_ENDPOINT =
  "https://lunadimmer-feedback.daifg1015.workers.dev/api/feedback";
const CURRENT_VERSION = "1.0.0";

const PRESET_ICON: Record<PresetKey, string> = {
  work: "☀️",
  night: "🌙",
  sleep: "🛌",
  noon: "☕",
  custom_1: "🎨",
  custom_2: "🌟",
};

const PRESET_NAME_KEY: Record<PresetKey, I18nKey> = {
  work: "preset_name_work",
  night: "preset_name_night",
  sleep: "preset_name_sleep",
  noon: "preset_name_noon",
  custom_1: "preset_name_custom_1",
  custom_2: "preset_name_custom_2",
};

const PRESET_DEFAULTS: Record<
  PresetKey,
  { brightness: number; warmth: number; boost2x: boolean }
> = {
  work: { brightness: 90, warmth: 0, boost2x: false },
  night: { brightness: 30, warmth: 45, boost2x: false },
  sleep: { brightness: 5, warmth: 70, boost2x: true },
  noon: { brightness: 65, warmth: 25, boost2x: false },
  custom_1: { brightness: 50, warmth: 35, boost2x: false },
  custom_2: { brightness: 20, warmth: 55, boost2x: false },
};

const PRESET_KEYS = Object.keys(PRESET_DEFAULTS) as PresetKey[];

function isMainExecutableAsset(name: string): boolean {
  const normalized = name.trim().toLowerCase();
  return (
    normalized === "lunadimmer.exe" ||
    (normalized.startsWith("lunadimmer") &&
      normalized.endsWith(".exe") &&
      !normalized.includes("setup") &&
      !normalized.includes("installer"))
  );
}

const HOTKEY_ACTIONS: HotkeyAction[] = [
  "brightness_up",
  "brightness_down",
  "toggle_sleep",
  "toggle_stealth",
  "toggle_panel",
  "open_settings",
  "toggle_spotlight",
  "panic_restore",
];

const DEFAULT_HOTKEYS: Record<HotkeyAction, string> = {
  brightness_up: "Ctrl+Alt+Up",
  brightness_down: "Ctrl+Alt+Down",
  toggle_sleep: "Ctrl+Alt+S",
  toggle_stealth: "Ctrl+Alt+B",
  toggle_panel: "Ctrl+Alt+L",
  open_settings: "Ctrl+Alt+P",
  toggle_spotlight: "Ctrl+Alt+F",
  panic_restore: "Ctrl+Alt+Backspace",
};

function tr(locale: Locale, key: I18nKey): string {
  return translate(locale, key);
}

function clamp(value: number, minimum: number, maximum: number): number {
  return Math.min(maximum, Math.max(minimum, Math.round(value)));
}

function defaultSettings(locale: Locale): AppSettings {
  return {
    theme: "dark",
    language: locale,
    autostart: false,
    rememberWindowPosition: true,
    autoUpdate: true,
    smoothWake: true,
    fullscreenGuard: true,
    circadianEnabled: false,
    circadianMode: "both",
    circadianWakeHour: 7.5,
    circadianSleepHour: 23,
    eyecareEnabled: false,
    eyecareIntervalMinutes: 20,
    appExclusionEnabled: false,
    excludedApps: ["photoshop.exe", "lightroom.exe", "premiere.exe"],
  };
}

function defaultPresets(locale: Locale): ScenePreset[] {
  return PRESET_KEYS.map((key) => ({
    key,
    name: tr(locale, PRESET_NAME_KEY[key]),
    icon: PRESET_ICON[key],
    ...PRESET_DEFAULTS[key],
  }));
}

function createInitialSnapshot(locale: Locale): DisplaySnapshot {
  return {
    brightness: 100,
    warmth: 0,
    enhanced2x: false,
    theme: "dark",
    locale,
    displayScope: "sync",
    secondaryDisplayIndex: 1,
    displayCount: 2,
    stealthActive: false,
    spotlightEnabled: false,
    hardwareAvailable: true,
    hardwareChannel: "hardware",
    hdrActive: false,
    fullscreenExempt: false,
    sessionRecovered: false,
    previewingPreset: null,
    settings: defaultSettings(locale),
    presets: defaultPresets(locale),
    hotkeys: { ...DEFAULT_HOTKEYS },
    update: {
      status: "idle",
      currentVersion: CURRENT_VERSION,
    },
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isLocale(value: unknown): value is Locale {
  return value === "zh-CN" || value === "en-US";
}

function isTheme(value: unknown): value is ThemeMode {
  return value === "dark" || value === "light" || value === "liquid_glass";
}

function isPresetKey(value: unknown): value is PresetKey {
  return (
    typeof value === "string" &&
    (PRESET_KEYS as string[]).includes(value)
  );
}

function isPersistedSnapshot(value: unknown): value is DisplaySnapshot {
  if (!isRecord(value) || !isRecord(value.settings)) {
    return false;
  }
  return (
    typeof value.brightness === "number" &&
    typeof value.warmth === "number" &&
    typeof value.enhanced2x === "boolean" &&
    isTheme(value.theme) &&
    isLocale(value.locale) &&
    isLocale(value.settings.language) &&
    isRecord(value.hotkeys) &&
    Array.isArray(value.presets) &&
    value.presets.every(
      (preset) =>
        isRecord(preset) &&
        isPresetKey(preset.key) &&
        typeof preset.name === "string" &&
        typeof preset.icon === "string" &&
        typeof preset.brightness === "number" &&
        typeof preset.warmth === "number" &&
        typeof preset.boost2x === "boolean",
    )
  );
}

function compareVersions(remote: string, current: string): number {
  const left = remote
    .trim()
    .replace(/^[vV]/, "")
    .split(/[^0-9]+/)
    .filter(Boolean)
    .map((part) => Number.parseInt(part, 10));
  const right = current
    .trim()
    .replace(/^[vV]/, "")
    .split(/[^0-9]+/)
    .filter(Boolean)
    .map((part) => Number.parseInt(part, 10));
  const length = Math.max(left.length, right.length, 3);
  for (let index = 0; index < length; index += 1) {
    const difference = (left[index] ?? 0) - (right[index] ?? 0);
    if (difference !== 0) {
      return difference;
    }
  }
  return 0;
}

export class WebSimulatorBridge implements DisplayBridge {
  private snapshot: DisplaySnapshot;
  private readonly listeners = new Set<(snapshot: DisplaySnapshot) => void>();
  private previewBefore: DisplaySnapshot | null = null;

  constructor() {
    const preferredLocale: Locale =
      typeof navigator !== "undefined" &&
      navigator.language.toLowerCase().startsWith("en")
        ? "en-US"
        : "zh-CN";
    this.snapshot =
      this.loadPersisted(preferredLocale) ?? createInitialSnapshot(preferredLocale);
    document.documentElement.dataset.theme = this.snapshot.theme;
  }

  getSnapshot = (): DisplaySnapshot => this.snapshot;

  subscribe = (
    listener: (snapshot: DisplaySnapshot) => void,
  ): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  async setBrightness(value: number): Promise<void> {
    this.update({ brightness: clamp(value, 1, 100) });
  }

  async setWarmth(value: number): Promise<void> {
    this.update({ warmth: clamp(value, 0, 100) });
  }

  async setEnhanced2x(enabled: boolean): Promise<void> {
    this.update({ enhanced2x: enabled });
  }

  async setDisplayScope(
    scope: DisplayScope,
    secondaryIndex?: number,
  ): Promise<void> {
    if (scope === "secondary" && this.snapshot.displayCount < 2) {
      throw new Error(tr(this.snapshot.locale, "check_failed"));
    }
    const secondaryDisplayIndex =
      secondaryIndex !== undefined && secondaryIndex > 0
        ? Math.min(this.snapshot.displayCount - 1, secondaryIndex)
        : this.snapshot.secondaryDisplayIndex;
    this.update({ displayScope: scope, secondaryDisplayIndex });
  }

  async resetToSystemDefault(): Promise<void> {
    this.cancelPreviewWithoutRender();
    this.update({
      brightness: 100,
      warmth: 0,
      enhanced2x: false,
      stealthActive: false,
      spotlightEnabled: false,
      previewingPreset: null,
    });
  }

  async setTheme(theme: ThemeMode): Promise<void> {
    this.update({
      theme,
      settings: { ...this.snapshot.settings, theme },
    });
  }

  async setLocale(locale: Locale): Promise<void> {
    const presets = this.snapshot.presets.map((preset) => ({
      ...preset,
      name: tr(locale, PRESET_NAME_KEY[preset.key]),
    }));
    this.update({
      locale,
      presets,
      settings: { ...this.snapshot.settings, language: locale },
    });
  }

  async setStealth(enabled: boolean): Promise<void> {
    this.update({
      stealthActive: enabled,
      spotlightEnabled: enabled ? this.snapshot.spotlightEnabled : false,
    });
  }

  async setSpotlight(enabled: boolean): Promise<void> {
    this.update({ spotlightEnabled: enabled });
  }

  async saveSettings(patch: Partial<AppSettings>): Promise<void> {
    const settings = { ...this.snapshot.settings, ...patch };
    const update: Partial<DisplaySnapshot> = { settings };
    if (patch.theme) {
      update.theme = patch.theme;
    }
    if (patch.language) {
      update.locale = patch.language;
      update.presets = this.snapshot.presets.map((preset) => ({
        ...preset,
        name: tr(patch.language as Locale, PRESET_NAME_KEY[preset.key]),
      }));
    }
    this.update(update);
  }

  async applyPreset(key: PresetKey): Promise<void> {
    const preset = this.findPreset(key);
    this.cancelPreviewWithoutRender();
    this.update({
      brightness: preset.brightness,
      warmth: preset.warmth,
      enhanced2x: preset.boost2x,
      previewingPreset: null,
    });
  }

  async previewPreset(key: PresetKey, draft: ScenePreset): Promise<void> {
    if (this.previewBefore === null) {
      this.previewBefore = { ...this.snapshot };
    }
    this.render({
      ...this.snapshot,
      brightness: clamp(draft.brightness, 1, 100),
      warmth: clamp(draft.warmth, 0, 100),
      enhanced2x: draft.boost2x,
      previewingPreset: key,
    });
  }

  async cancelPresetPreview(): Promise<void> {
    const previous = this.previewBefore;
    this.previewBefore = null;
    if (previous) {
      this.render({ ...previous, previewingPreset: null });
    } else {
      this.update({ previewingPreset: null }, false);
    }
  }

  async savePreset(preset: ScenePreset, apply: boolean): Promise<void> {
    const presets = this.snapshot.presets.map((item) =>
      item.key === preset.key
        ? {
            ...preset,
            brightness: clamp(preset.brightness, 1, 100),
            warmth: clamp(preset.warmth, 0, 100),
          }
        : item,
    );
    this.previewBefore = null;
    this.update({
      presets,
      previewingPreset: null,
      ...(apply
        ? {
            brightness: clamp(preset.brightness, 1, 100),
            warmth: clamp(preset.warmth, 0, 100),
            enhanced2x: preset.boost2x,
          }
        : {}),
    });
  }

  async resetPreset(key: PresetKey): Promise<ScenePreset> {
    const preset: ScenePreset = {
      key,
      name: tr(this.snapshot.locale, PRESET_NAME_KEY[key]),
      icon: PRESET_ICON[key],
      ...PRESET_DEFAULTS[key],
    };
    this.update({
      presets: this.snapshot.presets.map((item) =>
        item.key === key ? preset : item,
      ),
    });
    return preset;
  }

  captureCurrent(brightness: number, warmth: number): void {
    const key = this.snapshot.previewingPreset ?? "custom_1";
    this.update({
      presets: this.snapshot.presets.map((preset) =>
        preset.key === key
          ? {
              ...preset,
              brightness: clamp(brightness, 1, 100),
              warmth: clamp(warmth, 0, 100),
            }
          : preset,
      ),
    });
  }

  async importLegacyConfig(): Promise<boolean> {
    const raw = this.readStorage(LEGACY_KEY);
    if (!raw) {
      return false;
    }
    try {
      const parsed: unknown = JSON.parse(raw);
      if (!isRecord(parsed)) {
        return false;
      }
      const theme = isTheme(parsed.theme) ? parsed.theme : this.snapshot.theme;
      const language = isLocale(parsed.language)
        ? parsed.language
        : this.snapshot.locale;
      const settings: AppSettings = {
        ...this.snapshot.settings,
        theme,
        language,
        autostart:
          typeof parsed.autostart === "boolean"
            ? parsed.autostart
            : this.snapshot.settings.autostart,
        smoothWake:
          typeof parsed.smooth_wake === "boolean"
            ? parsed.smooth_wake
            : this.snapshot.settings.smoothWake,
        fullscreenGuard:
          typeof parsed.fullscreen_guard === "boolean"
            ? parsed.fullscreen_guard
            : this.snapshot.settings.fullscreenGuard,
        circadianEnabled:
          typeof parsed.circadian_enabled === "boolean"
            ? parsed.circadian_enabled
            : this.snapshot.settings.circadianEnabled,
        eyecareEnabled:
          typeof parsed.eyecare_enabled === "boolean"
            ? parsed.eyecare_enabled
            : this.snapshot.settings.eyecareEnabled,
        appExclusionEnabled:
          typeof parsed.app_exclusion_enabled === "boolean"
            ? parsed.app_exclusion_enabled
            : this.snapshot.settings.appExclusionEnabled,
      };
      this.update({
        theme,
        locale: language,
        brightness:
          typeof parsed.brightness === "number"
            ? clamp(parsed.brightness, 1, 100)
            : this.snapshot.brightness,
        warmth:
          typeof parsed.warmth === "number"
            ? clamp(parsed.warmth, 0, 100)
            : this.snapshot.warmth,
        enhanced2x:
          typeof parsed.enhanced_2x === "boolean"
            ? parsed.enhanced_2x
            : this.snapshot.enhanced2x,
        settings,
      });
      return true;
    } catch (error: unknown) {
      console.warn("Legacy config import failed", error);
      return false;
    }
  }

  async resetFactoryDefaults(): Promise<void> {
    this.previewBefore = null;
    const next = createInitialSnapshot(this.snapshot.locale);
    next.update = { ...this.snapshot.update };
    this.render(next);
    this.persist(next);
  }

  async setHotkey(action: HotkeyAction, accelerator: string): Promise<boolean> {
    const normalized = accelerator.trim();
    if (!normalized) {
      return false;
    }
    const duplicate = HOTKEY_ACTIONS.some(
      (candidate) =>
        candidate !== action &&
        this.snapshot.hotkeys[candidate].toLowerCase() ===
          normalized.toLowerCase(),
    );
    if (duplicate) {
      return false;
    }
    this.update({
      hotkeys: { ...this.snapshot.hotkeys, [action]: normalized },
    });
    return true;
  }

  async testHotkey(
    accelerator: string,
    currentAccelerator?: string,
  ): Promise<HotkeyTestResult> {
    const normalized = accelerator.trim();
    const duplicate = HOTKEY_ACTIONS.some(
      (action) =>
        this.snapshot.hotkeys[action].toLowerCase() ===
          normalized.toLowerCase() &&
        this.snapshot.hotkeys[action].toLowerCase() !==
          (currentAccelerator ?? "").toLowerCase(),
    );
    if (normalized.length < 2 || duplicate) {
      return {
        available: false,
        message: tr(this.snapshot.locale, "hotkey_register_failed"),
      };
    }
    return { available: true };
  }

  async resetHotkeys(): Promise<void> {
    this.update({ hotkeys: { ...DEFAULT_HOTKEYS } });
  }

  async checkForUpdate(): Promise<UpdateSnapshot> {
    const checking: UpdateSnapshot = {
      status: "checking",
      currentVersion: CURRENT_VERSION,
    };
    this.patchUpdate(checking);
    try {
      const response = await fetch(RELEASE_API, {
        headers: { Accept: "application/vnd.github+json" },
        cache: "no-store",
      });
      if (!response.ok) {
        throw new Error(`GitHub Releases HTTP ${response.status}`);
      }
      const payload: unknown = await response.json();
      if (!isRecord(payload) || typeof payload.tag_name !== "string") {
        throw new Error("Invalid GitHub Releases payload");
      }
      const latestVersion = payload.tag_name.replace(/^[vV]/, "");
      if (compareVersions(latestVersion, CURRENT_VERSION) <= 0) {
        const latest: UpdateSnapshot = {
          status: "latest",
          currentVersion: CURRENT_VERSION,
          latestVersion: CURRENT_VERSION,
        };
        this.patchUpdate(latest);
        return latest;
      }
      let downloadUrl =
        typeof payload.html_url === "string"
          ? payload.html_url
          : RELEASE_PAGE;
      if (Array.isArray(payload.assets)) {
        const asset = payload.assets.find(
          (item): item is Record<string, unknown> =>
            isRecord(item) &&
            typeof item.name === "string" &&
            isMainExecutableAsset(item.name) &&
            typeof item.browser_download_url === "string",
        );
        if (asset && typeof asset.browser_download_url === "string") {
          downloadUrl = asset.browser_download_url;
        }
      }
      const available: UpdateSnapshot = {
        status: "available",
        currentVersion: CURRENT_VERSION,
        latestVersion,
        releaseNotes:
          typeof payload.body === "string" && payload.body.trim()
            ? payload.body
            : undefined,
        downloadUrl,
      };
      this.patchUpdate(available);
      return available;
    } catch (error: unknown) {
      const message =
        error instanceof Error
          ? error.message
          : tr(this.snapshot.locale, "update_failed");
      this.patchUpdate({
        status: "error",
        currentVersion: CURRENT_VERSION,
        error: message,
      });
      throw new Error(tr(this.snapshot.locale, "update_failed"));
    }
  }

  async downloadUpdate(): Promise<void> {
    if (this.snapshot.update.status !== "available") {
      throw new Error(tr(this.snapshot.locale, "dl_failed"));
    }
    await this.openUpdateDownload(this.snapshot.update.downloadUrl);
  }

  async cancelUpdate(): Promise<void> {
    this.patchUpdate({
      status:
        this.snapshot.update.latestVersion &&
        compareVersions(this.snapshot.update.latestVersion, CURRENT_VERSION) > 0
          ? "available"
          : "idle",
      currentVersion: CURRENT_VERSION,
      latestVersion: this.snapshot.update.latestVersion,
      releaseNotes: this.snapshot.update.releaseNotes,
      downloadUrl: this.snapshot.update.downloadUrl,
    });
  }

  async applyUpdateAndRestart(): Promise<void> {
    await this.openUpdateDownload(this.snapshot.update.downloadUrl);
  }

  async openUpdateDownload(url?: string): Promise<void> {
    const target =
      url ??
      this.snapshot.update.downloadUrl ??
      RELEASE_PAGE;
    this.openTrustedUrl(target);
  }

  async openExternal(url: string): Promise<void> {
    this.openTrustedUrl(url);
  }

  async copyText(text: string, _sensitive = false): Promise<void> {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return;
    }
    const textarea = document.createElement("textarea");
    textarea.value = text;
    textarea.style.position = "fixed";
    textarea.style.opacity = "0";
    document.body.appendChild(textarea);
    textarea.select();
    const copied = document.execCommand("copy");
    textarea.remove();
    if (!copied) {
      throw new Error(tr(this.snapshot.locale, "check_failed"));
    }
  }

  async copyDiagnostics(): Promise<string> {
    const report = this.buildDiagnostics();
    await this.copyText(report, false);
    return report;
  }

  async submitFeedback(payload: FeedbackSubmission): Promise<void> {
    const response = await fetch(FEEDBACK_ENDPOINT, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    if (!response.ok) {
      throw new Error(`Feedback HTTP ${response.status}`);
    }
  }

  async archiveFeedback(text: string, priorError: string): Promise<void> {
    const key = "luna-dimmer-feedback-archive";
    const raw = this.readStorage(key);
    let entries: unknown[] = [];
    if (raw) {
      try {
        const parsed: unknown = JSON.parse(raw);
        if (Array.isArray(parsed)) {
          entries = parsed;
        }
      } catch (error: unknown) {
        console.warn("Feedback archive was corrupt", error);
      }
    }
    entries.push({
      timestamp: new Date().toISOString(),
      text,
      priorError,
    });
    this.writeStorage(key, JSON.stringify(entries.slice(-20)));
    await this.copyText(text, false);
  }

  async minimizeWindow(): Promise<void> {
    this.dispatchWindowAction("minimize");
  }

  async closeWindow(): Promise<void> {
    this.dispatchWindowAction("close");
  }

  async toggleVisibility(): Promise<void> {
    this.dispatchWindowAction("toggle");
  }

  private update(
    patch: Partial<DisplaySnapshot>,
    persist = true,
  ): void {
    const next = { ...this.snapshot, ...patch };
    this.render(next);
    if (persist) {
      this.persist(next);
    }
  }

  private render(next: DisplaySnapshot): void {
    this.snapshot = next;
    document.documentElement.dataset.theme = next.theme;
    document.documentElement.lang = next.locale;
    for (const listener of this.listeners) {
      listener(next);
    }
  }

  private patchUpdate(update: UpdateSnapshot): void {
    this.update({ update }, false);
  }

  private persist(snapshot: DisplaySnapshot): void {
    this.writeStorage(STORAGE_KEY, JSON.stringify(snapshot));
  }

  private loadPersisted(fallbackLocale: Locale): DisplaySnapshot | null {
    const raw = this.readStorage(STORAGE_KEY);
    if (!raw) {
      return null;
    }
    try {
      const parsed: unknown = JSON.parse(raw);
      if (!isPersistedSnapshot(parsed)) {
        return null;
      }
      return {
        ...createInitialSnapshot(parsed.locale),
        ...parsed,
        settings: {
          ...defaultSettings(parsed.locale),
          ...parsed.settings,
        },
        hotkeys: {
          ...DEFAULT_HOTKEYS,
          ...parsed.hotkeys,
        },
        update: {
          status: "idle",
          currentVersion: CURRENT_VERSION,
        },
      };
    } catch (error: unknown) {
      console.warn("Persisted web state was invalid", error);
      return null;
    }
  }

  private readStorage(key: string): string | null {
    try {
      return window.localStorage.getItem(key);
    } catch (error: unknown) {
      console.warn("localStorage read unavailable", error);
      return null;
    }
  }

  private writeStorage(key: string, value: string): void {
    try {
      window.localStorage.setItem(key, value);
    } catch (error: unknown) {
      console.warn("localStorage write unavailable", error);
    }
  }

  private findPreset(key: PresetKey): ScenePreset {
    const preset = this.snapshot.presets.find((item) => item.key === key);
    if (!preset) {
      throw new Error(tr(this.snapshot.locale, "check_failed"));
    }
    return preset;
  }

  private cancelPreviewWithoutRender(): void {
    const previous = this.previewBefore;
    this.previewBefore = null;
    if (previous) {
      this.snapshot = {
        ...this.snapshot,
        brightness: previous.brightness,
        warmth: previous.warmth,
        enhanced2x: previous.enhanced2x,
      };
    }
  }

  private openTrustedUrl(value: string): void {
    const url = new URL(value);
    if (url.protocol !== "https:" && url.protocol !== "http:") {
      throw new Error(tr(this.snapshot.locale, "check_failed"));
    }
    window.open(url.toString(), "_blank", "noopener,noreferrer");
  }

  private buildDiagnostics(): string {
    return [
      `### Luna Dimmer Web Simulator Diagnostics (V${CURRENT_VERSION})`,
      `- Locale: ${this.snapshot.locale}`,
      `- Theme: ${this.snapshot.theme}`,
      `- Displays: ${this.snapshot.displayCount}`,
      `- Channel: ${this.snapshot.hardwareChannel}`,
      `- Brightness: ${this.snapshot.brightness}%`,
      `- Warmth: ${this.snapshot.warmth}%`,
      `- Enhanced 2x: ${this.snapshot.enhanced2x}`,
      `- Circadian: ${this.snapshot.settings.circadianEnabled}`,
      `- Eye care: ${this.snapshot.settings.eyecareEnabled}`,
    ].join("\n");
  }

  private dispatchWindowAction(action: "minimize" | "close" | "toggle"): void {
    window.dispatchEvent(
      new CustomEvent("luna-web-window-action", { detail: action }),
    );
  }
}
