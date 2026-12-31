import { useEffect, useState } from "react";
import { useI18n } from "@luna/i18n";

import type { DisplayBridge } from "../bridge";
import { useDisplayBridge } from "../useDisplayBridge";

export interface UpgradeDialogProps {
  bridge: DisplayBridge;
  open: boolean;
  onClose: () => void;
}

function formatMegabytes(bytes: number | undefined): string | null {
  if (bytes === undefined || !Number.isFinite(bytes)) {
    return null;
  }
  return (bytes / (1024 * 1024)).toFixed(1);
}

export function UpgradeDialog({
  bridge,
  open,
  onClose,
}: UpgradeDialogProps) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const update = snapshot.update;
  const [error, setError] = useState("");
  const [autoRestartEnabled, setAutoRestartEnabled] = useState(true);
  const progress = Math.max(0, Math.min(100, update.progress ?? 0));
  const downloaded = formatMegabytes(update.downloadedBytes);
  const total = formatMegabytes(update.totalBytes);
  const speed = formatMegabytes(update.bytesPerSec);
  const transferParts: string[] = [];
  if (downloaded !== null && total !== null) {
    transferParts.push(`${downloaded} / ${total} MB`);
  }
  if (speed !== null) {
    transferParts.push(`${speed} MB/s`);
  }
  const transferDetail = transferParts.join(" · ");
  const versionTransition = update.latestVersion
    ? `v${update.currentVersion} ➔ v${update.latestVersion}${
        update.releaseDate ? ` (${update.releaseDate})` : ""
      }`
    : `v${update.currentVersion}`;

  useEffect(() => {
    if (!open || update.status !== "ready") {
      setAutoRestartEnabled(true);
    }
  }, [open, update.status]);

  useEffect(() => {
    if (!open || update.status !== "ready" || !autoRestartEnabled) {
      return undefined;
    }
    const timer = window.setTimeout(() => {
      setError("");
      void bridge.applyUpdateAndRestart().catch((reason: unknown) => {
        setError(reason instanceof Error ? reason.message : String(reason));
      });
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [autoRestartEnabled, bridge, open, update.status]);

  if (!open) {
    return null;
  }

  const reportError = (reason: unknown) => {
    setError(reason instanceof Error ? reason.message : String(reason));
  };

  const execute = (
    operation: Promise<unknown>,
    closeAfter = false,
  ) => {
    setError("");
    void operation
      .then(() => {
        if (closeAfter) {
          onClose();
        }
      })
      .catch(reportError);
  };

  const requestClose = () => {
    setAutoRestartEnabled(false);
    if (update.status === "downloading") {
      void bridge.cancelUpdate().catch(reportError).then(onClose);
      return;
    }
    onClose();
  };

  const statusText =
    update.status === "checking"
      ? t("checking_update")
      : update.status === "latest"
        ? t("update_latest")
        : update.status === "downloading"
          ? t("dl_downloading")
          : update.status === "ready"
            ? t("dl_complete")
            : update.status === "error"
              ? t("dl_failed")
              : t("update_available");

  return (
    <div
      className="luna-modal-backdrop"
      data-theme={snapshot.theme}
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) {
          requestClose();
        }
      }}
    >
      <section
        className="luna-upgrade-dialog luna-theme-root"
        data-theme={snapshot.theme}
        role="dialog"
        aria-modal="true"
        aria-label={t("update_available")}
      >
        <button
          className="luna-upgrade-close"
          type="button"
          aria-label={t("pref_close")}
          title={t("pref_close")}
          onClick={requestClose}
        >
          ×
        </button>
        <header className="luna-upgrade-header" data-tauri-drag-region>
          <span className="luna-upgrade-rocket" aria-hidden="true" data-tauri-drag-region>
            🚀
          </span>
          <h1 data-tauri-drag-region>{versionTransition}</h1>
        </header>

        <div className="luna-release-notes luna-scroll-hidden">
          <h2>{t("update_notes_title")}</h2>
          <p>{update.releaseNotes || t("update_default_changelog")}</p>
        </div>

        {update.status === "downloading" || update.status === "ready" ? (
          <div className="luna-progress-wrap" role="status">
            <div className="luna-progress-track">
              <div
                className="luna-progress-fill"
                style={{ transform: `scaleX(${progress / 100})` }}
              />
            </div>
            <div className="luna-progress-meta">
              <span>{statusText}</span>
              {transferDetail ? (
                <span className="luna-progress-detail">{transferDetail}</span>
              ) : null}
              <strong>{Math.round(progress)}%</strong>
            </div>
          </div>
        ) : (
          <div className="luna-update-status" role="status">
            {statusText}
          </div>
        )}

        {error || update.error ? (
          <div className="luna-inline-feedback is-error" role="alert">
            {error || update.error}
          </div>
        ) : null}

        <footer className="luna-dialog-actions luna-upgrade-actions">
          <div className="luna-upgrade-secondary-actions">
            {update.status === "downloading" ? (
              <button
                className="luna-button is-secondary"
                type="button"
                onClick={() => execute(bridge.cancelUpdate())}
              >
                {t("btn_cancel_update")}
              </button>
            ) : update.status === "ready" && autoRestartEnabled ? (
              <button
                className="luna-button is-secondary"
                type="button"
                onClick={() => setAutoRestartEnabled(false)}
              >
                {t("btn_cancel_update")}
              </button>
            ) : (
              <button
                className="luna-button is-secondary"
                type="button"
                onClick={requestClose}
              >
                {t("btn_remind_later")}
              </button>
            )}
            <button
              className="luna-button is-secondary"
              type="button"
              onClick={() =>
                execute(bridge.openUpdateDownload(update.downloadUrl))
              }
            >
              {t("btn_browser_download")}
            </button>
          </div>
          {update.status === "checking" ? (
            <button className="luna-button is-primary" type="button" disabled>
              {t("connecting_server")}
            </button>
          ) : update.status === "available" || update.status === "idle" ? (
            <button
              className="luna-button is-primary"
              type="button"
              onClick={() =>
                execute(
                  update.status === "available"
                    ? bridge.downloadUpdate()
                    : bridge.checkForUpdate(),
                )
              }
            >
              {t(
                update.status === "available"
                  ? "btn_auto_update"
                  : "btn_check_update",
              )}
            </button>
          ) : update.status === "ready" && !autoRestartEnabled ? (
            <button
              className="luna-button is-primary"
              type="button"
              onClick={() => execute(bridge.applyUpdateAndRestart())}
            >
              {t("btn_auto_update")}
            </button>
          ) : update.status === "error" ? (
            <button
              className="luna-button is-primary"
              type="button"
              onClick={() => execute(bridge.checkForUpdate())}
            >
              {t("btn_check_update")}
            </button>
          ) : null}
        </footer>
      </section>
    </div>
  );
}
