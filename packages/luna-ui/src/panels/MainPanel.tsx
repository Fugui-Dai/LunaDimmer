import { useEffect, useMemo, useState } from "react";
import { useI18n, type I18nKey } from "@luna/i18n";
import type { ThemeMode } from "@luna/tokens";

import {
  PRESET_KEYS,
  type DisplayBridge,
  type DisplayScope,
  type PresetKey,
} from "../bridge";
import { CapsuleSlider } from "../components/CapsuleSlider";
import { LivingLuminary } from "../components/LivingLuminary";
import { ToggleChip } from "../components/ToggleChip";
import { TrafficLights } from "../components/TrafficLights";
import { useDisplayBridge } from "../useDisplayBridge";

export interface MainPanelProps {
  bridge: DisplayBridge;
  onOpenSettings: () => void;
  onOpenPresets: (key?: PresetKey) => void;
  onOpenUpdate?: () => void;
}

const PRESET_LABEL_KEYS: Record<PresetKey, I18nKey> = {
  work: "preset_name_work",
  night: "preset_name_night",
  sleep: "preset_name_sleep",
  noon: "preset_name_noon",
  custom_1: "preset_name_custom_1",
  custom_2: "preset_name_custom_2",
};

const FACTORY_PRESET_NAMES = new Set([
  "白天办公",
  "夜间阅读",
  "睡前极暗",
  "午间休息",
  "自定义 1",
  "自定义 2",
  "Office",
  "Night",
  "Bedtime",
  "Noon Rest",
  "Custom 1",
  "Custom 2",
]);

const PRESET_ICONS: Record<PresetKey, string> = {
  work: "☀️",
  night: "🌙",
  sleep: "🛌",
  noon: "☕",
  custom_1: "🎨",
  custom_2: "🌟",
};

const NEXT_THEME: Record<ThemeMode, ThemeMode> = {
  dark: "light",
  light: "liquid_glass",
  liquid_glass: "dark",
};

const THEME_LABEL_KEY: Record<ThemeMode, I18nKey> = {
  dark: "theme_dark",
  light: "theme_light",
  liquid_glass: "theme_liquid_glass",
};

interface ContextMenuState {
  preset: PresetKey;
  x: number;
  y: number;
}

export function MainPanel({
  bridge,
  onOpenSettings,
  onOpenPresets,
  onOpenUpdate,
}: MainPanelProps) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const [errorMessage, setErrorMessage] = useState("");
  const [notice, setNotice] = useState<I18nKey | null>(null);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);

  useEffect(() => {
    if (!contextMenu) {
      return undefined;
    }
    const close = () => setContextMenu(null);
    window.addEventListener("pointerdown", close);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("pointerdown", close);
      window.removeEventListener("blur", close);
    };
  }, [contextMenu]);

  useEffect(() => {
    if (!notice) {
      return undefined;
    }
    const timer = window.setTimeout(() => setNotice(null), 2400);
    return () => window.clearTimeout(timer);
  }, [notice]);

  const perform = (
    operation: Promise<unknown>,
    successNotice?: I18nKey,
  ) => {
    setErrorMessage("");
    void operation
      .then(() => {
        if (successNotice) {
          setNotice(successNotice);
        }
      })
      .catch((error: unknown) => {
        setErrorMessage(
          error instanceof Error ? error.message : String(error),
        );
      });
  };

  const isDeepDim = snapshot.brightness <= 10;
  const isNight = snapshot.warmth >= 35;
  const statusKey: I18nKey = snapshot.stealthActive
    ? "status_sleep_hint"
    : isDeepDim
      ? "status_sleep"
      : isNight
        ? "status_night"
        : "status_day";
  const nextTheme = NEXT_THEME[snapshot.theme];
  const currentPreset = useMemo(
    () =>
      contextMenu
        ? snapshot.presets.find((item) => item.key === contextMenu.preset)
        : undefined,
    [contextMenu, snapshot.presets],
  );

  const cycleDisplayScope = () => {
    const order: DisplayScope[] =
      snapshot.displayCount > 1
        ? ["sync", "primary", "secondary"]
        : ["sync", "primary"];
    const index = order.indexOf(snapshot.displayScope);
    const next = order[(index + 1) % order.length] ?? "sync";
    perform(
      bridge.setDisplayScope(
        next,
        next === "secondary" ? snapshot.secondaryDisplayIndex : undefined,
      ),
    );
  };

  const scopeLabel =
    snapshot.displayScope === "primary"
      ? t("display_primary")
      : snapshot.displayScope === "secondary"
        ? t("display_secondary", { n: snapshot.secondaryDisplayIndex + 1 })
        : t("display_sync");

  const saveCurrentToPreset = (key: PresetKey) => {
    const existing =
      snapshot.presets.find((item) => item.key === key) ??
      snapshot.presets[0];
    if (!existing) {
      return;
    }
    perform(
      bridge.savePreset(
        {
          ...existing,
          key,
          brightness: snapshot.brightness,
          warmth: snapshot.warmth,
          boost2x: snapshot.enhanced2x,
        },
        false,
      ),
      "preset_saved_toast",
    );
    setContextMenu(null);
  };

  return (
    <article
      className="luna-main-panel luna-theme-root"
      data-theme={snapshot.theme}
      aria-label={t("app_title")}
    >
      <div className="luna-panel-rim" aria-hidden="true" />
      <header className="luna-main-header" data-tauri-drag-region>
        <TrafficLights bridge={bridge} onOpenSettings={onOpenSettings} />
        <div className="luna-main-identity" data-tauri-drag-region>
          <LivingLuminary
            brightness={snapshot.brightness}
            warmth={snapshot.warmth}
            stealth={snapshot.stealthActive}
            size={38}
          />
          <div className="luna-main-heading" data-tauri-drag-region>
            <h1 data-tauri-drag-region>{t("app_title")}</h1>
            <div className="luna-main-status-row" data-tauri-drag-region>
              <span className="luna-main-status" data-tauri-drag-region>
                {t(statusKey)}
              </span>
              <div className="luna-main-actions">
                <button
                  className="luna-soft-button is-theme-button"
                  type="button"
                  title={t("theme_toggle_tooltip")}
                  aria-label={t("theme_toggle_tooltip")}
                  onClick={() => perform(bridge.setTheme(nextTheme))}
                >
                  {t(THEME_LABEL_KEY[snapshot.theme]).split(" ").slice(-1)[0]}
                </button>
                <button
                  className={`luna-soft-button is-reset-button${
                    isDeepDim ? " is-emergency" : ""
                  }`}
                  type="button"
                  title={t(
                    isDeepDim
                      ? "reset_emergency_tooltip"
                      : "reset_tooltip",
                  )}
                  onClick={() =>
                    perform(bridge.resetToSystemDefault(), "reset_done")
                  }
                >
                  {t("reset")}
                </button>
              </div>
            </div>
          </div>
        </div>
        {snapshot.update.status === "available" ||
        snapshot.displayCount > 1 ? (
          <div className="luna-main-micro-badges" data-tauri-drag-region>
            {snapshot.update.status === "available" ? (
              <button
                className="luna-update-pill"
                type="button"
                title={t("update_pill_tooltip")}
                onClick={onOpenUpdate}
              >
                {t("update_pill")}
              </button>
            ) : null}
            {snapshot.displayCount > 1 ? (
              <button
                className="luna-display-scope"
                type="button"
                title={t("multi_monitor_tooltip")}
                onClick={cycleDisplayScope}
              >
                {scopeLabel}
              </button>
            ) : null}
          </div>
        ) : null}
      </header>

      {snapshot.sessionRecovered ? (
        <div className="luna-recovery-notice" role="status">
          {t("session_recovered_notice")}
        </div>
      ) : null}

      <div className="luna-main-controls">
        <CapsuleSlider
          title={t("brightness")}
          icon="☀️"
          value={snapshot.brightness}
          onChange={(value) => perform(bridge.setBrightness(value))}
          headerAccessory={
            <ToggleChip
              active={snapshot.enhanced2x}
              title={t("boost_2x")}
              ariaLabel={t("boost_2x")}
              onClick={() =>
                perform(bridge.setEnhanced2x(!snapshot.enhanced2x))
              }
            >
              ⚡ 2x
            </ToggleChip>
          }
        />
        <CapsuleSlider
          title={t("warmth")}
          icon="🕯️"
          value={snapshot.warmth}
          accent="warmth"
          min={0}
          onChange={(value) => perform(bridge.setWarmth(value))}
          headerAccessory={
            <ToggleChip
              active={snapshot.warmth >= 50}
              title={t("chip_warmth_tooltip")}
              ariaLabel={t("warmth_chip")}
              onClick={() =>
                perform(bridge.setWarmth(snapshot.warmth >= 50 ? 0 : 50))
              }
            >
              🌙
            </ToggleChip>
          }
        />
      </div>

      <section className="luna-presets-section">
        <div className="luna-section-heading">
          <h2>{t("presets_title")}</h2>
          <button
            className="luna-porcelain-button is-manage-presets"
            type="button"
            title={t("manage_presets_tooltip")}
            aria-label={t("manage_presets")}
            onClick={() => onOpenPresets()}
          >
            {t("manage_presets").split(" ")[0]}
          </button>
        </div>
        <div className="luna-preset-grid">
          {PRESET_KEYS.map((key) => {
            const preset = snapshot.presets.find((item) => item.key === key);
            const presetName = preset?.name.trim() ?? "";
            const label =
              preset &&
              presetName.length > 0 &&
              !FACTORY_PRESET_NAMES.has(presetName)
                ? preset.name
                : t(PRESET_LABEL_KEYS[key]);
            const isActive =
              preset !== undefined &&
              preset.brightness === snapshot.brightness &&
              preset.warmth === snapshot.warmth &&
              preset.boost2x === snapshot.enhanced2x;
            return (
              <ToggleChip
                key={key}
                variant="preset"
                icon={preset?.icon ?? PRESET_ICONS[key]}
                active={isActive}
                title={`${label} · ${t("preset_save_hint")}`}
                onClick={() => perform(bridge.applyPreset(key))}
                onContextMenu={(event) => {
                  event.preventDefault();
                  const maxX = Math.max(8, window.innerWidth - 236);
                  const maxY = Math.max(8, window.innerHeight - 190);
                  setContextMenu({
                    preset: key,
                    x: Math.max(8, Math.min(event.clientX, maxX)),
                    y: Math.max(8, Math.min(event.clientY, maxY)),
                  });
                }}
              >
                {label}
              </ToggleChip>
            );
          })}
        </div>
      </section>

      <button
        className={`luna-stealth-tile${snapshot.stealthActive ? " is-active" : ""}`}
        type="button"
        onClick={() =>
          perform(bridge.setStealth(!snapshot.stealthActive))
        }
      >
        <span>
          <strong>{t("stealth_title")}</strong>
          <small>{t("stealth_sub")}</small>
        </span>
      </button>

      {notice ? (
        <div className="luna-main-toast is-success" role="status">
          {t(notice)}
        </div>
      ) : null}
      {errorMessage ? (
        <div className="luna-main-toast is-error" role="alert">
          {errorMessage}
        </div>
      ) : null}

      {contextMenu ? (
        <div
          className="luna-context-menu luna-scroll-hidden"
          style={{ left: contextMenu.x, top: contextMenu.y }}
          role="menu"
          onPointerDown={(event) => event.stopPropagation()}
        >
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              perform(bridge.applyPreset(contextMenu.preset));
              setContextMenu(null);
            }}
          >
            {t("preset_menu_apply", {
              name: currentPreset?.name ?? "",
            })}
          </button>
          <button
            type="button"
            role="menuitem"
            onClick={() => saveCurrentToPreset(contextMenu.preset)}
          >
            {t("preset_menu_save")}
          </button>
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              onOpenPresets(contextMenu.preset);
              setContextMenu(null);
            }}
          >
            {t("preset_menu_edit")}
          </button>
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              perform(
                bridge.resetPreset(contextMenu.preset).then(() => undefined),
                "preset_restored_toast",
              );
              setContextMenu(null);
            }}
          >
            {t("preset_menu_reset")}
          </button>
        </div>
      ) : null}
    </article>
  );
}
