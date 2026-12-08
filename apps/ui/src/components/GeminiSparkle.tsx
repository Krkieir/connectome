import { useId } from "react";

export function GeminiSparkle({ size = 24 }: { size?: number }) {
  const gradId = useId().replace(/:/g, "_");
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
      className="gemini-sparkle-icon"
    >
      <defs>
        <linearGradient id={gradId} x1="0%" y1="0%" x2="100%" y2="100%">
          <stop offset="0%" stopColor="#9168c0" />
          <stop offset="50%" stopColor="#5684d1" />
          <stop offset="100%" stopColor="#1ba1e3" />
        </linearGradient>
      </defs>
      <path
        d="M12 2C12.3 7.5 16.5 11.7 22 12C16.5 12.3 12.3 16.5 12 22C11.7 16.5 7.5 12.3 2 12C7.5 11.7 11.7 7.5 12 2Z"
        fill={`url(#${gradId})`}
      />
    </svg>
  );
}
