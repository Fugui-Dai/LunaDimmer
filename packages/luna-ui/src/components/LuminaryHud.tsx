import type { ThemeMode } from "@luna/tokens";

export interface LuminaryHudProps {
  title: string;
  subtitle?: string;
  icon?: string;
  theme?: ThemeMode;
  visible: boolean;
  onDismiss?: () => void;
  dismissLabel?: string;
  actionLabel?: string;
  onAction?: () => void;
}

export function LuminaryHud({
  title,
  subtitle,
  icon = "🌙",
  theme = "dark",
  visible,
  onDismiss,
  dismissLabel,
  actionLabel,
  onAction,
}: LuminaryHudProps) {
  if (!visible) {
    return null;
  }
  return (
    <aside
      className="luna-luminary-hud"
      data-theme={theme}
      role="status"
      aria-live="polite"
    >
      <span className="luna-hud-icon" aria-hidden="true">
        {icon}
      </span>
      <div className="luna-hud-copy">
        <strong>{title}</strong>
        {subtitle ? <span>{subtitle}</span> : null}
      </div>
      {actionLabel && onAction ? (
        <button className="luna-hud-action" type="button" onClick={onAction}>
          {actionLabel}
        </button>
      ) : null}
      {onDismiss && dismissLabel ? (
        <button
          className="luna-hud-dismiss"
          type="button"
          aria-label={dismissLabel}
          onClick={onDismiss}
        >
          ×
        </button>
      ) : null}
    </aside>
  );
}
