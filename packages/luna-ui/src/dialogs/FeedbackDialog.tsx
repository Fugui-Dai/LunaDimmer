import {
  useEffect,
  useRef,
  useState,
  type FormEvent,
} from "react";
import { useI18n, type I18nKey } from "@luna/i18n";

import type {
  DisplayBridge,
  FeedbackProofOfWork,
  FeedbackSubmission,
} from "../bridge";
import { TrafficLightGlyph } from "../components/TrafficLights";
import { useDisplayBridge } from "../useDisplayBridge";

const FEEDBACK_ENDPOINT =
  "https://lunadimmer-feedback.daifg1015.workers.dev/api/feedback";
const CHALLENGE_ENDPOINT =
  "https://lunadimmer-feedback.daifg1015.workers.dev/api/challenge";
const POW_CLIENT_TTL_MS = 10 * 60 * 1000; // keep unused PoW valid inside Worker's 15m window

export interface FeedbackDialogProps {
  bridge: DisplayBridge;
  open: boolean;
  onClose: () => void;
}

type VerifyState = "idle" | "verifying" | "verified";
type FeedbackCategory = "bug" | "feature" | "hardware";

interface FeedbackStatus {
  message: string;
  error: boolean;
}

const CATEGORY_LABEL_KEYS: Record<FeedbackCategory, I18nKey> = {
  bug: "feedback_type_bug",
  feature: "feedback_type_feat",
  hardware: "feedback_type_hw",
};

const CATEGORY_ORDER: readonly FeedbackCategory[] = [
  "bug",
  "feature",
  "hardware",
];

function stripMarkup(value: string): string {
  return value.replace(/<[^>]*>/g, "");
}

function randomLocalChallenge(): string {
  const timestamp = Math.floor(Date.now() / 1000);
  if (typeof crypto.randomUUID === "function") {
    return `local.${timestamp}.${crypto.randomUUID()}`;
  }
  const random = new Uint32Array(2);
  crypto.getRandomValues(random);
  return `local.${timestamp}.${random[0].toString(16)}${random[1].toString(16)}`;
}

function toHex(buffer: ArrayBuffer): string {
  return Array.from(new Uint8Array(buffer))
    .map((value) => value.toString(16).padStart(2, "0"))
    .join("");
}

export function FeedbackDialog({
  bridge,
  open,
  onClose,
}: FeedbackDialogProps) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const [category, setCategory] = useState<FeedbackCategory>("bug");
  const [categoryOpen, setCategoryOpen] = useState(false);
  const categoryMenuRef = useRef<HTMLDivElement>(null);
  const [description, setDescription] = useState("");
  const [contact, setContact] = useState("");
  const [includeDiagnostics, setIncludeDiagnostics] = useState(true);
  const [honeypot, setHoneypot] = useState("");
  const [verifyState, setVerifyState] = useState<VerifyState>("idle");
  const [status, setStatus] = useState<FeedbackStatus | null>(null);
  const [resultModal, setResultModal] = useState<"sent" | "archived" | null>(
    null,
  );
  const [submitting, setSubmitting] = useState(false);
  const [cooldown, setCooldown] = useState(0);
  const openedAtRef = useRef(0);
  const proofRef = useRef<FeedbackProofOfWork | null>(null);
  const proofExpiresAtRef = useRef(0);
  const verificationGenerationRef = useRef(0);
  const cooldownDeadlineRef = useRef(0);
  const cooldownTimerRef = useRef<number | null>(null);

  const stopCooldownTimer = () => {
    if (cooldownTimerRef.current !== null) {
      window.clearInterval(cooldownTimerRef.current);
      cooldownTimerRef.current = null;
    }
  };

  const syncCooldownTimer = () => {
    stopCooldownTimer();
    const remaining = Math.max(
      0,
      Math.ceil((cooldownDeadlineRef.current - performance.now()) / 1000),
    );
    setCooldown(remaining);
    if (remaining === 0) {
      return;
    }
    cooldownTimerRef.current = window.setInterval(() => {
      const next = Math.max(
        0,
        Math.ceil((cooldownDeadlineRef.current - performance.now()) / 1000),
      );
      setCooldown(next);
      if (next === 0) {
        stopCooldownTimer();
      }
    }, 250);
  };

  const beginCooldown = () => {
    cooldownDeadlineRef.current = performance.now() + 60_000;
    syncCooldownTimer();
  };

  useEffect(() => {
    if (!open) {
      verificationGenerationRef.current += 1;
      stopCooldownTimer();
      setCategoryOpen(false);
      return;
    }
    const now = performance.now();
    openedAtRef.current = now;
    setCategory("bug");
    setCategoryOpen(false);
    setDescription("");
    setContact("");
    setIncludeDiagnostics(true);
    setHoneypot("");
    setStatus(null);
    setResultModal(null);
    setSubmitting(false);

    if (proofRef.current && now < proofExpiresAtRef.current) {
      setVerifyState("verified");
    } else {
      proofRef.current = null;
      proofExpiresAtRef.current = 0;
      setVerifyState("idle");
    }
    syncCooldownTimer();
  }, [open]);

  useEffect(
    () => () => {
      verificationGenerationRef.current += 1;
      stopCooldownTimer();
    },
    [],
  );

  useEffect(() => {
    if (!resultModal) {
      return undefined;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" || event.key === "Enter") {
        event.preventDefault();
        event.stopPropagation();
        setResultModal(null);
        onClose();
      }
    };
    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
    };
  }, [resultModal, onClose]);

  useEffect(() => {
    if (!categoryOpen) {
      return undefined;
    }
    const handlePointerDown = (event: MouseEvent) => {
      if (
        categoryMenuRef.current &&
        !categoryMenuRef.current.contains(event.target as Node)
      ) {
        setCategoryOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setCategoryOpen(false);
      }
    };
    window.addEventListener("mousedown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("mousedown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown, true);
    };
  }, [categoryOpen]);

  const requestChallenge = async (): Promise<{
    challenge: string;
    difficulty: number;
  }> => {
    const controller = new AbortController();
    const timeout = window.setTimeout(() => controller.abort(), 3500);
    try {
      const response = await fetch(CHALLENGE_ENDPOINT, {
        method: "GET",
        headers: { Accept: "application/json" },
        cache: "no-store",
        signal: controller.signal,
      });
      if (!response.ok) {
        throw new Error(`Challenge HTTP ${response.status}`);
      }
      const payload = (await response.json()) as {
        challenge?: unknown;
        difficulty?: unknown;
      };
      const challenge =
        typeof payload.challenge === "string"
          ? payload.challenge.trim()
          : "";
      const difficulty = Number(payload.difficulty ?? 4);
      if (
        challenge &&
        Number.isInteger(difficulty) &&
        difficulty >= 1 &&
        difficulty <= 5
      ) {
        return { challenge, difficulty };
      }
      throw new Error("Invalid challenge response");
    } catch (error: unknown) {
      console.warn("Feedback challenge fallback activated", error);
      return { challenge: randomLocalChallenge(), difficulty: 4 };
    } finally {
      window.clearTimeout(timeout);
    }
  };

  const verifyHuman = () => {
    if (verifyState !== "idle") {
      return;
    }
    const generation = verificationGenerationRef.current + 1;
    verificationGenerationRef.current = generation;
    setStatus(null);
    setVerifyState("verifying");
    proofRef.current = null;

    const solve = async () => {
      const startedAt = performance.now();
      const { challenge, difficulty } = await requestChallenge();
      const prefix = "0".repeat(difficulty);
      const encoder = new TextEncoder();
      let nonce = 0;
      let digest = "";
      while (verificationGenerationRef.current === generation) {
        digest = toHex(
          await crypto.subtle.digest(
            "SHA-256",
            encoder.encode(`${challenge}:${nonce}`),
          ),
        );
        if (digest.startsWith(prefix)) {
          break;
        }
        nonce += 1;
        if (nonce % 64 === 0) {
          await new Promise<void>((resolve) => {
            window.setTimeout(resolve, 0);
          });
        }
      }
      if (verificationGenerationRef.current !== generation) {
        return;
      }
      const remaining = 350 - (performance.now() - startedAt);
      if (remaining > 0) {
        await new Promise<void>((resolve) => {
          window.setTimeout(resolve, remaining);
        });
      }
      if (verificationGenerationRef.current !== generation) {
        return;
      }
      proofRef.current = {
        challenge,
        nonce: String(nonce),
        difficulty,
      };
      proofExpiresAtRef.current = performance.now() + POW_CLIENT_TTL_MS;
      setVerifyState("verified");
      setStatus((prev) =>
        prev?.error && prev.message === t("feedback_err_human") ? null : prev,
      );
    };

    void solve().catch((reason: unknown) => {
      if (verificationGenerationRef.current !== generation) {
        return;
      }
      setVerifyState("idle");
      setStatus({
        message: reason instanceof Error ? reason.message : String(reason),
        error: true,
      });
    });
  };

  const submitFeedback = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const now = performance.now();
    if (now - openedAtRef.current < 2500 || honeypot.trim()) {
      setStatus({ message: t("feedback_err_spam"), error: true });
      return;
    }
    if (now < cooldownDeadlineRef.current) {
      const remaining = Math.max(
        1,
        Math.ceil((cooldownDeadlineRef.current - now) / 1000),
      );
      setStatus({
        message: t("feedback_err_cooldown", { sec: remaining }),
        error: true,
      });
      return;
    }
    if (verifyState === "verifying") {
      setStatus({ message: t("feedback_err_human"), error: true });
      return;
    }
    if (
      verifyState !== "verified" ||
      !proofRef.current ||
      now >= proofExpiresAtRef.current
    ) {
      verificationGenerationRef.current += 1;
      proofRef.current = null;
      proofExpiresAtRef.current = 0;
      setVerifyState("idle");
      setStatus({ message: t("feedback_err_human"), error: true });
      return;
    }
    const strippedDescription = description.trim();
    if (strippedDescription.length < 10) {
      setStatus({ message: t("feedback_err_short"), error: true });
      return;
    }
    if (strippedDescription.length > 500) {
      setStatus({ message: t("feedback_err_long"), error: true });
      return;
    }
    if (/(.)\1{7,}/u.test(strippedDescription)) {
      setStatus({ message: t("feedback_err_repeat"), error: true });
      return;
    }

    const cleanDescription = stripMarkup(strippedDescription);
    const cleanContact = stripMarkup(contact.trim());
    const categoryLabel = t(CATEGORY_LABEL_KEYS[category]);
    const payload: FeedbackSubmission = {
      type: categoryLabel,
      description: cleanDescription,
      contact: cleanContact,
      pow: proofRef.current,
      diagnostics: includeDiagnostics
        ? {
            version: `v${snapshot.update.currentVersion}`,
            osName: "Windows",
            screenCount: snapshot.displayCount,
            hardwareChannel: snapshot.hardwareChannel,
            timestamp: new Date().toISOString(),
          }
        : null,
    };

    proofRef.current = null;
    proofExpiresAtRef.current = 0;
    setVerifyState("idle");
    setSubmitting(true);
    setStatus(null);
    void bridge
      .submitFeedback(payload)
      .then(() => {
        setStatus({ message: t("feedback_success"), error: false });
        setResultModal("sent");
        beginCooldown();
      })
      .catch((reason: unknown) => {
        const errorMessage =
          reason instanceof Error ? reason.message : String(reason);
        const summary = t("feedback_clipboard_summary", {
          type: categoryLabel,
          description: cleanDescription,
          contact: cleanContact,
          screens: snapshot.displayCount,
        });
        return bridge.archiveFeedback(summary, errorMessage).then(() => {
          setStatus({ message: t("feedback_archived"), error: false });
          setResultModal("archived");
          beginCooldown();
        });
      })
      .catch((archiveError: unknown) => {
        setStatus({
          message:
            archiveError instanceof Error
              ? archiveError.message
              : String(archiveError),
          error: true,
        });
      })
      .finally(() => setSubmitting(false));
  };

  const handleCloseResult = () => {
    setResultModal(null);
    onClose();
  };

  if (!open) {
    return null;
  }

  const verifyLabel =
    verifyState === "verifying"
      ? t("feedback_verify_running")
      : verifyState === "verified"
        ? t("feedback_verify_done")
        : t("feedback_verify_idle");

  return (
    <div
      className="luna-modal-backdrop"
      data-theme={snapshot.theme}
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget && !submitting) {
          if (resultModal) {
            handleCloseResult();
          } else {
            onClose();
          }
        }
      }}
    >
      {resultModal ? (
        <div
          className="luna-feedback-result-dialog luna-theme-root"
          data-theme={snapshot.theme}
          role="alertdialog"
          aria-modal="true"
          aria-labelledby="luna-feedback-result-title"
          aria-describedby="luna-feedback-result-desc"
        >
          <div className="luna-dialog-rim" aria-hidden="true" />
          <div
            className={`luna-feedback-result-icon${
              resultModal === "archived" ? " is-archived" : " is-sent"
            }`}
            aria-hidden="true"
          >
            {resultModal === "sent" ? (
              <svg width="26" height="26" viewBox="0 0 24 24" fill="none">
                <path
                  d="M5 12.5L9.5 17L19 7.5"
                  stroke="currentColor"
                  strokeWidth="2.4"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            ) : (
              <svg width="24" height="24" viewBox="0 0 24 24" fill="none">
                <path
                  d="M12 3L4.5 6.2V11.8C4.5 16.5 7.7 20.4 12 21.6C16.3 20.4 19.5 16.5 19.5 11.8V6.2L12 3Z"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinejoin="round"
                />
                <path
                  d="M8.5 12L11 14.5L15.8 9.7"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            )}
          </div>
          <h2 id="luna-feedback-result-title">
            {t(
              resultModal === "sent"
                ? "feedback_done_title_sent"
                : "feedback_done_title_archived",
            )}
          </h2>
          <p id="luna-feedback-result-desc">
            {t(
              resultModal === "sent" ? "feedback_success" : "feedback_archived",
            ).replace(/^✓\s*/u, "")}
          </p>
          <button
            className="luna-button is-primary luna-feedback-result-btn"
            type="button"
            autoFocus
            onClick={handleCloseResult}
          >
            {t("feedback_done_btn")}
          </button>
        </div>
      ) : (
      <form
        className="luna-feedback-dialog luna-theme-root"
        data-theme={snapshot.theme}
        role="dialog"
        aria-modal="true"
        aria-label={t("feedback_title")}
        onSubmit={submitFeedback}
      >
        <div className="luna-dialog-rim" aria-hidden="true" />
        <header className="luna-dialog-titlebar" data-tauri-drag-region>
          <h1 data-tauri-drag-region>
            {t("feedback_title")} (V{snapshot.update.currentVersion})
          </h1>
          <div className="luna-feedback-lights">
            <button
              className="luna-traffic-light is-minimize"
              type="button"
              aria-label={t("min_tooltip")}
              title={t("min_tooltip")}
              disabled={submitting}
              onClick={() => {
                void bridge.minimizeWindow().catch((reason: unknown) => {
                  setStatus({
                    message:
                      reason instanceof Error ? reason.message : String(reason),
                    error: true,
                  });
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
              disabled={submitting}
              onClick={onClose}
            >
              <TrafficLightGlyph kind="close" />
            </button>
          </div>
        </header>

        <div className="luna-feedback-type-row">
          <span id="luna-feedback-type-label">{t("feedback_type_label")}</span>
          <div className="luna-feedback-select-wrap" ref={categoryMenuRef}>
            <button
              className={`luna-feedback-select-trigger${categoryOpen ? " is-open" : ""}`}
              type="button"
              aria-haspopup="listbox"
              aria-expanded={categoryOpen}
              aria-labelledby="luna-feedback-type-label"
              onClick={() => setCategoryOpen((prev) => !prev)}
            >
              <span>{t(CATEGORY_LABEL_KEYS[category])}</span>
              <svg
                className="luna-feedback-select-chevron"
                width="12"
                height="12"
                viewBox="0 0 12 12"
                aria-hidden="true"
              >
                <path
                  d="M2.5 4.5L6 8L9.5 4.5"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.6"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </button>
            {categoryOpen ? (
              <ul
                className="luna-feedback-select-menu"
                role="listbox"
                aria-labelledby="luna-feedback-type-label"
              >
                {CATEGORY_ORDER.map((item) => {
                  const selected = item === category;
                  return (
                    <li key={item} role="option" aria-selected={selected}>
                      <button
                        className={`luna-feedback-select-option${selected ? " is-selected" : ""}`}
                        type="button"
                        onClick={() => {
                          setCategory(item);
                          setCategoryOpen(false);
                        }}
                      >
                        {t(CATEGORY_LABEL_KEYS[item])}
                      </button>
                    </li>
                  );
                })}
              </ul>
            ) : null}
          </div>
        </div>

        <label className="luna-text-field luna-feedback-description">
          <span className="luna-sr-only">{t("feedback_title")}</span>
          <textarea
            value={description}
            maxLength={550}
            placeholder={t("feedback_desc_placeholder")}
            onChange={(event) => setDescription(event.target.value)}
          />
          <small className="luna-feedback-count">
            {description.trim().length} / 500
          </small>
        </label>
        <input
          className="luna-honeypot"
          type="text"
          tabIndex={-1}
          autoComplete="off"
          aria-hidden="true"
          value={honeypot}
          onChange={(event) => setHoneypot(event.target.value)}
        />

        <label className="luna-text-field">
          <span className="luna-sr-only">{t("contact_qq")}</span>
          <input
            type="text"
            maxLength={120}
            value={contact}
            placeholder={t("feedback_contact_placeholder")}
            onChange={(event) => setContact(event.target.value)}
          />
        </label>

        <div className="luna-feedback-verify-row">
          <button
            className={`luna-verify-button is-${verifyState}`}
            type="button"
            disabled={verifyState !== "idle"}
            onClick={verifyHuman}
          >
            {verifyLabel}
          </button>
        </div>
        <label className="luna-checkbox-field luna-feedback-diagnostics-row">
          <input
            type="checkbox"
            checked={includeDiagnostics}
            onChange={(event) =>
              setIncludeDiagnostics(event.target.checked)
            }
          />
          <span>{t("feedback_diag_label")}</span>
        </label>

        <footer className="luna-feedback-footer">
          <div className="luna-feedback-status-slot">
            {status ? (
              <div
                key={`${status.error ? "err" : "ok"}-${status.message}`}
                className={`luna-feedback-status${
                  status.error ? " is-error" : " is-success"
                }`}
                role={status.error ? "alert" : "status"}
                title={status.message}
              >
                {status.message}
              </div>
            ) : null}
          </div>
          <button
            className="luna-button is-primary luna-feedback-submit"
            type="submit"
            disabled={submitting || cooldown > 0}
          >
            {submitting
              ? t("feedback_btn_submitting")
              : cooldown > 0
                ? t("feedback_btn_cooldown", { sec: cooldown })
                : t("feedback_btn_submit")}
          </button>
        </footer>
      </form>
      )}
    </div>
  );
}
