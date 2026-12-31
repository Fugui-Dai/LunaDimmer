import { useEffect, useState } from "react";
import { useI18n } from "@luna/i18n";

import {
  HOTKEY_ACTIONS,
  HOTKEY_LABEL_KEYS,
  type DisplayBridge,
  type HotkeyAction,
} from "../../bridge";
import {
  MacInsetCard,
  MacSettingRow,
} from "../../components/MacControls";
import { useDisplayBridge } from "../../useDisplayBridge";

export interface HotkeysPageProps {
  bridge: DisplayBridge;
}

interface HotkeyStatus {
  message: string;
  error: boolean;
}

function modifierFlag(event: KeyboardEvent, modifiers: string[]): string[] {
  if (event.ctrlKey) {
    modifiers.push("Ctrl");
  }
  if (event.altKey) {
    modifiers.push("Alt");
  }
  if (event.shiftKey) {
    modifiers.push("Shift");
  }
  return modifiers;
}

function keyToken(event: KeyboardEvent): string | null {
  if (/^[a-z]$/i.test(event.key)) {
    return event.key.toUpperCase();
  }
  if (/^[0-9]$/.test(event.key)) {
    return event.key;
  }
  const special: Record<string, string> = {
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    Backspace: "Backspace",
    Enter: "Return",
    " ": "Space",
  };
  if (special[event.key]) {
    return special[event.key];
  }
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(event.key)) {
    return event.key;
  }
  if (event.key.length === 1) {
    return event.key.toUpperCase();
  }
  return null;
}

function displayAccelerator(accelerator: string): string[] {
  return accelerator
    .split("+")
    .map((part) => part.trim())
    .map(
      (part) =>
        ({
          Up: "↑",
          Down: "↓",
          Left: "←",
          Right: "→",
          Return: "⏎",
          Space: "Space",
        })[part] ?? part,
    );
}

export function HotkeysPage({ bridge }: HotkeysPageProps) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const [recording, setRecording] = useState<HotkeyAction | null>(null);
  const [status, setStatus] = useState<HotkeyStatus | null>(null);

  useEffect(() => {
    if (!recording) {
      return undefined;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") {
        setRecording(null);
        setStatus({ message: t("hotkey_recording_canceled"), error: false });
        return;
      }
      if (
        ["Control", "Alt", "Shift", "Meta"].includes(event.key)
      ) {
        return;
      }
      const modifiers = modifierFlag(event, []);
      if (!modifiers.includes("Ctrl") && !modifiers.includes("Alt")) {
        setStatus({ message: t("hotkey_invalid_mod"), error: true });
        return;
      }
      const token = keyToken(event);
      if (!token) {
        return;
      }
      const candidate = [...modifiers, token].join("+");
      const conflict = HOTKEY_ACTIONS.find(
        (action) =>
          action !== recording &&
          snapshot.hotkeys[action].toLowerCase() === candidate.toLowerCase(),
      );
      if (conflict) {
        setStatus({
          message: t("hotkey_conflict_internal", {
            action: t(HOTKEY_LABEL_KEYS[conflict][0]),
          }),
          error: true,
        });
        return;
      }

      setRecording(null);
      setStatus(null);
      void bridge
        .testHotkey(candidate, snapshot.hotkeys[recording])
        .then((result) => {
          if (!result.available) {
            setStatus({
              message:
                result.code === 1409
                  ? t("hotkey_conflict_win32")
                  : result.message || t("hotkey_register_failed"),
              error: true,
            });
            return null;
          }
          return bridge.setHotkey(recording, candidate).then((updated) => {
            setStatus({
              message: updated
                ? t("hotkey_set_success", { key: candidate })
                : t("hotkey_register_failed"),
              error: !updated,
            });
            return null;
          });
        })
        .catch((reason: unknown) => {
          setStatus({
            message: reason instanceof Error ? reason.message : String(reason),
            error: true,
          });
        });
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [bridge, recording, snapshot.hotkeys, t]);

  const resetHotkeys = () => {
    setStatus(null);
    void bridge
      .resetHotkeys()
      .then(() =>
        setStatus({ message: t("hotkeys_reset_done"), error: false }),
      )
      .catch((reason: unknown) => {
        setStatus({
          message: reason instanceof Error ? reason.message : String(reason),
          error: true,
        });
      });
  };

  return (
    <div className="luna-settings-page">
      <div className="luna-page-heading-row">
        <h2>{t("hotkeys_group")}</h2>
        <button
          className="luna-button is-compact is-secondary"
          type="button"
          onClick={resetHotkeys}
        >
          {t("btn_reset_hotkeys")}
        </button>
      </div>
      <MacInsetCard label={t("tab_hotkeys")}>
        {HOTKEY_ACTIONS.map((action, index) => {
          const [titleKey, descriptionKey] = HOTKEY_LABEL_KEYS[action];
          const accelerator = snapshot.hotkeys[action];
          return (
            <MacSettingRow
              key={action}
              title={t(titleKey)}
              description={t(descriptionKey)}
              last={index === HOTKEY_ACTIONS.length - 1}
              tone={action === "panic_restore" ? "danger" : "default"}
            >
              <button
                className={`luna-keycap-button${
                  recording === action ? " is-recording" : ""
                }`}
                type="button"
                onClick={() => {
                  setStatus(null);
                  setRecording(action);
                }}
              >
                {recording === action
                  ? t("hotkey_recording")
                  : displayAccelerator(accelerator).map((part, partIndex) => (
                      <span key={`${part}-${partIndex}`}>
                        {partIndex > 0 ? (
                          <span className="luna-keycap-plus">+</span>
                        ) : null}
                        <kbd>{part}</kbd>
                      </span>
                    ))}
              </button>
            </MacSettingRow>
          );
        })}
      </MacInsetCard>
      {status ? (
        <div
          className={`luna-inline-feedback${
            status.error ? " is-error" : " is-success"
          }`}
          role={status.error ? "alert" : "status"}
        >
          {status.message}
        </div>
      ) : null}
    </div>
  );
}
