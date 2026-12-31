import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { I18nProvider, useI18n } from "@luna/i18n";
import {
  FeedbackDialog,
  LuminaryHud,
  MainPanel,
  PresetDialog,
  SettingsDialog,
  SponsorDialog,
  UpgradeDialog,
  useDisplayBridge,
  type PresetKey,
} from "@luna/ui";

import { TauriDisplayBridge } from "./tauriBridge";

type DesktopRoute = "main" | "settings" | "hud";

interface HudNoticePayload {
  title: string;
  subtitle: string;
  icon: string;
}

interface ActionEventPayload {
  action: string;
  hideHostOnClose: boolean;
}

function routeFromLocation(): DesktopRoute {
  const route = window.location.hash.replace(/^#/, "");
  if (route === "settings" || route === "hud") {
    return route;
  }
  return "main";
}

function reportUiError(context: string, error: unknown): void {
  console.error(context, error);
}

function parsePresetAction(action: string): PresetKey | null {
  const key = action.startsWith("open-preset:")
    ? action.slice("open-preset:".length)
    : "";
  switch (key) {
    case "work":
    case "night":
    case "sleep":
    case "noon":
    case "custom_1":
    case "custom_2":
      return key;
    default:
      return null;
  }
}

export function App() {
  const bridge = useMemo(() => new TauriDisplayBridge(), []);
  const snapshot = useDisplayBridge(bridge);
  const [route] = useState<DesktopRoute>(routeFromLocation);

  useEffect(
    () => () => {
      bridge.dispose();
    },
    [bridge],
  );

  useEffect(() => {
    document.documentElement.dataset.theme = snapshot.theme;
    document.documentElement.lang = snapshot.locale;
  }, [snapshot.locale, snapshot.theme]);

  return (
    <I18nProvider locale={snapshot.locale}>
      <div
        className={`luna-desktop-root${
          route === "settings" ? " luna-desktop-settings" : ""
        }${route === "hud" ? " luna-desktop-hud" : ""}`}
        data-theme={snapshot.theme}
      >
        {route === "settings" ? (
          <SettingsShell bridge={bridge} />
        ) : route === "hud" ? (
          <HudShell bridge={bridge} />
        ) : (
          <MainShell bridge={bridge} />
        )}
      </div>
    </I18nProvider>
  );
}

function MainShell({ bridge }: { bridge: TauriDisplayBridge }) {
  const openSettings = () => {
    void invoke("open_settings_window").catch((error: unknown) =>
      reportUiError("Failed to open settings window", error),
    );
  };

  const openDialog = (action: string) => {
    void invoke("open_settings_dialog", { action }).catch((error: unknown) =>
      reportUiError(`Failed to open settings dialog: ${action}`, error),
    );
  };

  return (
    <MainPanel
      bridge={bridge}
      onOpenSettings={openSettings}
      onOpenPresets={(key) => openDialog(`open-preset:${key ?? "work"}`)}
      onOpenUpdate={() => openDialog("check-update")}
    />
  );
}

function SettingsShell({ bridge }: { bridge: TauriDisplayBridge }) {
  const [presetOpen, setPresetOpen] = useState(false);
  const [presetKey, setPresetKey] = useState<PresetKey>("work");
  const [updateOpen, setUpdateOpen] = useState(false);
  const [feedbackOpen, setFeedbackOpen] = useState(false);
  const [sponsorOpen, setSponsorOpen] = useState(false);
  const [hideHostOnClose, setHideHostOnClose] = useState(false);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<ActionEventPayload>("luna://action", (event) => {
      if (disposed) {
        return;
      }
      const { action, hideHostOnClose: hideHost } = event.payload;
      const requestedPreset = parsePresetAction(action);
      const isDialogAction =
        requestedPreset !== null ||
        action === "check-update" ||
        action === "open-feedback" ||
        action === "open-sponsor";
      if (isDialogAction) {
        setPresetOpen(false);
        setUpdateOpen(false);
        setFeedbackOpen(false);
        setSponsorOpen(false);
      }
      if (requestedPreset !== null) {
        setHideHostOnClose(hideHost);
        setPresetKey(requestedPreset);
        setPresetOpen(true);
        return;
      }
      switch (action) {
        case "check-update":
          setHideHostOnClose(hideHost);
          setUpdateOpen(true);
          void bridge.checkForUpdate().catch((error: unknown) =>
            reportUiError("Desktop update check failed", error),
          );
          break;
        case "open-feedback":
          setHideHostOnClose(hideHost);
          setFeedbackOpen(true);
          break;
        case "open-sponsor":
          setHideHostOnClose(hideHost);
          setSponsorOpen(true);
          break;
        default:
          break;
      }
    })
      .then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlisten = stop;
        }
      })
      .catch((error: unknown) =>
        reportUiError("Failed to listen for settings dialogs", error),
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [bridge]);

  const hideSettingsWindow = useCallback(() => {
    void invoke("close_window").catch((error: unknown) =>
      reportUiError("Failed to hide settings window", error),
    );
  }, []);

  const cancelResidualPresetPreview = useCallback(async () => {
    if (!presetOpen) {
      return;
    }
    try {
      await bridge.cancelPresetPreview();
    } catch (error) {
      reportUiError("Failed to cancel residual preset preview", error);
    }
  }, [bridge, presetOpen]);

  const closeSettings = useCallback(() => {
    void cancelResidualPresetPreview().then(hideSettingsWindow);
  }, [cancelResidualPresetPreview, hideSettingsWindow]);

  const dismissDialog = useCallback(() => {
    const shouldHide = hideHostOnClose;
    setPresetOpen(false);
    setUpdateOpen(false);
    setFeedbackOpen(false);
    setSponsorOpen(false);
    if (shouldHide) {
      setHideHostOnClose(false);
      void cancelResidualPresetPreview().then(hideSettingsWindow);
    }
  }, [
    cancelResidualPresetPreview,
    hideHostOnClose,
    hideSettingsWindow,
  ]);

  const anyStandaloneDialogOpen =
    hideHostOnClose && (presetOpen || updateOpen || feedbackOpen || sponsorOpen);

  return (
    <div
      className={
        anyStandaloneDialogOpen ? "luna-desktop-standalone-dialog" : undefined
      }
    >
      <SettingsDialog
        bridge={bridge}
        open={!anyStandaloneDialogOpen}
        onClose={closeSettings}
        onOpenFeedback={() => {
          setHideHostOnClose(false);
          setFeedbackOpen(true);
        }}
        onOpenSponsor={() => {
          setHideHostOnClose(false);
          setSponsorOpen(true);
        }}
        onOpenUpdate={() => {
          setHideHostOnClose(false);
          setUpdateOpen(true);
        }}
      />
      <PresetDialog
        bridge={bridge}
        open={presetOpen}
        initialKey={presetKey}
        onClose={dismissDialog}
      />
      <UpgradeDialog
        bridge={bridge}
        open={updateOpen}
        onClose={dismissDialog}
      />
      <FeedbackDialog
        bridge={bridge}
        open={feedbackOpen}
        onClose={dismissDialog}
      />
      <SponsorDialog
        bridge={bridge}
        open={sponsorOpen}
        onClose={dismissDialog}
      />
    </div>
  );
}

function HudShell({ bridge }: { bridge: TauriDisplayBridge }) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const [notice, setNotice] = useState<HudNoticePayload | null>(null);
  const dismissTimer = useRef<number | null>(null);

  const dismiss = useCallback(() => {
    if (dismissTimer.current !== null) {
      window.clearTimeout(dismissTimer.current);
      dismissTimer.current = null;
    }
    setNotice(null);
    void invoke("hide_window_by_label", { label: "hud" }).catch(
      (error: unknown) => reportUiError("Failed to hide HUD window", error),
    );
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<HudNoticePayload>("luna://hud-notice", (event) => {
      if (disposed) {
        return;
      }
      setNotice(event.payload);
      if (dismissTimer.current !== null) {
        window.clearTimeout(dismissTimer.current);
      }
      dismissTimer.current = window.setTimeout(dismiss, 12_000);
    })
      .then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlisten = stop;
        }
      })
      .catch((error: unknown) =>
        reportUiError("Failed to listen for HUD notices", error),
      );
    return () => {
      disposed = true;
      unlisten?.();
      if (dismissTimer.current !== null) {
        window.clearTimeout(dismissTimer.current);
      }
    };
  }, [dismiss]);

  return (
    <LuminaryHud
      title={notice?.title ?? ""}
      subtitle={notice?.subtitle}
      icon={notice?.icon}
      theme={snapshot.theme}
      visible={notice !== null}
      dismissLabel={t("btn_cancel")}
      onDismiss={dismiss}
    />
  );
}
