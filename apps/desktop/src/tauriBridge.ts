import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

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

type LevelKind = "brightness" | "warmth";

interface LevelWaiter {
  resolve: () => void;
  reject: (reason: unknown) => void;
}

interface PendingLevel {
  value: number;
  source: "manual" | "system";
  waiters: LevelWaiter[];
}

const EMPTY_HOTKEYS: Record<HotkeyAction, string> = {
  brightness_up: "",
  brightness_down: "",
  toggle_sleep: "",
  toggle_stealth: "",
  toggle_panel: "",
  open_settings: "",
  toggle_spotlight: "",
  panic_restore: "",
};

const DEFAULT_SETTINGS: AppSettings = {
  theme: "dark",
  language: "zh-CN",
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
  excludedApps: [],
};

const INITIAL_SNAPSHOT: DisplaySnapshot = {
  brightness: 100,
  warmth: 0,
  enhanced2x: false,
  theme: "dark",
  locale: "zh-CN",
  displayScope: "sync",
  secondaryDisplayIndex: 1,
  displayCount: 1,
  stealthActive: false,
  spotlightEnabled: false,
  hardwareAvailable: false,
  hardwareChannel: "software",
  hdrActive: false,
  fullscreenExempt: false,
  sessionRecovered: false,
  previewingPreset: null,
  settings: DEFAULT_SETTINGS,
  presets: [],
  hotkeys: EMPTY_HOTKEYS,
  update: {
    status: "idle",
    currentVersion: "1.0.0",
  },
};

function reportError(context: string, error: unknown): void {
  console.error(context, error);
}

function isDisplaySnapshot(value: unknown): value is DisplaySnapshot {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const candidate = value as Partial<DisplaySnapshot>;
  return (
    typeof candidate.brightness === "number" &&
    typeof candidate.warmth === "number" &&
    typeof candidate.theme === "string" &&
    typeof candidate.settings === "object" &&
    candidate.settings !== null &&
    typeof candidate.update === "object" &&
    candidate.update !== null
  );
}

export class TauriDisplayBridge implements DisplayBridge {
  private snapshot: DisplaySnapshot = INITIAL_SNAPSHOT;
  private readonly listeners = new Set<(snapshot: DisplaySnapshot) => void>();
  private readonly unlisteners: UnlistenFn[] = [];
  private pendingLevels = new Map<LevelKind, PendingLevel>();
  private levelTimer: number | null = null;
  private levelInFlight = false;
  private disposed = false;

  constructor() {
    void this.bootstrap();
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

  setBrightness = (
    value: number,
    source: "manual" | "system" = "manual",
  ): Promise<void> => this.queueLevel("brightness", value, source);

  setWarmth = (
    value: number,
    source: "manual" | "system" = "manual",
  ): Promise<void> => this.queueLevel("warmth", value, source);

  async setEnhanced2x(enabled: boolean): Promise<void> {
    await this.invokeSnapshot("set_enhanced_2x", { enabled });
  }

  async setDisplayScope(
    scope: DisplayScope,
    secondaryIndex?: number,
  ): Promise<void> {
    await this.invokeSnapshot("set_display_scope", {
      scope,
      secondary_index: secondaryIndex ?? null,
    });
  }

  async resetToSystemDefault(): Promise<void> {
    await this.invokeSnapshot("reset_to_system_default");
  }

  async setTheme(theme: ThemeMode): Promise<void> {
    this.patchLocal({
      theme,
      settings: { ...this.snapshot.settings, theme },
    });
    await this.invokeSnapshot("set_theme", { theme });
  }

  async setLocale(locale: Locale): Promise<void> {
    this.patchLocal({
      locale,
      settings: { ...this.snapshot.settings, language: locale },
    });
    await this.invokeSnapshot("set_locale", { locale });
  }

  async setStealth(enabled: boolean): Promise<void> {
    await this.invokeSnapshot("set_stealth", { enabled });
  }

  async setSpotlight(enabled: boolean): Promise<void> {
    await this.invokeSnapshot("set_spotlight", { enabled });
  }

  async saveSettings(patch: Partial<AppSettings>): Promise<void> {
    await this.invokeSnapshot("save_settings", { patch });
  }

  async applyPreset(key: PresetKey): Promise<void> {
    await this.invokeSnapshot("apply_preset", { key });
  }

  async previewPreset(key: PresetKey, draft: ScenePreset): Promise<void> {
    await this.invokeSnapshot("preview_preset", {
      key,
      draft: { ...draft, key },
    });
  }

  async cancelPresetPreview(): Promise<void> {
    await this.invokeSnapshot("cancel_preset_preview");
  }

  async savePreset(preset: ScenePreset, apply: boolean): Promise<void> {
    await this.invokeSnapshot("save_preset", { preset, apply });
  }

  async resetPreset(key: PresetKey): Promise<ScenePreset> {
    const preset = await invoke<ScenePreset>("reset_preset", { key });
    await this.refreshSnapshot();
    return preset;
  }

  captureCurrent(brightness: number, warmth: number): void {
    void invoke("capture_current", { brightness, warmth })
      .then(() => this.refreshSnapshot())
      .catch((error: unknown) =>
        reportError("Failed to capture current preset", error),
      );
  }

  async importLegacyConfig(): Promise<boolean> {
    const imported = await invoke<boolean>("import_legacy_v1_config");
    if (imported) {
      await this.refreshSnapshot();
    }
    return imported;
  }

  async resetFactoryDefaults(): Promise<void> {
    await this.invokeSnapshot("reset_factory_defaults");
  }

  async setHotkey(action: HotkeyAction, accelerator: string): Promise<boolean> {
    const updated = await invoke<boolean>("set_hotkey", {
      action,
      accelerator,
    });
    if (updated) {
      await this.refreshSnapshot();
    }
    return updated;
  }

  async testHotkey(
    accelerator: string,
    currentAccelerator?: string,
  ): Promise<HotkeyTestResult> {
    return invoke<HotkeyTestResult>("test_hotkey", {
      accelerator,
      current_accelerator: currentAccelerator ?? null,
    });
  }

  async resetHotkeys(): Promise<void> {
    await invoke("reset_hotkeys");
    await this.refreshSnapshot();
  }

  async checkForUpdate(): Promise<UpdateSnapshot> {
    const update = await invoke<UpdateSnapshot>("check_update");
    this.patchUpdate(update);
    await this.refreshSnapshot();
    return update;
  }

  async downloadUpdate(): Promise<void> {
    await invoke("download_update");
    await this.refreshSnapshot();
  }

  async cancelUpdate(): Promise<void> {
    await invoke("cancel_update");
    await this.refreshSnapshot();
  }

  async applyUpdateAndRestart(): Promise<void> {
    await invoke("apply_update_and_restart");
  }

  async openUpdateDownload(url?: string): Promise<void> {
    await invoke("open_update_download", { url: url ?? null });
  }

  async openExternal(url: string): Promise<void> {
    await invoke("open_external", { url });
  }

  async copyText(text: string, sensitive = false): Promise<void> {
    await invoke("copy_text", { text, sensitive });
  }

  async copyDiagnostics(): Promise<string> {
    return invoke<string>("copy_diagnostics");
  }

  async submitFeedback(payload: FeedbackSubmission): Promise<void> {
    await invoke("submit_feedback", { payload });
  }

  async archiveFeedback(text: string, priorError: string): Promise<void> {
    await invoke("archive_feedback", {
      text,
      prior_error: priorError,
    });
  }

  async minimizeWindow(): Promise<void> {
    await invoke("minimize_window");
  }

  async closeWindow(): Promise<void> {
    await invoke("close_window");
  }

  async toggleVisibility(): Promise<void> {
    await invoke("toggle_visibility");
  }

  async revealMainWindow(): Promise<void> {
    await invoke("reveal_main_window");
  }

  dispose(): void {
    this.disposed = true;
    if (this.levelTimer !== null) {
      window.clearTimeout(this.levelTimer);
      this.levelTimer = null;
    }
    for (const unlisten of this.unlisteners) {
      unlisten();
    }
    this.unlisteners.length = 0;
    this.listeners.clear();
  }

  private async bootstrap(): Promise<void> {
    const syncOnFocus = () => {
      if (!this.disposed) {
        void this.refreshSnapshot();
      }
    };
    window.addEventListener("focus", syncOnFocus);
    this.unlisteners.push(() => {
      window.removeEventListener("focus", syncOnFocus);
    });
    try {
      const unlisten = await listen<DisplaySnapshot>(
        "luna://state",
        (event) => {
          if (!this.disposed) {
            this.applySnapshot(event.payload);
          }
        },
      );
      if (this.disposed) {
        unlisten();
      } else {
        this.unlisteners.push(unlisten);
      }
    } catch (error: unknown) {
      reportError("Failed to subscribe to backend state", error);
    }
    await this.refreshSnapshot();
  }

  private async refreshSnapshot(): Promise<void> {
    try {
      const snapshot = await invoke<DisplaySnapshot>("get_snapshot");
      this.applySnapshot(snapshot);
    } catch (error: unknown) {
      reportError("Failed to refresh backend snapshot", error);
    }
  }

  private async invokeSnapshot<T = DisplaySnapshot>(
    command: string,
    args?: Record<string, unknown>,
  ): Promise<T> {
    const result = await invoke<T>(command, args);
    if (isDisplaySnapshot(result)) {
      this.applySnapshot(result);
    }
    return result;
  }

  private applySnapshot(snapshot: DisplaySnapshot): void {
    this.snapshot = snapshot;
    document.documentElement.dataset.theme = snapshot.theme;
    document.documentElement.lang = snapshot.locale;
    for (const listener of this.listeners) {
      listener(snapshot);
    }
  }

  private patchLocal(patch: Partial<DisplaySnapshot>): void {
    this.snapshot = { ...this.snapshot, ...patch };
    document.documentElement.dataset.theme = this.snapshot.theme;
    document.documentElement.lang = this.snapshot.locale;
    for (const listener of this.listeners) {
      listener(this.snapshot);
    }
  }

  private patchUpdate(update: UpdateSnapshot): void {
    this.patchLocal({ update });
  }

  private queueLevel(
    kind: LevelKind,
    value: number,
    source: "manual" | "system",
  ): Promise<void> {
    const clamped = Math.min(100, Math.max(kind === "brightness" ? 1 : 0, value));
    this.patchLocal(
      kind === "brightness" ? { brightness: clamped } : { warmth: clamped },
    );
    return new Promise<void>((resolve, reject) => {
      const existing = this.pendingLevels.get(kind);
      if (existing) {
        existing.value = clamped;
        existing.source = source;
        existing.waiters.push({ resolve, reject });
      } else {
        this.pendingLevels.set(kind, {
          value: clamped,
          source,
          waiters: [{ resolve, reject }],
        });
      }
      this.scheduleLevelFlush(40);
    });
  }

  private scheduleLevelFlush(delay: number): void {
    if (this.levelTimer !== null || this.levelInFlight) {
      return;
    }
    this.levelTimer = window.setTimeout(() => {
      this.levelTimer = null;
      void this.flushLevels();
    }, delay);
  }

  private async flushLevels(): Promise<void> {
    if (this.levelInFlight || this.pendingLevels.size === 0) {
      return;
    }
    const batch = Array.from(this.pendingLevels.entries());
    this.pendingLevels = new Map();
    this.levelInFlight = true;
    await Promise.allSettled(
      batch.map(async ([kind, pending]) => {
        try {
          if (kind === "brightness") {
            await invoke("set_brightness", {
              value: pending.value,
              source: pending.source,
            });
          } else {
            await invoke("set_warmth", {
              value: pending.value,
              source: pending.source,
            });
          }
          for (const waiter of pending.waiters) {
            waiter.resolve();
          }
        } catch (error: unknown) {
          for (const waiter of pending.waiters) {
            waiter.reject(error);
          }
          throw error;
        }
      }),
    ).then((results) => {
      for (const result of results) {
        if (result.status === "rejected") {
          reportError("Failed to apply display level", result.reason);
        }
      }
    });
    this.levelInFlight = false;
    if (this.pendingLevels.size > 0) {
      this.scheduleLevelFlush(0);
    } else {
      await this.refreshSnapshot();
    }
  }
}
