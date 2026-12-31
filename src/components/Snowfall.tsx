import { useMemo } from "react";
import { useSnowDisabled } from "@/lib/holidayPrefs";

interface Flake {
  left: string;
  size: number;
  duration: number;
  delay: number;
  opacity: number;
  drift: number;
}

function buildFlakes(count: number): Flake[] {
  const flakes: Flake[] = [];
  // Deterministic pseudo-random distribution so snowflakes don't jump on re-render.
  let seed = 20270101;
  const rand = () => {
    seed = (seed * 1664525 + 1013904223) >>> 0;
    return seed / 0xffffffff;
  };
  for (let i = 0; i < count; i++) {
    flakes.push({
      left: `${(rand() * 100).toFixed(2)}%`,
      size: 2 + Math.round(rand() * 4),
      duration: 10 + rand() * 14,
      delay: -rand() * 20,
      opacity: 0.22 + rand() * 0.45,
      drift: Math.round((rand() - 0.5) * 60),
    });
  }
  return flakes;
}

export function Snowfall() {
  const [disabled] = useSnowDisabled();
  const flakes = useMemo(() => buildFlakes(38), []);

  if (disabled) return null;

  return (
    <div
      aria-hidden="true"
      className="coa-snow-layer pointer-events-none fixed inset-0 z-40 overflow-hidden"
    >
      {flakes.map((flake, idx) => (
        <span
          key={idx}
          className="coa-snowflake"
          style={
            {
              left: flake.left,
              width: `${flake.size}px`,
              height: `${flake.size}px`,
              opacity: flake.opacity,
              animationDuration: `${flake.duration.toFixed(2)}s`,
              animationDelay: `${flake.delay.toFixed(2)}s`,
              "--coa-snow-drift": `${flake.drift}px`,
            } as React.CSSProperties
          }
        />
      ))}
    </div>
  );
}
