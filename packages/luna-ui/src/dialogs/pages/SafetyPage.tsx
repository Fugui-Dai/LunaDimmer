import { useEffect, useRef, useState } from "react";
import { useI18n } from "@luna/i18n";

import type { DisplayBridge } from "../../bridge";
import {
  MacConfirmDialog,
  MacInsetCard,
  MacSettingRow,
} from "../../components/MacControls";

export interface SafetyPageProps {
  bridge: DisplayBridge;
  onOpenFeedback: () => void;
  onOpenSponsor: () => void;
}

export function SafetyPage({
  bridge,
  onOpenFeedback,
  onOpenSponsor,
}: SafetyPageProps) {
  const { t } = useI18n();
  const [confirmReset, setConfirmReset] = useState(false);
  const [status, setStatus] = useState("");
  const [diagCopied, setDiagCopied] = useState(false);
  const [error, setError] = useState("");
  const diagTimerRef = useRef<number | null>(null);

  useEffect(
    () => () => {
      if (diagTimerRef.current !== null) {
        window.clearTimeout(diagTimerRef.current);
      }
    },
    [],
  );

  const copyDiagnostics = () => {
    setError("");
    void bridge
      .copyDiagnostics()
      .then(() => {
        setStatus(t("diag_copied"));
        setDiagCopied(true);
        if (diagTimerRef.current !== null) {
          window.clearTimeout(diagTimerRef.current);
        }
        diagTimerRef.current = window.setTimeout(() => {
          setDiagCopied(false);
          diagTimerRef.current = null;
        }, 2200);
      })
      .catch((reason: unknown) => {
        setError(reason instanceof Error ? reason.message : String(reason));
      });
  };

  const restoreDefaults = () => {
    setConfirmReset(false);
    setError("");
    void bridge
      .resetFactoryDefaults()
      .then(() => setStatus(t("reset_done_toast")))
      .catch((reason: unknown) => {
        setError(reason instanceof Error ? reason.message : String(reason));
      });
  };

  return (
    <div className="luna-settings-page">
      <MacInsetCard className="luna-safety-card" label={t("safety_title")}>
        <div className="luna-safety-badge">🛡️ {t("safety_title")}</div>
        <p>{t("safety_note")}</p>
      </MacInsetCard>

      <MacInsetCard label={t("feedback_title")}>
        <MacSettingRow
          title={t("feedback_title")}
          description={t("feedback_sub")}
        >
          <button
            className="luna-button is-compact is-feedback"
            type="button"
            onClick={onOpenFeedback}
          >
            {t("btn_open_feedback")}
          </button>
        </MacSettingRow>
        <MacSettingRow
          title={t("diag_export_title")}
          description={t("diag_export_sub")}
        >
          <button
            className="luna-button is-compact is-secondary"
            type="button"
            onClick={copyDiagnostics}
          >
            {diagCopied ? t("diag_copied") : t("diag_export_btn")}
          </button>
        </MacSettingRow>
        <MacSettingRow
          title={t("sponsor_pref_title")}
          description={t("sponsor_pref_sub")}
          last
        >
          <button
            className="luna-button is-compact is-sponsor"
            type="button"
            onClick={onOpenSponsor}
          >
            {t("btn_open_sponsor")}
          </button>
        </MacSettingRow>
      </MacInsetCard>

      <MacInsetCard label={t("btn_restore_defaults")}>
        <MacSettingRow
          title={t("btn_restore_defaults")}
          description={t("reset_restore_sub")}
          tone="danger"
          last
        >
          <button
            className="luna-button is-compact is-destructive"
            type="button"
            onClick={() => setConfirmReset(true)}
          >
            {t("btn_restore_defaults")}
          </button>
        </MacSettingRow>
      </MacInsetCard>

      {status ? (
        <div className="luna-inline-feedback is-success" role="status">
          {status}
        </div>
      ) : null}
      {error ? (
        <div className="luna-inline-feedback is-error" role="alert">
          {error}
        </div>
      ) : null}

      <MacConfirmDialog
        open={confirmReset}
        title={t("reset_confirm_title")}
        description={t("reset_confirm_desc")}
        details={[
          t("reset_confirm_bullet_hotkeys"),
          t("reset_confirm_bullet_presets"),
          t("reset_confirm_bullet_prefs"),
          t("reset_confirm_bullet_theme"),
        ]}
        confirmLabel={t("reset_confirm_ok")}
        cancelLabel={t("reset_confirm_cancel")}
        destructive
        onConfirm={restoreDefaults}
        onCancel={() => setConfirmReset(false)}
      />
    </div>
  );
}
