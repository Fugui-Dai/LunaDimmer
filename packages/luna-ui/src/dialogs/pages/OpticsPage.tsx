import { useId, useState } from "react";
import { useI18n } from "@luna/i18n";

import type {
  CircadianMode,
  DisplayBridge,
} from "../../bridge";
import {
  MacInsetCard,
  MacSegmentedControl,
  MacSettingRow,
  MacSwitch,
} from "../../components/MacControls";
import { useDisplayBridge } from "../../useDisplayBridge";

export interface OpticsPageProps {
  bridge: DisplayBridge;
}

function hoursToTime(value: number): string {
  const normalized = ((Number.isFinite(value) ? value : 0) % 24 + 24) % 24;
  const totalMinutes = Math.round(normalized * 60) % 1440;
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}`;
}

function timeToHours(value: string): number {
  const [hours = "0", minutes = "0"] = value.split(":");
  return Number(hours) + Number(minutes) / 60;
}

export function OpticsPage({ bridge }: OpticsPageProps) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const settings = snapshot.settings;
  const [error, setError] = useState("");
  const circadianPanelId = useId();

  const save = (patch: Parameters<DisplayBridge["saveSettings"]>[0]) => {
    setError("");
    void bridge.saveSettings(patch).catch((reason: unknown) => {
      setError(reason instanceof Error ? reason.message : String(reason));
    });
  };

  const updateSchedule = (wake: number, sleep: number) => {
    const dayLength = ((sleep - wake) % 24 + 24) % 24;
    if (dayLength < 0.5) {
      setError(t("circadian_schedule_sub"));
      return;
    }
    save({
      circadianWakeHour: wake,
      circadianSleepHour: sleep,
    });
  };

  return (
    <div className="luna-settings-page">
      <MacInsetCard label={t("hw_channel")}>
        <MacSettingRow
          title={t("hw_channel")}
          description={t("hw_sub")}
          last
        >
          <span
            className={`luna-status-badge ${
              snapshot.hardwareAvailable ? "is-ready" : "is-fallback"
            }`}
          >
            {t(snapshot.hardwareAvailable ? "hw_ready" : "hw_soft")}
          </span>
        </MacSettingRow>
      </MacInsetCard>

      {snapshot.hdrActive ? (
        <div className="luna-warning-banner" role="note">
          <span aria-hidden="true">HDR</span>
          {t("hdr_warning")}
        </div>
      ) : null}

      <MacInsetCard label={t("optics_group")}>
        <MacSettingRow
          title={t("stealth_wake")}
          description={t("stealth_wake_sub")}
        >
          <MacSwitch
            checked={settings.smoothWake}
            label={t("stealth_wake")}
            onChange={(smoothWake) => save({ smoothWake })}
          />
        </MacSettingRow>

        <div className="luna-setting-expandable">
          <MacSettingRow
            title={t("circadian_auto")}
            description={t("circadian_auto_sub")}
          >
            <MacSwitch
              checked={settings.circadianEnabled}
              label={t("circadian_auto")}
              onChange={(circadianEnabled) =>
                save({ circadianEnabled })
              }
            />
          </MacSettingRow>
          <div
            id={circadianPanelId}
            className={`luna-circadian-grid${
              settings.circadianEnabled ? " is-expanded" : ""
            }`}
            aria-hidden={!settings.circadianEnabled}
          >
            <div className="luna-circadian-inner">
              <MacSettingRow
                title={t("circadian_mode")}
                description={t("circadian_mode_sub")}
              >
                <MacSegmentedControl<CircadianMode>
                  className="is-circadian-mode"
                  ariaLabel={t("circadian_mode")}
                  value={settings.circadianMode}
                  onChange={(circadianMode) => save({ circadianMode })}
                  options={[
                    { value: "both", label: t("circadian_mode_both") },
                    {
                      value: "warmth_only",
                      label: t("circadian_mode_warmth"),
                    },
                  ]}
                />
              </MacSettingRow>
              <MacSettingRow
                title={t("circadian_schedule")}
                description={t("circadian_schedule_sub")}
              >
                <div className="luna-time-window">
                  <label>
                    <span>{t("circadian_wake_time")}</span>
                    <input
                      type="time"
                      step="300"
                      value={hoursToTime(settings.circadianWakeHour)}
                      onChange={(event) =>
                        updateSchedule(
                          timeToHours(event.target.value),
                          settings.circadianSleepHour,
                        )
                      }
                    />
                  </label>
                  <span className="luna-time-arrow" aria-hidden="true">
                    →
                  </span>
                  <label>
                    <span>{t("circadian_sleep_time")}</span>
                    <input
                      type="time"
                      step="300"
                      value={hoursToTime(settings.circadianSleepHour)}
                      onChange={(event) =>
                        updateSchedule(
                          settings.circadianWakeHour,
                          timeToHours(event.target.value),
                        )
                      }
                    />
                  </label>
                </div>
              </MacSettingRow>
            </div>
          </div>
        </div>

        <MacSettingRow
          title={t("eyecare_2020")}
          description={t("eyecare_2020_sub")}
        >
          <MacSwitch
            checked={settings.eyecareEnabled}
            label={t("eyecare_2020")}
            onChange={(eyecareEnabled) => save({ eyecareEnabled })}
          />
        </MacSettingRow>
        <MacSettingRow
          title={t("app_exclusion")}
          description={t("app_exclusion_sub")}
          last
        >
          <MacSwitch
            checked={settings.appExclusionEnabled}
            label={t("app_exclusion")}
            onChange={(appExclusionEnabled) =>
              save({ appExclusionEnabled })
            }
          />
        </MacSettingRow>
      </MacInsetCard>

      {error ? (
        <div className="luna-inline-feedback is-error" role="alert">
          {error}
        </div>
      ) : null}
    </div>
  );
}
