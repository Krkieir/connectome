import React, { useEffect, useId, useRef } from "react";
import "./connectome.css";

export interface ConnectomeBackgroundProps {
  /** Усиливает и ускоряет бегущие импульсы во время синхронизации */
  isSyncing?: boolean;
  /** Включает лёгкий параллакс мембраны при движении курсора (по умолчанию true) */
  enableParallax?: boolean;
}

const MembraneSvg: React.FC<{
  side: "left" | "right";
  patternId: string;
  gradId: string;
}> = ({ side, patternId, gradId }) => (
  <svg
    className={`ct-mesh ct-mesh--${side}`}
    viewBox="0 0 520 900"
    preserveAspectRatio="none"
    aria-hidden="true"
  >
    <defs>
      {/* Тонкая точечная фактура внутри перемычек мембраны */}
      <pattern
        id={patternId}
        width="12"
        height="12"
        patternUnits="userSpaceOnUse"
      >
        <circle cx="1.5" cy="2" r="0.6" fill="var(--ct-mesh-dot)" />
        <circle cx="6.5" cy="3.5" r="0.45" fill="var(--ct-mesh-dot)" opacity="0.65" />
        <circle cx="10" cy="1.5" r="0.5" fill="var(--ct-mesh-dot)" opacity="0.5" />
        <circle cx="3.5" cy="7.5" r="0.55" fill="var(--ct-mesh-dot)" opacity="0.8" />
        <circle cx="8.5" cy="8.5" r="0.45" fill="var(--ct-mesh-dot)" opacity="0.6" />
        <circle cx="11" cy="11" r="0.5" fill="var(--ct-mesh-dot)" opacity="0.45" />
      </pattern>

      <linearGradient id={gradId} x1="0%" y1="0%" x2="100%" y2="0%">
        <stop offset="0%" stopColor="var(--ct-mesh-fill-start)" />
        <stop offset="100%" stopColor="var(--ct-mesh-fill-end)" />
      </linearGradient>
    </defs>

    {/* Основное трабекулярное полотно с широким изгибом и органическими ячейками */}
    <path
      d="
        M -20,-20 L 460,-20
        C 340,68 235,148 182,250
        C 134,342 114,398 114,450
        C 114,502 134,558 182,650
        C 235,752 340,832 460,920
        L -20,920 Z

        M 35,-10 C 120,-8 190,12 166,58 C 142,102 68,118 22,82 C -8,58 -4,4 35,-10 Z
        M 218,-8 C 292,-10 356,14 316,58 C 282,94 218,88 202,48 C 190,18 196,-6 218,-8 Z
        M 148,88 C 192,76 232,110 198,158 C 168,200 116,192 106,144 C 98,108 116,96 148,88 Z
        M 12,126 C 64,122 92,162 76,222 C 62,272 16,282 -6,238 C -22,202 -18,130 12,126 Z
        M 104,218 C 138,208 160,242 136,288 C 116,326 78,322 72,278 C 68,242 82,224 104,218 Z
        M 6,304 C 54,298 76,348 76,450 C 76,552 54,602 6,596 C -22,592 -24,308 6,304 Z
        M 104,682 C 82,676 68,658 72,622 C 78,578 116,574 136,612 C 160,658 138,692 104,682 Z
        M 12,774 C -18,770 -22,698 -6,662 C 16,618 62,628 76,678 C 92,738 64,778 12,774 Z
        M 148,812 C 116,804 98,792 106,756 C 116,708 168,700 198,742 C 232,790 192,824 148,812 Z
        M 218,908 C 196,906 190,882 202,852 C 218,812 282,806 316,842 C 356,886 292,910 218,908 Z
        M 35,910 C -4,896 -8,842 22,818 C 68,782 142,798 166,842 C 190,888 120,908 35,910 Z
      "
      fill={`url(#${gradId})`}
      fillRule="evenodd"
    />

    {/* Повторная заливка точечной фактурой поверх градиента */}
    <path
      d="
        M -20,-20 L 460,-20
        C 340,68 235,148 182,250
        C 134,342 114,398 114,450
        C 114,502 134,558 182,650
        C 235,752 340,832 460,920
        L -20,920 Z

        M 35,-10 C 120,-8 190,12 166,58 C 142,102 68,118 22,82 C -8,58 -4,4 35,-10 Z
        M 218,-8 C 292,-10 356,14 316,58 C 282,94 218,88 202,48 C 190,18 196,-6 218,-8 Z
        M 148,88 C 192,76 232,110 198,158 C 168,200 116,192 106,144 C 98,108 116,96 148,88 Z
        M 12,126 C 64,122 92,162 76,222 C 62,272 16,282 -6,238 C -22,202 -18,130 12,126 Z
        M 104,218 C 138,208 160,242 136,288 C 116,326 78,322 72,278 C 68,242 82,224 104,218 Z
        M 6,304 C 54,298 76,348 76,450 C 76,552 54,602 6,596 C -22,592 -24,308 6,304 Z
        M 104,682 C 82,676 68,658 72,622 C 78,578 116,574 136,612 C 160,658 138,692 104,682 Z
        M 12,774 C -18,770 -22,698 -6,662 C 16,618 62,628 76,678 C 92,738 64,778 12,774 Z
        M 148,812 C 116,804 98,792 106,756 C 116,708 168,700 198,742 C 232,790 192,824 148,812 Z
        M 218,908 C 196,906 190,882 202,852 C 218,812 282,806 316,842 C 356,886 292,910 218,908 Z
        M 35,910 C -4,896 -8,842 22,818 C 68,782 142,798 166,842 C 190,888 120,908 35,910 Z
      "
      fill={`url(#${patternId})`}
      fillRule="evenodd"
      stroke="var(--ct-mesh-stroke)"
      strokeWidth="1.05"
    />

    {/* Внутренний деликатный контур вдоль главной дуги */}
    <path
      d="M 442,-20 C 324,68 220,148 168,250 C 120,342 100,398 100,450 C 100,502 120,558 168,650 C 220,752 324,832 442,920"
      fill="none"
      stroke="var(--ct-mesh-inner-stroke)"
      strokeWidth="0.85"
    />

    {/* Бегущие импульсы вдоль основных траекторий */}
    <path
      className="ct-pulse-path"
      d="M 460,-20 C 340,68 235,148 182,250 C 134,342 114,398 114,450 C 114,502 134,558 182,650 C 235,752 340,832 460,920"
    />
    <path
      className="ct-pulse-path ct-pulse-path--delayed"
      d="M 148,88 C 192,76 232,110 198,158 C 168,200 116,192 106,144"
    />
  </svg>
);

export const ConnectomeBackground: React.FC<ConnectomeBackgroundProps> = ({
  isSyncing = false,
  enableParallax = true,
}) => {
  const baseId = useId();
  const layerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!enableParallax) return;

    const prefersReduced = window.matchMedia(
      "(prefers-reduced-motion: reduce)"
    ).matches;
    const isTouchDevice = window.matchMedia(
      "(hover: none), (pointer: coarse)"
    ).matches;
    if (prefersReduced || isTouchDevice) return;

    let rafId = 0;

    const handleMouseMove = (event: MouseEvent) => {
      cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => {
        if (!layerRef.current) return;
        const nx = event.clientX / window.innerWidth - 0.5;
        const ny = event.clientY / window.innerHeight - 0.5;
        const tx = (-nx * 14).toFixed(2);
        const ty = (-ny * 10).toFixed(2);
        layerRef.current.style.transform = `translate3d(${tx}px, ${ty}px, 0)`;
      });
    };

    window.addEventListener("mousemove", handleMouseMove, { passive: true });
    return () => {
      cancelAnimationFrame(rafId);
      window.removeEventListener("mousemove", handleMouseMove);
    };
  }, [enableParallax]);

  return (
    <div
      className={`ct-bg-root ${isSyncing ? "ct-bg-root--syncing" : ""}`}
      aria-hidden="true"
    >
      <div ref={layerRef} className="ct-mesh-layer">
        <MembraneSvg
          side="left"
          patternId={`${baseId}-stipple-left`}
          gradId={`${baseId}-grad-left`}
        />
        <MembraneSvg
          side="right"
          patternId={`${baseId}-stipple-right`}
          gradId={`${baseId}-grad-right`}
        />
      </div>
      <div className="ct-grain" />
    </div>
  );
};
