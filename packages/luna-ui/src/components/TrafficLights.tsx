import { useI18n } from "@luna/i18n";

import type { DisplayBridge } from "../bridge";

export interface TrafficLightsProps {
  bridge: DisplayBridge;
  onOpenSettings: () => void;
  compact?: boolean;
}

export function TrafficLightGlyph({ kind }: { kind: "settings" | "minimize" | "close" }) {
  if (kind === "settings") {
    return (
      <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
        <circle cx="6" cy="6" r="1.35" fill="none" stroke="currentColor" strokeWidth="1.2" />
        <line x1="6" y1="2.9" x2="6" y2="4.15" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
        <line x1="6" y1="7.85" x2="6" y2="9.1" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
        <line x1="2.9" y1="6" x2="4.15" y2="6" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
        <line x1="7.85" y1="6" x2="9.1" y2="6" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
        <line x1="3.8" y1="3.8" x2="4.68" y2="4.68" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
        <line x1="7.32" y1="7.32" x2="8.2" y2="8.2" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
        <line x1="8.2" y1="3.8" x2="7.32" y2="4.68" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
        <line x1="4.68" y1="7.32" x2="3.8" y2="8.2" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
      </svg>
    );
  }
  if (kind === "minimize") {
    return (
      <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
        <line x1="3" y1="6" x2="9" y2="6" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" />
      </svg>
    );
  }
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
      <line x1="3.5" y1="3.5" x2="8.5" y2="8.5" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" />
      <line x1="8.5" y1="3.5" x2="3.5" y2="8.5" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" />
    </svg>
  );
}

export function TrafficLights({
  bridge,
  onOpenSettings,
  compact = false,
}: TrafficLightsProps) {
  const { t } = useI18n();

  const handle = (operation: Promise<void>) => {
    void operation.catch((error: unknown) => {
      console.error("Luna window action failed", error);
    });
  };

  return (
    <div
      className={`luna-traffic-lights${compact ? " is-compact" : ""}`}
      role="group"
    >
      <button
        className="luna-traffic-light is-settings"
        type="button"
        aria-label={t("settings_tooltip")}
        title={t("settings_tooltip")}
        onClick={onOpenSettings}
      >
        <TrafficLightGlyph kind="settings" />
      </button>
      <button
        className="luna-traffic-light is-minimize"
        type="button"
        aria-label={t("min_tooltip")}
        title={t("min_tooltip")}
        onClick={() => handle(bridge.minimizeWindow())}
      >
        <TrafficLightGlyph kind="minimize" />
      </button>
      <button
        className="luna-traffic-light is-close"
        type="button"
        aria-label={t("close_tooltip")}
        title={t("close_tooltip")}
        onClick={() => handle(bridge.closeWindow())}
      >
        <TrafficLightGlyph kind="close" />
      </button>
    </div>
  );
}
