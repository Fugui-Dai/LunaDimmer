import {
  useEffect,
  useId,
  useRef,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
} from "react";

export interface MacSwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  disabled?: boolean;
}

export function MacSwitch({
  checked,
  onChange,
  label,
  disabled = false,
}: MacSwitchProps) {
  return (
    <button
      className={`luna-mac-switch${checked ? " is-checked" : ""}`}
      type="button"
      role="switch"
      aria-label={label}
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
    >
      <span className="luna-mac-switch-thumb" />
    </button>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  icon?: string;
}

export interface MacSegmentedControlProps<T extends string> {
  value: T;
  options: readonly SegmentOption<T>[];
  onChange: (value: T, event?: ReactMouseEvent<HTMLButtonElement>) => void;
  ariaLabel: string;
  className?: string;
}

export function MacSegmentedControl<T extends string>({
  value,
  options,
  onChange,
  ariaLabel,
  className = "",
}: MacSegmentedControlProps<T>) {
  return (
    <div
      className={`luna-segmented-control${className ? ` ${className}` : ""}`}
      role="radiogroup"
      aria-label={ariaLabel}
    >
      {options.map((option) => {
        const selected = option.value === value;
        return (
          <button
            key={option.value}
            className={`luna-segment${selected ? " is-selected" : ""}`}
            type="button"
            role="radio"
            aria-checked={selected}
            onClick={(event) => onChange(option.value, event)}
          >
            {option.icon ? <span aria-hidden="true">{option.icon}</span> : null}
            {option.label}
          </button>
        );
      })}
    </div>
  );
}

export interface MacInsetCardProps {
  children: ReactNode;
  className?: string;
  label?: string;
}

export function MacInsetCard({
  children,
  className = "",
  label,
}: MacInsetCardProps) {
  return (
    <section
      className={`luna-inset-card${className ? ` ${className}` : ""}`}
      aria-label={label}
    >
      {children}
    </section>
  );
}

export interface MacSettingRowProps {
  title: string;
  description?: string;
  children?: ReactNode;
  last?: boolean;
  tone?: "default" | "danger" | "accent";
}

export function MacSettingRow({
  title,
  description,
  children,
  last = false,
  tone = "default",
}: MacSettingRowProps) {
  const descriptionId = useId();
  return (
    <div
      className={`luna-setting-row is-${tone}${last ? " is-last" : ""}`}
      aria-describedby={description ? descriptionId : undefined}
    >
      <div className="luna-setting-copy">
        <div className="luna-setting-title">{title}</div>
        {description ? (
          <div id={descriptionId} className="luna-setting-description">
            {description}
          </div>
        ) : null}
      </div>
      {children ? <div className="luna-setting-control">{children}</div> : null}
    </div>
  );
}

export interface MacConfirmDialogProps {
  open: boolean;
  title: string;
  description: string;
  details?: readonly string[];
  confirmLabel: string;
  cancelLabel: string;
  destructive?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function MacConfirmDialog({
  open,
  title,
  description,
  details = [],
  confirmLabel,
  cancelLabel,
  destructive = false,
  onConfirm,
  onCancel,
}: MacConfirmDialogProps) {
  const confirmRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) {
      return undefined;
    }
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onCancel();
      }
    };
    window.addEventListener("keydown", handleKey);
    confirmRef.current?.focus();
    return () => window.removeEventListener("keydown", handleKey);
  }, [onCancel, open]);

  if (!open) {
    return null;
  }

  return (
    <div
      className="luna-modal-backdrop"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) {
          onCancel();
        }
      }}
    >
      <section
        className="luna-confirm-dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="luna-confirm-title"
        aria-describedby="luna-confirm-description"
      >
        <div className="luna-confirm-header">
          <div className="luna-confirm-symbol" aria-hidden="true">
            !
          </div>
          <h2 id="luna-confirm-title">{title}</h2>
        </div>
        <p id="luna-confirm-description">{description}</p>
        {details.length > 0 ? (
          <ul className="luna-confirm-details">
            {details.map((detail) => (
              <li key={detail}>{detail}</li>
            ))}
          </ul>
        ) : null}
        <div className="luna-dialog-actions">
          <button className="luna-button is-secondary" type="button" onClick={onCancel}>
            {cancelLabel}
          </button>
          <button
            ref={confirmRef}
            className={`luna-button${destructive ? " is-destructive" : " is-primary"}`}
            type="button"
            onClick={onConfirm}
          >
            {confirmLabel}
          </button>
        </div>
      </section>
    </div>
  );
}
