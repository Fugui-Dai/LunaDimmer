import { useEffect, useMemo, useRef, useState } from "react";
import { I18nProvider, useI18n } from "@luna/i18n";
import {
  FeedbackDialog,
  MainPanel,
  PresetDialog,
  SettingsDialog,
  SponsorDialog,
  UpgradeDialog,
  useDisplayBridge,
  type DisplayBridge,
  type DisplaySnapshot,
  type PresetKey,
} from "@luna/ui";

import { WebSimulatorBridge } from "./webBridge";

type WindowAction = "minimize" | "close" | "toggle";

export function App() {
  const bridge = useMemo(() => new WebSimulatorBridge(), []);
  const snapshot = useDisplayBridge(bridge);
  const autoChecked = useRef(false);

  useEffect(() => {
    if (autoChecked.current) {
      return;
    }
    autoChecked.current = true;
    void bridge.checkForUpdate().catch((error: unknown) => {
      console.warn("Automatic release probe failed", error);
    });
  }, [bridge]);

  return (
    <I18nProvider locale={snapshot.locale}>
      <WebShell bridge={bridge} snapshot={snapshot} />
    </I18nProvider>
  );
}

function WebShell({
  bridge,
  snapshot,
}: {
  bridge: DisplayBridge;
  snapshot: DisplaySnapshot;
}) {
  const { t } = useI18n();
  const [panelVisible, setPanelVisible] = useState(true);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [presetOpen, setPresetOpen] = useState(false);
  const [presetKey, setPresetKey] = useState<PresetKey>("work");
  const [feedbackOpen, setFeedbackOpen] = useState(false);
  const [sponsorOpen, setSponsorOpen] = useState(false);
  const [upgradeOpen, setUpgradeOpen] = useState(false);

  useEffect(() => {
    const handleWindowAction = (event: Event) => {
      const action = (event as CustomEvent<WindowAction>).detail;
      if (action === "minimize" || action === "close") {
        setPanelVisible(false);
      } else if (action === "toggle") {
        setPanelVisible((current) => !current);
      }
    };
    window.addEventListener("luna-web-window-action", handleWindowAction);
    return () =>
      window.removeEventListener("luna-web-window-action", handleWindowAction);
  }, []);

  const toggleLocale = () => {
    void bridge
      .setLocale(snapshot.locale === "zh-CN" ? "en-US" : "zh-CN")
      .catch((error: unknown) => console.error("Locale switch failed", error));
  };

  const checkUpdate = () => {
    setUpgradeOpen(true);
    void bridge.checkForUpdate().catch((error: unknown) => {
      console.warn("Manual release probe failed", error);
    });
  };

  return (
    <div className="luna-web-shell" data-theme={snapshot.theme}>
      <header className="luna-web-header">
        <div className="luna-web-brand">
          <span className="luna-web-mark" aria-hidden="true">
            ☾
          </span>
          <div>
            <h1>{t("app_title")}</h1>
            <p>
              {t("current_version")} v{snapshot.update.currentVersion}
            </p>
          </div>
        </div>
        <div className="luna-web-header-actions">
          <button
            className="luna-web-language"
            type="button"
            onClick={toggleLocale}
          >
            {snapshot.locale === "zh-CN" ? t("lang_en") : t("lang_zh")}
          </button>
          <button
            className="luna-web-update-button"
            type="button"
            onClick={checkUpdate}
          >
            {snapshot.update.status === "available"
              ? t("btn_update_now")
              : t("btn_check_update")}
          </button>
        </div>
      </header>

      <main className="luna-web-stage">
        <section className="luna-web-panel-column">
          {panelVisible ? (
            <MainPanel
              bridge={bridge}
              onOpenSettings={() => setSettingsOpen(true)}
              onOpenPresets={(key) => {
                setPresetKey(key ?? "work");
                setPresetOpen(true);
              }}
              onOpenUpdate={() => setUpgradeOpen(true)}
            />
          ) : (
            <div className="luna-web-panel-hidden">
              <button
                className="luna-web-reopen"
                type="button"
                onClick={() => setPanelVisible(true)}
              >
                {t("tray_show")}
              </button>
            </div>
          )}
        </section>
        <OpticalTelemetry snapshot={snapshot} onCheckUpdate={checkUpdate} />
      </main>

      <SettingsDialog
        bridge={bridge}
        open={settingsOpen}
        onClose={() => setSettingsOpen(false)}
        onOpenFeedback={() => setFeedbackOpen(true)}
        onOpenSponsor={() => setSponsorOpen(true)}
        onOpenUpdate={() => setUpgradeOpen(true)}
      />
      <PresetDialog
        bridge={bridge}
        open={presetOpen}
        initialKey={presetKey}
        onClose={() => setPresetOpen(false)}
      />
      <UpgradeDialog
        bridge={bridge}
        open={upgradeOpen}
        onClose={() => setUpgradeOpen(false)}
      />
      <FeedbackDialog
        bridge={bridge}
        open={feedbackOpen}
        onClose={() => setFeedbackOpen(false)}
      />
      <SponsorDialog
        bridge={bridge}
        open={sponsorOpen}
        onClose={() => setSponsorOpen(false)}
      />
    </div>
  );
}

function OpticalTelemetry({
  snapshot,
  onCheckUpdate,
}: {
  snapshot: DisplaySnapshot;
  onCheckUpdate: () => void;
}) {
  const { t } = useI18n();
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) {
      return undefined;
    }

    const draw = () => {
      const bounds = canvas.getBoundingClientRect();
      const width = Math.max(260, bounds.width);
      const height = Math.max(220, bounds.height);
      const ratio = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(height * ratio);
      const context = canvas.getContext("2d");
      if (!context) {
        return;
      }
      context.setTransform(ratio, 0, 0, ratio, 0, 0);
      drawTelemetry(context, width, height, snapshot);
    };

    draw();
    const observer = new ResizeObserver(draw);
    observer.observe(canvas);
    return () => observer.disconnect();
  }, [snapshot]);

  return (
    <aside className="luna-web-telemetry" aria-label={t("hw_channel")}>
      <div className="luna-web-telemetry-head">
        <div>
          <span className="luna-web-kicker">Gamma · RGB</span>
          <h2>{t("preset_dlg_preview")}</h2>
        </div>
        <span className="luna-web-update-button" aria-hidden="true">
          {snapshot.hardwareAvailable ? t("hw_ready") : t("hw_soft")}
        </span>
      </div>

      <canvas
        ref={canvasRef}
        className="luna-web-curve"
        role="img"
        aria-label={t("warmth")}
      />

      <div className="luna-web-metrics">
        <div className="luna-web-metric">
          <span>{t("brightness")}</span>
          <strong>{snapshot.brightness}%</strong>
        </div>
        <div className="luna-web-metric">
          <span>{t("warmth")}</span>
          <strong>{snapshot.warmth}%</strong>
        </div>
        <div className="luna-web-metric">
          <span>{t("display_sync")}</span>
          <strong>{snapshot.displayCount}</strong>
        </div>
      </div>

      <div className="luna-web-download">
        <div className="luna-web-download-copy">
          <strong>{t("update_available")}</strong>
          <span>
            v
            {snapshot.update.latestVersion ??
              snapshot.update.currentVersion}
          </span>
        </div>
        <button
          className="luna-web-update-button"
          type="button"
          onClick={onCheckUpdate}
        >
          {t("btn_check_update")}
        </button>
      </div>
    </aside>
  );
}

function drawTelemetry(
  context: CanvasRenderingContext2D,
  width: number,
  height: number,
  snapshot: DisplaySnapshot,
): void {
  const light = snapshot.theme === "light";
  const padding = { left: 44, right: 22, top: 26, bottom: 38 };
  const plotWidth = width - padding.left - padding.right;
  const plotHeight = height - padding.top - padding.bottom;
  context.clearRect(0, 0, width, height);

  context.strokeStyle = light
    ? "rgba(32, 44, 66, 0.10)"
    : "rgba(255, 255, 255, 0.09)";
  context.lineWidth = 1;
  for (let step = 0; step <= 4; step += 1) {
    const x = padding.left + (plotWidth * step) / 4;
    const y = padding.top + (plotHeight * step) / 4;
    context.beginPath();
    context.moveTo(x, padding.top);
    context.lineTo(x, padding.top + plotHeight);
    context.stroke();
    context.beginPath();
    context.moveTo(padding.left, y);
    context.lineTo(padding.left + plotWidth, y);
    context.stroke();
  }

  context.strokeStyle = light
    ? "rgba(32, 44, 66, 0.26)"
    : "rgba(255, 255, 255, 0.24)";
  context.beginPath();
  context.moveTo(padding.left, padding.top + plotHeight);
  context.lineTo(padding.left + plotWidth, padding.top + plotHeight);
  context.moveTo(padding.left, padding.top);
  context.lineTo(padding.left, padding.top + plotHeight);
  context.stroke();

  const warmth = snapshot.warmth / 100;
  const brightnessLift =
    0.8 + 0.2 * Math.pow(Math.min(1, snapshot.brightness / 100), 1.15);
  const channels = [
    {
      color: "#ff5f57",
      label: "R",
      factor: Math.max(0.82, 1 - warmth * 0.08),
      gamma: 1 + warmth * 0.16,
    },
    {
      color: "#43c96b",
      label: "G",
      factor: Math.max(0.65, 1 - warmth * 0.24),
      gamma: 1 + warmth * 0.32,
    },
    {
      color: "#4d8dff",
      label: "B",
      factor: Math.max(0.35, 1 - warmth * 0.57),
      gamma: 1 + warmth * 0.5,
    },
  ];
  const depth = snapshot.enhanced2x ? 0.82 : 1;

  for (const channel of channels) {
    context.strokeStyle = channel.color;
    context.lineWidth = 2.5;
    context.beginPath();
    for (let sample = 0; sample <= 80; sample += 1) {
      const input = sample / 80;
      const output = Math.min(
        1,
        Math.pow(input, channel.gamma) *
          channel.factor *
          brightnessLift *
          depth,
      );
      const x = padding.left + input * plotWidth;
      const y = padding.top + (1 - output) * plotHeight;
      if (sample === 0) {
        context.moveTo(x, y);
      } else {
        context.lineTo(x, y);
      }
    }
    context.stroke();

    context.fillStyle = channel.color;
    context.font = '600 11px "Segoe UI", sans-serif';
    const endpoint = Math.min(
      1,
      channel.factor * brightnessLift * depth,
    );
    const labelWidth = context.measureText(channel.label).width;
    context.fillText(
      channel.label,
      padding.left + plotWidth - labelWidth - 2,
      padding.top + (1 - endpoint) * plotHeight - 4,
    );
  }

  context.fillStyle = light ? "#6e7a8f" : "#8895aa";
  context.font = '600 10px "Segoe UI", sans-serif';
  context.fillText("OUTPUT", 10, padding.top + 4);
  context.fillText(
    "INPUT 0→255",
    padding.left,
    height - 12,
  );
  context.fillText(
    `${snapshot.brightness}% · ${snapshot.warmth}%`,
    padding.left + plotWidth - 74,
    height - 12,
  );
}
