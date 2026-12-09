export function GeminiSparkle({
  size = 24,
  spinning = false,
}: {
  size?: number;
  spinning?: boolean;
}) {
  if (spinning) {
    const ringSize = Math.round(size * 1.85);
    return (
      <span
        className="gem-spark-spinner"
        style={{ width: ringSize, height: ringSize }}
        aria-hidden="true"
      >
        <span className="gem-spark-spinner-ring" />
        <img
          src="/connectome-mark.png"
          width={size}
          height={size}
          alt=""
          className="gemini-sparkle-icon gem-spark-spinner-icon connectome-mark-img"
        />
      </span>
    );
  }

  return (
    <img
      src="/connectome-mark.png"
      width={size}
      height={size}
      alt=""
      aria-hidden="true"
      className="gemini-sparkle-icon connectome-mark-img"
    />
  );
}
