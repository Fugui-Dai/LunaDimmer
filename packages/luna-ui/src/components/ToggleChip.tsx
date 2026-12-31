import type { MouseEvent, ReactNode } from "react";

export interface ToggleChipProps {
  children: ReactNode;
  active?: boolean;
  icon?: string;
  onClick: () => void;
  onContextMenu?: (event: MouseEvent<HTMLButtonElement>) => void;
  onSecondaryAction?: () => void;
  title?: string;
  ariaLabel?: string;
  variant?: "chip" | "preset";
  disabled?: boolean;
}

export function ToggleChip({
  children,
  active = false,
  icon,
  onClick,
  onContextMenu,
  onSecondaryAction,
  title,
  ariaLabel,
  variant = "chip",
  disabled = false,
}: ToggleChipProps) {
  const handleContext = (event: MouseEvent<HTMLButtonElement>) => {
    if (!onSecondaryAction && !onContextMenu) {
      return;
    }
    event.preventDefault();
    if (onSecondaryAction) {
      onSecondaryAction();
    } else {
      onContextMenu?.(event);
    }
  };

  return (
    <button
      className={`luna-toggle-chip is-${variant}${active ? " is-active" : ""}`}
      type="button"
      title={title}
      aria-label={ariaLabel}
      aria-pressed={active}
      disabled={disabled}
      onClick={onClick}
      onContextMenu={handleContext}
    >
      {icon ? (
        <span className="luna-chip-icon" aria-hidden="true">
          {icon}
        </span>
      ) : null}
      <span>{children}</span>
    </button>
  );
}
