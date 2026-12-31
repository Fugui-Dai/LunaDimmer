import { useMemo } from "react";
import { useI18n, type I18nKey } from "@luna/i18n";

import type { DisplayBridge } from "../bridge";
import { TrafficLightGlyph } from "../components/TrafficLights";
import { useDisplayBridge } from "../useDisplayBridge";

export interface SponsorDialogProps {
  bridge: DisplayBridge;
  open: boolean;
  onClose: () => void;
}

type SponsorPeriod =
  | "morning"
  | "noon"
  | "afternoon"
  | "evening"
  | "midnight";

const PERIOD_KEYS: Record<
  SponsorPeriod,
  {
    title: I18nKey;
    paragraphs: readonly [I18nKey, I18nKey, I18nKey];
    close: I18nKey;
    accent: string;
  }
> = {
  morning: {
    title: "sponsor_title_morning",
    paragraphs: [
      "sponsor_letter_morning_p1",
      "sponsor_letter_morning_p2",
      "sponsor_letter_morning_p3",
    ],
    close: "btn_sponsor_close_morning",
    accent: "morning",
  },
  noon: {
    title: "sponsor_title_noon",
    paragraphs: [
      "sponsor_letter_noon_p1",
      "sponsor_letter_noon_p2",
      "sponsor_letter_noon_p3",
    ],
    close: "btn_sponsor_close_noon",
    accent: "noon",
  },
  afternoon: {
    title: "sponsor_title_afternoon",
    paragraphs: [
      "sponsor_letter_afternoon_p1",
      "sponsor_letter_afternoon_p2",
      "sponsor_letter_afternoon_p3",
    ],
    close: "btn_sponsor_close_afternoon",
    accent: "afternoon",
  },
  evening: {
    title: "sponsor_title_evening",
    paragraphs: [
      "sponsor_letter_evening_p1",
      "sponsor_letter_evening_p2",
      "sponsor_letter_evening_p3",
    ],
    close: "btn_sponsor_close_evening",
    accent: "evening",
  },
  midnight: {
    title: "sponsor_title_midnight",
    paragraphs: [
      "sponsor_letter_midnight_p1",
      "sponsor_letter_midnight_p2",
      "sponsor_letter_midnight_p3",
    ],
    close: "btn_sponsor_close_midnight",
    accent: "midnight",
  },
};

function currentPeriod(): SponsorPeriod {
  const now = new Date();
  const minutes = now.getHours() * 60 + now.getMinutes();
  if (minutes >= 360 && minutes < 690) {
    return "morning";
  }
  if (minutes >= 690 && minutes < 840) {
    return "noon";
  }
  if (minutes >= 840 && minutes < 1110) {
    return "afternoon";
  }
  if (minutes >= 1110 && minutes < 1410) {
    return "evening";
  }
  return "midnight";
}

export function SponsorDialog({
  bridge,
  open,
  onClose,
}: SponsorDialogProps) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const period = useMemo(currentPeriod, [open]);
  const copy = PERIOD_KEYS[period];

  if (!open) {
    return null;
  }

  return (
    <div
      className="luna-modal-backdrop"
      data-theme={snapshot.theme}
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) {
          onClose();
        }
      }}
    >
      <article
        className={`luna-sponsor-note is-${copy.accent} luna-theme-root`}
        data-theme={snapshot.theme}
        role="dialog"
        aria-modal="true"
        aria-label={t(copy.title)}
      >
        <div className="luna-sponsor-paper-glow" aria-hidden="true" />
        <header data-tauri-drag-region>
          <h1 data-tauri-drag-region>{t(copy.title)}</h1>
          <div className="luna-feedback-lights">
            <button
              className="luna-traffic-light is-minimize"
              type="button"
              aria-label={t("min_tooltip")}
              title={t("min_tooltip")}
              onClick={() => {
                void bridge.minimizeWindow().catch((reason: unknown) => {
                  console.error("Failed to minimize sponsor dialog", reason);
                });
              }}
            >
              <TrafficLightGlyph kind="minimize" />
            </button>
            <button
              className="luna-traffic-light is-close"
              type="button"
              aria-label={t("btn_cancel")}
              title={t("btn_cancel")}
              onClick={onClose}
            >
              <TrafficLightGlyph kind="close" />
            </button>
          </div>
        </header>
        <div className="luna-sponsor-letter">
          {copy.paragraphs.map((key) => (
            <p key={key}>{t(key)}</p>
          ))}
        </div>
        <button
          className="luna-button is-primary luna-sponsor-confirm"
          type="button"
          onClick={onClose}
        >
          {t(copy.close)}
        </button>
      </article>
    </div>
  );
}
