import { useId } from "react";

export interface LivingLuminaryProps {
  brightness: number;
  warmth: number;
  stealth?: boolean;
  size?: number;
}

export function LivingLuminary({
  brightness,
  warmth,
  stealth = false,
  size = 38,
}: LivingLuminaryProps) {
  const id = useId().replace(/:/g, "");
  const clampedBrightness = Math.max(0, Math.min(100, Math.round(brightness)));
  const warmRatio = Math.max(0, Math.min(100, warmth)) / 100;
  const mode: "day" | "night" | "sleep" =
    stealth || clampedBrightness < 20
      ? "sleep"
      : clampedBrightness > 70
        ? "day"
        : "night";

  const cx = 19;
  const cy = 19;
  const r = 38 * 0.44; // 16.72

  if (mode === "day") {
    const midGreen = Math.round(195 + warmRatio * 15);
    return (
      <svg
        className="luna-living-luminary"
        width={size}
        height={size}
        viewBox="0 0 38 38"
        aria-hidden="true"
      >
        <defs>
          <radialGradient id={`${id}-sun`} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="rgb(255, 240, 150)" stopOpacity="1" />
            <stop offset="30%" stopColor={`rgb(255, ${midGreen}, 45)`} stopOpacity="0.94" />
            <stop offset="80%" stopColor="rgb(245, 166, 35)" stopOpacity="0.90" />
            <stop offset="100%" stopColor="rgb(230, 130, 20)" stopOpacity="0.78" />
          </radialGradient>
        </defs>
        <circle
          cx={cx}
          cy={cy}
          r={r - 1}
          fill={`url(#${id}-sun)`}
          stroke="rgba(255, 245, 180, 0.59)"
          strokeWidth="1"
        />
      </svg>
    );
  }

  if (mode === "night") {
    const gR = Math.round(210 + warmRatio * 35);
    const gG = Math.round(225 + warmRatio * 15);
    const gB = Math.round(245 - warmRatio * 40);
    const m1G = Math.round(250 + warmRatio * 5);
    const m1B = Math.round(255 - warmRatio * 20);
    const m2R = Math.round(215 + warmRatio * 30);
    const m2G = Math.round(225 + warmRatio * 10);
    const m2B = Math.round(240 - warmRatio * 40);
    const m3R = Math.round(175 + warmRatio * 40);
    const m3G = Math.round(190 + warmRatio * 20);
    const m3B = Math.round(210 - warmRatio * 40);

    return (
      <svg
        className="luna-living-luminary"
        width={size}
        height={size}
        viewBox="0 0 38 38"
        aria-hidden="true"
      >
        <defs>
          <radialGradient id={`${id}-glow`} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor={`rgb(${gR}, ${gG}, ${gB})`} stopOpacity="0.18" />
            <stop offset="100%" stopColor={`rgb(${gR}, ${gG}, ${gB})`} stopOpacity="0" />
          </radialGradient>
          <linearGradient id={`${id}-moon`} x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor={`rgb(255, ${m1G}, ${m1B})`} />
            <stop offset="70%" stopColor={`rgb(${m2R}, ${m2G}, ${m2B})`} />
            <stop offset="100%" stopColor={`rgb(${m3R}, ${m3G}, ${m3B})`} />
          </linearGradient>
          <mask id={`${id}-crescent`}>
            <rect width="38" height="38" fill="#000000" />
            <circle cx={cx} cy={cy} r={r * 0.88} fill="#ffffff" />
            <circle cx={cx + r * 0.46} cy={cy - r * 0.11} r={r * 0.76} fill="#000000" />
          </mask>
        </defs>
        <circle cx={cx} cy={cy} r="19" fill={`url(#${id}-glow)`} />
        <circle
          cx={cx}
          cy={cy}
          r={r * 0.88}
          fill={`url(#${id}-moon)`}
          mask={`url(#${id}-crescent)`}
        />
      </svg>
    );
  }

  // sleep mode: slender breathing crescent moon + companion twinkling starlight dot
  const aR = Math.round(190 + warmRatio * 55);
  const aG = Math.round(200 + warmRatio * 25);
  const aB = Math.round(245 - warmRatio * 60);
  const s1R = Math.round(240 + warmRatio * 15);
  const s1G = Math.round(245 + warmRatio * 5);
  const s1B = Math.round(255 - warmRatio * 20);
  const s2R = Math.round(160 + warmRatio * 50);
  const s2G = Math.round(175 + warmRatio * 25);
  const s2B = Math.round(215 - warmRatio * 40);
  const starR = Math.round(245 + warmRatio * 10);
  const starG = Math.round(245 + warmRatio * 10);

  return (
    <svg
      className="luna-living-luminary is-sleep"
      width={size}
      height={size}
      viewBox="0 0 38 38"
      aria-hidden="true"
    >
      <defs>
        <radialGradient id={`${id}-sleep-aura`} cx="50%" cy="50%" r="50%">
          <stop offset="0%" stopColor={`rgb(${aR}, ${aG}, ${aB})`} stopOpacity="0.26" />
          <stop offset="65%" stopColor={`rgb(${aR}, ${aG}, ${aB})`} stopOpacity="0.09" />
          <stop offset="100%" stopColor={`rgb(${aR}, ${aG}, ${aB})`} stopOpacity="0" />
        </radialGradient>
        <linearGradient id={`${id}-sleep-moon`} x1="0%" y1="0%" x2="100%" y2="100%">
          <stop offset="0%" stopColor={`rgba(${s1R}, ${s1G}, ${s1B}, 0.90)`} />
          <stop offset="100%" stopColor={`rgba(${s2R}, ${s2G}, ${s2B}, 0.71)`} />
        </linearGradient>
        <mask id={`${id}-sleep-crescent`}>
          <rect width="38" height="38" fill="#000000" />
          <circle cx={cx - r * 0.1} cy={cy} r={r * 0.76} fill="#ffffff" />
          <circle cx={cx + r * 0.30} cy={cy - r * 0.09} r={r * 0.64} fill="#000000" />
        </mask>
      </defs>
      <circle
        className="luna-luminary-breath"
        cx={cx}
        cy={cy}
        r="18"
        fill={`url(#${id}-sleep-aura)`}
      />
      <circle
        cx={cx - r * 0.1}
        cy={cy}
        r={r * 0.76}
        fill={`url(#${id}-sleep-moon)`}
        mask={`url(#${id}-sleep-crescent)`}
      />
      <circle
        className="luna-luminary-star"
        cx={cx + r * 0.42}
        cy={cy - r * 0.32}
        r="2.0"
        fill={`rgb(${starR}, ${starG}, 255)`}
      />
    </svg>
  );
}
