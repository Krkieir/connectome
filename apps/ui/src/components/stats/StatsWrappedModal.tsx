import { useState } from "react";
import { Check, ChevronLeft, ChevronRight, Copy, Download, Sparkles, X } from "lucide-react";
import type { ArchiveStats } from "../../api/types";
import { getProviderLabel } from "../../utils/providers";
import {
  type CostMode,
  COST_MODE_LABELS,
  formatCompact,
  formatDateRu,
  formatNum,
  pickCost,
} from "./statsFormat";

interface StatsWrappedModalProps {
  stats: ArchiveStats;
  costMode: CostMode;
  fmtMoney: (usd: number) => string;
  onClose: () => void;
}

export function StatsWrappedModal({
  stats,
  costMode,
  fmtMoney,
  onClose,
}: StatsWrappedModalProps) {
  const [slide, setSlide] = useState(0);
  const [copied, setCopied] = useState(false);

  const ov = stats.overview;
  const w = stats.wrapped;
  const totalCost = pickCost(
    costMode,
    ov.estimated_cost_direct_usd,
    ov.estimated_cost_cached_usd,
    ov.estimated_cost_context_usd,
  );

  const slides = [
    {
      kicker: "ТВОЙ АРХЕТИП",
      title: w?.archetype_title ?? "Исследователь ИИ",
      big: w?.peak_hour != null ? `${String(w.peak_hour).padStart(2, "0")}:00` : "—",
      sub: w?.archetype_desc ?? "Твой архив говорит сам за себя.",
      extra: `Ночных сообщений: ${Math.round(w?.night_share_pct ?? 0)}%`,
    },
    {
      kicker: "МАСШТАБ ПЕРЕПИСКИ",
      title: `${formatNum(ov.total_chats)} чатов · ${formatNum(ov.total_messages)} сообщений`,
      big: `${formatNum(w?.book_pages ?? Math.round(ov.total_chars / 2000))} стр.`,
      sub: `Это примерно ${(w?.war_and_peace_x ?? ov.total_chars / 3_100_000).toFixed(2)}× «Войны и мира»`,
      extra: `~${formatCompact(ov.estimated_tokens)} токенов · кириллица ${Math.round(ov.cyrillic_share_pct ?? 0)}%`,
    },
    {
      kicker: `ОЦЕНКА В API (${COST_MODE_LABELS[costMode].toUpperCase()})`,
      title: w?.favorite_provider
        ? `Любимый провайдер: ${getProviderLabel(w.favorite_provider)}`
        : "Провайдеры",
      big: fmtMoney(totalCost),
      sub: ov.most_expensive_day
        ? `Рекордный день: ${formatDateRu(ov.most_expensive_day.date)} (${fmtMoney(
            pickCost(
              costMode,
              ov.most_expensive_day.direct_usd,
              ov.most_expensive_day.cached_usd,
              ov.most_expensive_day.context_usd,
            ),
          )})`
        : "Нет рекордного дня",
      extra: w?.favorite_model ? `Топ модель: ${w.favorite_model}` : "Модели не указаны",
    },
    {
      kicker: "ПРОЕКТЫ И КОД",
      title: w?.top_project_name ? `Главный проект: ${w.top_project_name}` : "Свободное исследование",
      big: w?.top_language ? w.top_language.toUpperCase() : `${ov.chats_with_code} чат.`,
      sub: `Серия активности: ${ov.longest_streak_days} дн. подряд · ${ov.active_days_count} активных дней`,
      extra: `Связей в графе: ${formatNum(stats.graph_stats.total_edges)}`,
    },
  ];

  const cur = slides[slide];

  const buildMarkdown = () => {
    const lines = [
      `# Connectome Wrapped`,
      ``,
      `- **Архетип:** ${w?.archetype_title ?? "—"} — ${w?.archetype_desc ?? ""}`,
      `- **Чатов / сообщений:** ${formatNum(ov.total_chats)} / ${formatNum(ov.total_messages)}`,
      `- **Объём текста:** ${formatNum(ov.total_chars)} симв. (~${formatNum(w?.book_pages ?? 0)} стр., ${(w?.war_and_peace_x ?? 0).toFixed(2)}× «Война и мир»)`,
      `- **Токенов (с учётом кириллицы):** ~${formatNum(ov.estimated_tokens)}`,
      `- **Оценка в API (${COST_MODE_LABELS[costMode]}):** ${fmtMoney(totalCost)}`,
      w?.favorite_provider ? `- **Любимый провайдер:** ${getProviderLabel(w.favorite_provider)}` : "",
      w?.favorite_model ? `- **Любимая модель:** ${w.favorite_model}` : "",
      w?.top_project_name ? `- **Главный проект:** ${w.top_project_name}` : "",
      w?.top_language ? `- **Главный язык кода:** ${w.top_language}` : "",
      `- **Рекордная серия:** ${ov.longest_streak_days} дн.`,
      ov.most_productive_day
        ? `- **Самый болтливый день:** ${formatDateRu(ov.most_productive_day.date)} (${ov.most_productive_day.messages} сообщ.)`
        : "",
    ].filter(Boolean);
    return lines.join("\n");
  };

  const handleCopyMd = async () => {
    try {
      await navigator.clipboard.writeText(buildMarkdown());
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // ignore clipboard errors
    }
  };

  const handleDownloadPng = () => {
    const canvas = document.createElement("canvas");
    canvas.width = 1080;
    canvas.height = 680;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const grad = ctx.createLinearGradient(0, 0, canvas.width, canvas.height);
    grad.addColorStop(0, "#101828");
    grad.addColorStop(0.55, "#1b2a4a");
    grad.addColorStop(1, "#2b2152");
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, canvas.width, canvas.height);

    ctx.fillStyle = "rgba(138, 180, 248, 0.12)";
    ctx.beginPath();
    ctx.arc(920, 120, 220, 0, Math.PI * 2);
    ctx.fill();

    ctx.fillStyle = "#93c5fd";
    ctx.font = "600 22px system-ui, -apple-system, sans-serif";
    ctx.fillText("CONNECTOME WRAPPED", 72, 86);

    ctx.fillStyle = "#f8fafc";
    ctx.font = "700 54px system-ui, -apple-system, sans-serif";
    ctx.fillText(w?.archetype_title ?? "Итоги архива", 72, 168);

    ctx.fillStyle = "#cbd5e1";
    ctx.font = "400 24px system-ui, -apple-system, sans-serif";
    ctx.fillText(w?.archetype_desc ?? "", 72, 214);

    const cards = [
      ["ЧАТОВ", formatNum(ov.total_chats)],
      ["СООБЩЕНИЙ", formatNum(ov.total_messages)],
      ["ОБЪЁМ", `${formatNum(w?.book_pages ?? Math.round(ov.total_chars / 2000))} стр.`],
      ["API ОЦЕНКА", fmtMoney(totalCost)],
      ["ТОП ПРОЕКТ", w?.top_project_name ?? "—"],
      ["ТОП ЯЗЫК", w?.top_language ?? "—"],
    ];

    cards.forEach(([lbl, val], idx) => {
      const col = idx % 3;
      const row = Math.floor(idx / 3);
      const x = 72 + col * 316;
      const y = 278 + row * 144;
      ctx.fillStyle = "rgba(255,255,255,0.08)";
      ctx.beginPath();
      ctx.roundRect(x, y, 294, 120, 18);
      ctx.fill();
      ctx.fillStyle = "#94a3b8";
      ctx.font = "600 16px system-ui, -apple-system, sans-serif";
      ctx.fillText(lbl, x + 22, y + 40);
      ctx.fillStyle = "#ffffff";
      ctx.font = "700 32px system-ui, -apple-system, sans-serif";
      const safe = val.length > 14 ? `${val.slice(0, 13)}…` : val;
      ctx.fillText(safe, x + 22, y + 88);
    });

    ctx.fillStyle = "#94a3b8";
    ctx.font = "500 18px system-ui, -apple-system, sans-serif";
    ctx.fillText(
      `Серия: ${ov.longest_streak_days} дн. · Активных дней: ${ov.active_days_count} · Токенов: ~${formatCompact(ov.estimated_tokens)}`,
      72,
      620,
    );

    const url = canvas.toDataURL("image/png");
    const a = document.createElement("a");
    a.href = url;
    a.download = "connectome-wrapped.png";
    a.click();
  };

  return (
    <div
      style={{
        position: "fixed",
        inset: 0,
        zIndex: 1200,
        background: "rgba(0,0,0,0.58)",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        padding:
          "max(20px, env(safe-area-inset-top)) max(20px, env(safe-area-inset-right)) max(20px, env(safe-area-inset-bottom)) max(20px, env(safe-area-inset-left))",
      }}
      onClick={onClose}
    >
      <div
        className="gem-stats-card"
        style={{
          width: "min(620px, 100%)",
          padding: 24,
          gap: 18,
          boxShadow: "0 20px 60px rgba(0,0,0,0.45)",
        }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="gem-stats-card-head">
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <Sparkles size={18} />
            <h4 style={{ fontSize: 16 }}>Connectome Wrapped</h4>
          </div>
          <button type="button" className="gem-icon-btn" onClick={onClose} title="Закрыть">
            <X size={16} />
          </button>
        </div>

        <div
          style={{
            borderRadius: 16,
            padding: "28px 24px",
            background:
              "linear-gradient(135deg, var(--gem-sys-color--primary-container), var(--gem-sys-color--surface-container-high))",
            color: "var(--gem-sys-color--on-surface-strong)",
            display: "flex",
            flexDirection: "column",
            gap: 10,
            minHeight: 220,
            justifyContent: "center",
          }}
        >
          <div style={{ fontSize: 11, fontWeight: 700, letterSpacing: "0.08em", opacity: 0.75 }}>
            {cur.kicker}
          </div>
          <div style={{ fontSize: "clamp(28px, 8vw, 44px)", fontWeight: 700, letterSpacing: "-0.03em", lineHeight: 1.05, overflowWrap: "anywhere" }}>
            {cur.big}
          </div>
          <div style={{ fontSize: 18, fontWeight: 600 }}>{cur.title}</div>
          <div style={{ fontSize: 13, opacity: 0.85 }}>{cur.sub}</div>
          <div style={{ fontSize: 12, opacity: 0.7, marginTop: 4 }}>{cur.extra}</div>
        </div>

        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 10 }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <button
              type="button"
              className="gem-icon-btn"
              onClick={() => setSlide((s) => (s - 1 + slides.length) % slides.length)}
              title="Назад"
            >
              <ChevronLeft size={16} />
            </button>
            <span className="gem-stats-muted" style={{ fontSize: 12 }}>
              {slide + 1} / {slides.length}
            </span>
            <button
              type="button"
              className="gem-icon-btn"
              onClick={() => setSlide((s) => (s + 1) % slides.length)}
              title="Вперёд"
            >
              <ChevronRight size={16} />
            </button>
          </div>

          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <button type="button" className="gem-btn-secondary" onClick={() => void handleCopyMd()}>
              {copied ? <Check size={14} /> : <Copy size={14} />}
              <span>{copied ? "Скопировано" : "Markdown"}</span>
            </button>
            <button type="button" className="gem-btn-secondary" onClick={handleDownloadPng}>
              <Download size={14} />
              <span>PNG</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
