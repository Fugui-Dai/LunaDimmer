import { useEffect, useState, type ReactNode } from "react";
import { useI18n, type I18nKey } from "@luna/i18n";

import type { DisplayBridge } from "../bridge";
import { useDisplayBridge } from "../useDisplayBridge";
import { TrafficLightGlyph } from "../components/TrafficLights";
import { GeneralPage } from "./pages/GeneralPage";
import { HotkeysPage } from "./pages/HotkeysPage";
import { OpticsPage } from "./pages/OpticsPage";
import { SafetyPage } from "./pages/SafetyPage";

type SettingsTab = "general" | "optics" | "hotkeys" | "safety";

export interface SettingsDialogProps {
  bridge: DisplayBridge;
  open: boolean;
  onClose: () => void;
  onOpenFeedback: () => void;
  onOpenSponsor: () => void;
  onOpenUpdate?: () => void;
}

const TABS: readonly {
  id: SettingsTab;
  label: I18nKey;
  icon: string;
  tone: "blue" | "orange" | "purple" | "green";
}[] = [
  { id: "general", label: "tab_general", icon: "⚙️", tone: "blue" },
  { id: "optics", label: "tab_optics", icon: "👁️", tone: "orange" },
  { id: "hotkeys", label: "tab_hotkeys", icon: "⌨️", tone: "purple" },
  { id: "safety", label: "tab_system", icon: "🛡️", tone: "green" },
];

export function SettingsDialog({
  bridge,
  open,
  onClose,
  onOpenFeedback,
  onOpenSponsor,
  onOpenUpdate,
}: SettingsDialogProps) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const [tab, setTab] = useState<SettingsTab>("general");

  useEffect(() => {
    if (!open) {
      return undefined;
    }
    const handleEscape = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        document.querySelector('[role="alertdialog"]')
      ) {
        return;
      }
      event.preventDefault();
      onClose();
    };
    window.addEventListener("keydown", handleEscape);
    return () => window.removeEventListener("keydown", handleEscape);
  }, [onClose, open]);

  if (!open) {
    return null;
  }

  let activePage: ReactNode;
  switch (tab) {
    case "general":
      activePage = (
        <GeneralPage bridge={bridge} onOpenUpdate={onOpenUpdate} />
      );
      break;
    case "optics":
      activePage = <OpticsPage bridge={bridge} />;
      break;
    case "hotkeys":
      activePage = <HotkeysPage bridge={bridge} />;
      break;
    case "safety":
      activePage = (
      <SafetyPage
        bridge={bridge}
        onOpenFeedback={onOpenFeedback}
        onOpenSponsor={onOpenSponsor}
      />
      );
      break;
  }

  const activeTabMeta = TABS.find((item) => item.id === tab) ?? TABS[0];

  return (
    <div
      className="luna-window-backdrop"
      data-theme={snapshot.theme}
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) {
          onClose();
        }
      }}
    >
      <section
        className="luna-settings-dialog luna-theme-root"
        data-theme={snapshot.theme}
        role="dialog"
        aria-modal="true"
        aria-label={t("settings_title")}
      >
        <div className="luna-dialog-rim" aria-hidden="true" />
        <div className="luna-settings-layout">
          <nav
            className="luna-settings-sidebar"
            aria-label={t("settings_title")}
            data-tauri-drag-region
          >
            <div className="luna-settings-lights" data-tauri-drag-region>
              <button
                className="luna-traffic-light is-close"
                type="button"
                aria-label={t("pref_close")}
                title={t("pref_close")}
                onClick={onClose}
              >
                <TrafficLightGlyph kind="close" />
              </button>
              <button
                className="luna-traffic-light is-minimize"
                type="button"
                aria-label={t("min_tooltip")}
                title={t("min_tooltip")}
                onClick={() => {
                  void bridge.minimizeWindow().catch((error: unknown) => {
                    console.error("Failed to minimize settings window", error);
                  });
                }}
              >
                <TrafficLightGlyph kind="minimize" />
              </button>
            </div>
            <h1 className="luna-settings-sidebar-title" data-tauri-drag-region>
              {t("settings_title")}
            </h1>
            {TABS.map((item) => (
              <button
                key={item.id}
                className={`luna-settings-tab is-${item.tone}${
                  tab === item.id ? " is-active" : ""
                }`}
                type="button"
                aria-current={tab === item.id ? "page" : undefined}
                onClick={() => setTab(item.id)}
              >
                <span className="luna-settings-tab-icon" aria-hidden="true">
                  {item.icon}
                </span>
                <span>{t(item.label)}</span>
              </button>
            ))}
          </nav>

          <div className="luna-settings-content">
            <header className="luna-settings-pane-header" data-tauri-drag-region>
              <h2 data-tauri-drag-region>{t(activeTabMeta.label)}</h2>
            </header>
            <div className="luna-dialog-scroll luna-scroll-hidden">
              {activePage}
            </div>
            <footer className="luna-settings-footer">
              <span>✓ {t("auto_save_tip")}</span>
              <button
                className="luna-button is-primary is-compact"
                type="button"
                onClick={onClose}
              >
                {t("btn_save")}
              </button>
            </footer>
          </div>
        </div>
      </section>
    </div>
  );
}
