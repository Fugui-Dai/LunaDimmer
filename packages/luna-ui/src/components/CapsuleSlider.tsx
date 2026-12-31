import {
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  type WheelEvent,
} from "react";

export interface CapsuleSliderProps {
  title: string;
  icon: string;
  value: number;
  onChange: (value: number) => void;
  accent?: "brightness" | "warmth";
  min?: number;
  max?: number;
  unit?: string;
  headerAccessory?: ReactNode;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/** Sigmoid rubber-band resistance curve (Build UI / React Bits Elastic Slider). */
function decay(value: number, max: number): number {
  if (max === 0) {
    return 0;
  }
  const entry = value / max;
  const sigmoid = 2 * (1 / (1 + Math.exp(-entry)) - 0.5);
  return sigmoid * max;
}

export function CapsuleSlider({
  title,
  icon,
  value,
  onChange,
  accent = "brightness",
  min = 1,
  max = 100,
  unit = "%",
  headerAccessory,
}: CapsuleSliderProps) {
  const [localValue, setLocalValue] = useState(value);
  const [isDragging, setIsDragging] = useState(false);
  const [elastic, setElastic] = useState<{
    overflow: number;
    origin: "left" | "right" | "center";
  }>({ overflow: 0, origin: "center" });

  const draggingRef = useRef(false);
  const trackRef = useRef<HTMLDivElement>(null);
  const lastCommittedRef = useRef(value);

  useEffect(() => {
    if (!draggingRef.current) {
      setLocalValue(value);
      lastCommittedRef.current = value;
    }
  }, [value]);

  const setAndNotify = (nextValue: number) => {
    const clamped = clamp(Math.round(nextValue), min, max);
    setLocalValue(clamped);
    if (clamped !== lastCommittedRef.current) {
      lastCommittedRef.current = clamped;
      onChange(clamped);
    }
    return clamped;
  };

  const updateFromPointer = (clientX: number) => {
    const bounds = trackRef.current?.getBoundingClientRect();
    if (!bounds || bounds.width <= 0) {
      return;
    }
    const rawX = clientX - bounds.left;
    let rawOverflow = 0;
    let origin: "left" | "right" | "center" = "center";

    if (rawX < 0) {
      rawOverflow = decay(-rawX, 52);
      origin = "right";
    } else if (rawX > bounds.width) {
      rawOverflow = decay(rawX - bounds.width, 52);
      origin = "left";
    }

    setElastic((prev) =>
      prev.overflow === rawOverflow && prev.origin === origin
        ? prev
        : { overflow: rawOverflow, origin },
    );

    const ratio = clamp(rawX / bounds.width, 0, 1);
    setAndNotify(min + ratio * (max - min));
  };

  const handlePointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) {
      return;
    }
    draggingRef.current = true;
    event.currentTarget.setPointerCapture(event.pointerId);
    updateFromPointer(event.clientX);
  };

  const handlePointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) {
      return;
    }
    if (!isDragging) {
      setIsDragging(true);
    }
    updateFromPointer(event.clientX);
  };

  const finishDrag = (event: PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) {
      return;
    }
    draggingRef.current = false;
    setIsDragging(false);
    setElastic({ overflow: 0, origin: "center" });
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
  };

  const handleWheel = (event: WheelEvent<HTMLDivElement>) => {
    event.preventDefault();
    const direction = event.deltaY > 0 ? -1 : 1;
    const step = Math.abs(event.deltaY) >= 120 ? 2 : 1;
    setAndNotify(localValue + direction * step);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = event.shiftKey ? 5 : 1;
    let nextValue: number | null = null;
    switch (event.key) {
      case "ArrowRight":
      case "ArrowUp":
        nextValue = localValue + step;
        break;
      case "ArrowLeft":
      case "ArrowDown":
        nextValue = localValue - step;
        break;
      case "PageUp":
        nextValue = localValue + 10;
        break;
      case "PageDown":
        nextValue = localValue - 10;
        break;
      case "Home":
        nextValue = min;
        break;
      case "End":
        nextValue = max;
        break;
      default:
        break;
    }
    if (nextValue !== null) {
      event.preventDefault();
      setAndNotify(nextValue);
    }
  };

  const percent = clamp(((localValue - min) / Math.max(1, max - min)) * 100, 0, 100);
  const trackWidth = trackRef.current?.offsetWidth || 360;
  const stretchRatio = elastic.overflow / Math.max(200, trackWidth);
  const scaleX = 1 + stretchRatio * 0.42;
  const scaleY = Math.max(0.88, 1 - stretchRatio * 0.55);
  const intensity = (percent / 100).toFixed(3);

  const sliderStyle = {
    "--luna-capsule-fill": `${percent}%`,
    "--luna-capsule-intensity": intensity,
    transformOrigin: `${elastic.origin} center`,
    transform:
      elastic.overflow > 0
        ? `scaleX(${scaleX.toFixed(4)}) scaleY(${scaleY.toFixed(4)})`
        : undefined,
  } as CSSProperties;

  return (
    <div className="luna-capsule-field">
      <div className="luna-field-label">
        <span>{title}</span>
        {headerAccessory ? (
          <span className="luna-field-accessory">{headerAccessory}</span>
        ) : null}
      </div>
      <div
        ref={trackRef}
        className={`luna-capsule-slider is-${accent}${isDragging ? " is-dragging" : ""}${
          elastic.overflow > 0 ? " is-stretching" : ""
        }`}
        style={sliderStyle}
        role="slider"
        tabIndex={0}
        aria-label={title}
        aria-valuemin={min}
        aria-valuemax={max}
        aria-valuenow={localValue}
        aria-valuetext={`${localValue}${unit}`}
        aria-orientation="horizontal"
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={finishDrag}
        onPointerCancel={finishDrag}
        onWheel={handleWheel}
        onKeyDown={handleKeyDown}
      >
        <div className="luna-capsule-fill" aria-hidden="true" />
        <span className="luna-capsule-layer is-base" aria-hidden="true">
          <span className="luna-capsule-icon">{icon}</span>
          <span className="luna-capsule-value">
            {localValue}
            {unit}
          </span>
        </span>
        <span className="luna-capsule-layer is-filled" aria-hidden="true">
          <span className="luna-capsule-icon">{icon}</span>
          <span className="luna-capsule-value">
            {localValue}
            {unit}
          </span>
        </span>
        <span className="luna-sr-only">{percent}</span>
      </div>
    </div>
  );
}
