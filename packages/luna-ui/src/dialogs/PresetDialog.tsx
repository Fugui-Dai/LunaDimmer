import { useEffect, useMemo, useRef, useState } from "react";
import { useI18n, type I18nKey } from "@luna/i18n";

import {
  PRESET_KEYS,
  type DisplayBridge,
  type PresetKey,
  type ScenePreset,
} from "../bridge";
import { MacInsetCard, MacSettingRow, MacSwitch } from "../components/MacControls";
import { TrafficLightGlyph } from "../components/TrafficLights";
import { useDisplayBridge } from "../useDisplayBridge";

export interface PresetDialogProps {
  bridge: DisplayBridge;
  open: boolean;
  initialKey?: PresetKey;
  onClose: () => void;
}

const PRESET_TAB_KEYS: Record<PresetKey, I18nKey> = {
  work: "preset_dlg_tab_work",
  night: "preset_dlg_tab_night",
  sleep: "preset_dlg_tab_sleep",
  noon: "preset_dlg_tab_noon",
  custom_1: "preset_dlg_tab_custom1",
  custom_2: "preset_dlg_tab_custom2",
};

const PRESET_ICONS: Record<PresetKey, string> = {
  work: "☀️",
  night: "🌙",
  sleep: "🛌",
  noon: "☕",
  custom_1: "🎨",
  custom_2: "🌟",
};

function clonePreset(preset: ScenePreset): ScenePreset {
  return { ...preset };
}

export function PresetDialog({
  bridge,
  open,
  initialKey = "work",
  onClose,
}: PresetDialogProps) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const [activeKey, setActiveKey] = useState<PresetKey>(initialKey);
  const [draft, setDraft] = useState<ScenePreset | null>(null);
  const [error, setError] = useState("");
  const [captureNotice, setCaptureNotice] = useState("");
  const [saving, setSaving] = useState(false);
  const baselineRef = useRef<{
    brightness: number;
    warmth: number;
    boost2x: boolean;
  } | null>(null);
  const wasOpenRef = useRef(false);
  const openRef = useRef(open);
  const previewTimerRef = useRef<number | null>(null);
  openRef.current = open;

  const activeSource = useMemo(
    () => snapshot.presets.find((preset) => preset.key === activeKey),
    [activeKey, snapshot.presets],
  );

  useEffect(() => {
    if (previewTimerRef.current !== null) {
      window.clearTimeout(previewTimerRef.current);
      previewTimerRef.current = null;
    }
    if (!open) {
      wasOpenRef.current = false;
      baselineRef.current = null;
      setDraft(null);
      setCaptureNotice("");
      return;
    }
    if (!wasOpenRef.current) {
      wasOpenRef.current = true;
      baselineRef.current = {
        brightness: snapshot.brightness,
        warmth: snapshot.warmth,
        boost2x: snapshot.enhanced2x,
      };
    }
    setActiveKey(initialKey);
    const source = snapshot.presets.find(
      (preset) => preset.key === initialKey,
    );
    setDraft(source ? clonePreset(source) : null);
    setError("");
    setCaptureNotice("");
    void bridge.cancelPresetPreview().catch((reason: unknown) => {
      setError(reason instanceof Error ? reason.message : String(reason));
    });
  }, [bridge, initialKey, open]);

  useEffect(
    () => () => {
      if (previewTimerRef.current !== null) {
        window.clearTimeout(previewTimerRef.current);
        previewTimerRef.current = null;
      }
    },
    [],
  );

  useEffect(() => {
    if (!open) {
      return undefined;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") {
        return;
      }
      event.preventDefault();
      void bridge
        .cancelPresetPreview()
        .then(onClose)
        .catch((reason: unknown) => {
          setError(reason instanceof Error ? reason.message : String(reason));
        });
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [bridge, onClose, open]);

  if (!open) {
    return null;
  }

  const clearPendingPreview = () => {
    if (previewTimerRef.current !== null) {
      window.clearTimeout(previewTimerRef.current);
      previewTimerRef.current = null;
    }
  };

  const schedulePreview = (nextDraft: ScenePreset) => {
    clearPendingPreview();
    previewTimerRef.current = window.setTimeout(() => {
      previewTimerRef.current = null;
      if (!openRef.current) {
        return;
      }
      void bridge.previewPreset(nextDraft.key, nextDraft).catch((reason: unknown) => {
        setError(reason instanceof Error ? reason.message : String(reason));
      });
    }, 80);
  };

  const choosePreset = (key: PresetKey) => {
    const source = snapshot.presets.find((preset) => preset.key === key);
    if (!source) {
      setError(t("check_failed"));
      return;
    }
    clearPendingPreview();
    setActiveKey(key);
    setDraft(clonePreset(source));
    setError("");
    setCaptureNotice("");
    void bridge.cancelPresetPreview().catch((reason: unknown) => {
      setError(reason instanceof Error ? reason.message : String(reason));
    });
  };

  const cancel = () => {
    clearPendingPreview();
    setError("");
    void bridge
      .cancelPresetPreview()
      .then(onClose)
      .catch((reason: unknown) => {
        setError(reason instanceof Error ? reason.message : String(reason));
      });
  };

  const save = () => {
    if (!draft) {
      return;
    }
    clearPendingPreview();
    setSaving(true);
    setError("");
    void bridge
      .savePreset(draft, true)
      .then(onClose)
      .catch((reason: unknown) => {
        setError(reason instanceof Error ? reason.message : String(reason));
      })
      .finally(() => setSaving(false));
  };

  const resetDefault = () => {
    clearPendingPreview();
    setError("");
    setCaptureNotice("");
    void bridge
      .resetPreset(activeKey)
      .then((preset) => {
        if (!openRef.current) {
          return;
        }
        const nextDraft = clonePreset(preset);
        setDraft(nextDraft);
        schedulePreview(nextDraft);
      })
      .catch((reason: unknown) => {
        setError(reason instanceof Error ? reason.message : String(reason));
      });
  };

  const captureCurrent = () => {
    if (!draft || !baselineRef.current) {
      return;
    }
    const baseline = baselineRef.current;
    clearPendingPreview();
    const nextDraft: ScenePreset = {
      ...draft,
      brightness: baseline.brightness,
      warmth: baseline.warmth,
      boost2x: baseline.boost2x,
    };
    setDraft(nextDraft);
    setError("");
    setCaptureNotice(
      t("preset_dlg_captured", {
        b: baseline.brightness,
        w: baseline.warmth,
      }),
    );
    schedulePreview(nextDraft);
  };

  const updatePreviewDraft = (nextDraft: ScenePreset) => {
    setDraft(nextDraft);
    setCaptureNotice("");
    schedulePreview(nextDraft);
  };

  return (
    <div className="luna-modal-backdrop" data-theme={snapshot.theme} role="presentation">
      <section
        className="luna-preset-dialog luna-theme-root"
        data-theme={snapshot.theme}
        role="dialog"
        aria-modal="true"
        aria-label={t("preset_dlg_title")}
      >
        <div className="luna-dialog-rim" aria-hidden="true" />
        <header className="luna-dialog-titlebar" data-tauri-drag-region>
          <h1 data-tauri-drag-region>{t("preset_dlg_title")}</h1>
          <div className="luna-feedback-lights">
            <button
              className="luna-traffic-light is-minimize"
              type="button"
              aria-label={t("min_tooltip")}
              title={t("min_tooltip")}
              onClick={() => {
                void bridge.minimizeWindow().catch((reason: unknown) => {
                  setError(
                    reason instanceof Error ? reason.message : String(reason),
                  );
                });
              }}
            >
              <TrafficLightGlyph kind="minimize" />
            </button>
            <button
              className="luna-traffic-light is-close"
              type="button"
              aria-label={t("preset_dlg_cancel")}
              title={t("preset_dlg_cancel")}
              onClick={cancel}
            >
              <TrafficLightGlyph kind="close" />
            </button>
          </div>
        </header>

        <div className="luna-preset-tabs" role="tablist">
          {PRESET_KEYS.map((key) => (
            <button
              key={key}
              className={`luna-preset-tab${
                key === activeKey ? " is-active" : ""
              }`}
              type="button"
              role="tab"
              aria-selected={key === activeKey}
              onClick={() => choosePreset(key)}
            >
              {t(PRESET_TAB_KEYS[key])}
            </button>
          ))}
        </div>

        {draft ? (
          <div className="luna-preset-editor luna-scroll-hidden">
            <MacInsetCard label={t("preset_dlg_title")}>
              <MacSettingRow
                title={t("preset_dlg_name_title")}
                description={t("preset_dlg_name_sub")}
              >
                <input
                  className="luna-preset-name-input"
                  type="text"
                  maxLength={28}
                  value={draft.name}
                  placeholder={t("preset_dlg_name_placeholder")}
                  onChange={(event) => {
                    setCaptureNotice("");
                    setDraft({ ...draft, name: event.target.value });
                  }}
                />
              </MacSettingRow>
              <MacSettingRow
                title={t("preset_dlg_bright_title")}
                description={t("preset_dlg_bright_sub")}
              >
                <div className="luna-preset-range-control">
                  <input
                    className="luna-preset-range"
                    type="range"
                    min={1}
                    max={100}
                    value={draft.brightness}
                    onChange={(event) =>
                      updatePreviewDraft({
                        ...draft,
                        brightness: Number(event.target.value),
                      })
                    }
                  />
                  <strong className="luna-preset-range-value">
                    {draft.brightness}%
                  </strong>
                </div>
              </MacSettingRow>
              <MacSettingRow
                title={t("preset_dlg_warmth_title")}
                description={t("preset_dlg_warmth_sub")}
              >
                <div className="luna-preset-range-control">
                  <input
                    className="luna-preset-range is-warmth"
                    type="range"
                    min={0}
                    max={100}
                    value={draft.warmth}
                    onChange={(event) =>
                      updatePreviewDraft({
                        ...draft,
                        warmth: Number(event.target.value),
                      })
                    }
                  />
                  <strong className="luna-preset-range-value">
                    {draft.warmth}%
                  </strong>
                </div>
              </MacSettingRow>
              <MacSettingRow
                title={t("preset_dlg_boost_title")}
                description={t("preset_dlg_boost_sub")}
                last
              >
                <MacSwitch
                  checked={draft.boost2x}
                  label={t("preset_dlg_boost_title")}
                  onChange={(boost2x) =>
                    updatePreviewDraft({ ...draft, boost2x })
                  }
                />
              </MacSettingRow>
            </MacInsetCard>
          </div>
        ) : (
          <div className="luna-empty-state">{t("check_failed")}</div>
        )}

        {error ? (
          <div className="luna-inline-feedback is-error" role="alert">
            {error}
          </div>
        ) : null}
        {captureNotice ? (
          <div className="luna-inline-feedback is-success" role="status">
            {captureNotice}
          </div>
        ) : null}

        <footer className="luna-preset-footer">
          <div className="luna-preset-secondary-actions">
            <button
              className="luna-button is-compact is-secondary"
              type="button"
              disabled={!draft}
              title={t("preset_dlg_capture_tip")}
              onClick={captureCurrent}
            >
              {t("preset_dlg_capture")}
            </button>
            <button
              className="luna-button is-compact is-secondary"
              type="button"
              disabled={!draft}
              title={t("preset_dlg_reset_tip")}
              onClick={resetDefault}
            >
              {t("preset_dlg_reset_default")}
            </button>
          </div>
          <span className="luna-auto-sync">
            {draft && activeSource
              ? t("preset_dlg_auto_sync_tip")
              : ""}
          </span>
          <div className="luna-dialog-actions">
            <button
              className="luna-button is-secondary"
              type="button"
              onClick={cancel}
            >
              {t("preset_dlg_cancel")}
            </button>
            <button
              className="luna-button is-primary"
              type="button"
              disabled={!draft || saving}
              onClick={save}
            >
              {t("preset_dlg_save")}
            </button>
          </div>
        </footer>
      </section>
    </div>
  );
}
