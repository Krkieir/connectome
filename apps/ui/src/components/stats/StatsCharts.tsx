import { useEffect, useMemo, useState } from "react";
import { Pause, Play, TrendingUp } from "lucide-react";
import type { ArchiveStats } from "../../api/types";
import { getProviderColor, getProviderLabel } from "../../utils/providers";
import { useTranslator } from "../../i18n";
import { statsDict } from "../../i18n/locales/stats";
import { type CostMode, formatCompact, formatNum, pickCost } from "./statsFormat";

interface StatsChartsProps {
  stats: ArchiveStats;
  costMode: CostMode;
  fmtMoney: (usd: number) => string;
  onSelectChat: (chatId: string) => void;
  onFilterProject: (projectId: string) => void;
}

type ScatterMode = "msgs_cost" | "user_asst";

export function StatsCharts({
  stats,
  costMode,
  fmtMoney,
  onSelectChat,
  onFilterProject,
}: StatsChartsProps) {
  const t = useTranslator(statsDict);
  const [racePlaying, setRacePlaying] = useState(false);
  const [raceIdx, setRaceIdx] = useState(0);
  const [scatterMode, setScatterMode] = useState<ScatterMode>("msgs_cost");

  // 1. Provider Share Migration (100% stacked monthly)
  const providerMigration = useMemo(() => {
    const monthsMap = new Map<string, Map<string, number>>();
    const provSet = new Set<string>();
    for (const pt of stats.monthly_by_provider) {
      provSet.add(pt.provider);
      let m = monthsMap.get(pt.month);
      if (!m) {
        m = new Map<string, number>();
        monthsMap.set(pt.month, m);
      }
      m.set(pt.provider, (m.get(pt.provider) ?? 0) + pt.messages);
    }
    const months = Array.from(monthsMap.keys()).sort();
    const providers = Array.from(provSet);
    return { months, providers, monthsMap };
  }, [stats.monthly_by_provider]);

  // 2. Bar Chart Race frames (cumulative chats by model across months)
  const raceFrames = useMemo(() => {
    const monthMap = new Map<string, Map<string, number>>();
    for (const pt of stats.monthly_by_model) {
      if (pt.model === "unknown") continue;
      let m = monthMap.get(pt.month);
      if (!m) {
        m = new Map<string, number>();
        monthMap.set(pt.month, m);
      }
      m.set(pt.model, (m.get(pt.model) ?? 0) + pt.chats);
    }
    const months = Array.from(monthMap.keys()).sort();
    const cumulative = new Map<string, number>();
    const frames = months.map((month) => {
      const m = monthMap.get(month)!;
      for (const [model, cnt] of m.entries()) {
        cumulative.set(model, (cumulative.get(model) ?? 0) + cnt);
      }
      const items = Array.from(cumulative.entries())
        .map(([model, total]) => ({ model, total }))
        .sort((a, b) => b.total - a.total)
        .slice(0, 7);
      return { month, items };
    });
    return frames;
  }, [stats.monthly_by_model]);

  useEffect(() => {
    if (raceIdx >= raceFrames.length && raceFrames.length > 0) {
      setRaceIdx(raceFrames.length - 1);
    }
  }, [raceFrames.length, raceIdx]);

  useEffect(() => {
    if (!racePlaying || raceFrames.length <= 1) return;
    const id = window.setInterval(() => {
      setRaceIdx((prev) => {
        if (prev + 1 >= raceFrames.length) {
          setRacePlaying(false);
          return prev;
        }
        return prev + 1;
      });
    }, 650);
    return () => window.clearInterval(id);
  }, [racePlaying, raceFrames.length]);

  // 3. Project Gantt Timeline
  const ganttData = useMemo(() => {
    const projects = (stats.project_stats ?? []).filter(
      (p) => p.first_activity_at != null && p.last_activity_at != null,
    );
    if (projects.length === 0) return null;
    const minTs = Math.min(...projects.map((p) => p.first_activity_at!));
    const maxTs = Math.max(...projects.map((p) => p.last_activity_at!));
    const span = Math.max(86_400, maxTs - minTs);
    return {
      minTs,
      maxTs,
      span,
      projects: projects.slice(0, 12),
    };
  }, [stats.project_stats]);

  // 4. Scatter Plot points
  const scatter = useMemo(() => {
    const pts = stats.scatter_points ?? [];
    if (pts.length === 0) return null;
    const W = 520;
    const H = 220;
    const PAD = 28;
    const xs = pts.map((p) =>
      scatterMode === "msgs_cost" ? p.message_count : p.avg_user_chars,
    );
    const ys = pts.map((p) =>
      scatterMode === "msgs_cost"
        ? pickCost(costMode, p.cost_direct_usd, p.cost_cached_usd, p.cost_context_usd)
        : p.avg_assistant_chars,
    );
    const maxX = Math.max(1, ...xs);
    const maxY = Math.max(scatterMode === "msgs_cost" ? 1e-6 : 1, ...ys);
    return { W, H, PAD, maxX, maxY, pts, xs, ys };
  }, [stats.scatter_points, scatterMode, costMode]);

  const currentFrame = raceFrames[raceIdx] ?? null;
  const maxRaceVal = Math.max(1, ...(currentFrame?.items.map((i) => i.total) ?? [1]));

  return (
    <>
      <div className="gem-stats-section-title">
        <TrendingUp size={16} />
        <h3>{t("chartsSectionTitle")}</h3>
      </div>

      <div className="gem-stats-grid-2">
        {/* Provider Share Migration (100% stacked) */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("providerMigrationTitle")}</h4>
            <span className="gem-stats-muted">{t("providerMigrationSub")}</span>
          </div>
          {providerMigration.months.length === 0 ? (
            <div className="gem-stats-empty">{t("noData")}</div>
          ) : (
            <>
              <div className="gem-stats-inline-legend" style={{ marginBottom: 6 }}>
                {providerMigration.providers.map((p) => (
                  <span key={p} className="gem-inline-legend-item">
                    <span
                      className="gem-legend-dot"
                      style={{ backgroundColor: getProviderColor(p) }}
                    />
                    {getProviderLabel(p)}
                  </span>
                ))}
              </div>
              <div className="gem-stats-stacked-bars">
                {providerMigration.months.map((month) => {
                  const m = providerMigration.monthsMap.get(month)!;
                  let total = 0;
                  for (const v of m.values()) total += v;
                  if (total === 0) return null;
                  return (
                    <div key={month} className="gem-stacked-col">
                      <div className="gem-stacked-track">
                        <div className="gem-stacked-stack" style={{ height: "100%" }}>
                          {providerMigration.providers.map((p) => {
                            const val = m.get(p) ?? 0;
                            if (val === 0) return null;
                            const pct = (val / total) * 100;
                            return (
                              <div
                                key={p}
                                style={{
                                  height: `${pct}%`,
                                  backgroundColor: getProviderColor(p),
                                }}
                                title={t("providerMigrationTooltip", {
                                  month,
                                  provider: getProviderLabel(p),
                                  pct: Math.round(pct),
                                  count: formatNum(val),
                                })}
                              />
                            );
                          })}
                        </div>
                      </div>
                      <span className="gem-stats-bar-lbl">
                        {providerMigration.months.length <= 16 ? month.slice(2) : ""}
                      </span>
                    </div>
                  );
                })}
              </div>
            </>
          )}
        </div>

        {/* Scatter Plot */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("scatterTitle")}</h4>
            <div className="gem-stats-segmented small">
              <button
                type="button"
                className={scatterMode === "msgs_cost" ? "active" : ""}
                onClick={() => setScatterMode("msgs_cost")}
              >
                {t("scatterMsgsCost")}
              </button>
              <button
                type="button"
                className={scatterMode === "user_asst" ? "active" : ""}
                onClick={() => setScatterMode("user_asst")}
              >
                {t("scatterUserAsst")}
              </button>
            </div>
          </div>
          {!scatter ? (
            <div className="gem-stats-empty">{t("noData")}</div>
          ) : (
            <svg viewBox={`0 0 ${scatter.W} ${scatter.H}`} style={{ width: "100%", height: "auto" }}>
              <line
                x1={scatter.PAD}
                y1={scatter.H - scatter.PAD}
                x2={scatter.W - 10}
                y2={scatter.H - scatter.PAD}
                stroke="var(--gem-sys-color--outline-variant)"
                strokeWidth="1"
              />
              <line
                x1={scatter.PAD}
                y1={10}
                x2={scatter.PAD}
                y2={scatter.H - scatter.PAD}
                stroke="var(--gem-sys-color--outline-variant)"
                strokeWidth="1"
              />
              <text
                x={scatter.W - 12}
                y={scatter.H - 8}
                textAnchor="end"
                fill="var(--gem-sys-color--on-surface-low)"
                fontSize="10"
              >
                {scatterMode === "msgs_cost"
                  ? t("scatterMaxMsgs", { val: formatNum(scatter.maxX) })
                  : t("scatterMaxChars", { val: formatCompact(scatter.maxX) })}
              </text>
              <text
                x={scatter.PAD + 6}
                y={18}
                fill="var(--gem-sys-color--on-surface-low)"
                fontSize="10"
              >
                {scatterMode === "msgs_cost"
                  ? fmtMoney(scatter.maxY)
                  : t("scatterChars", { val: formatCompact(scatter.maxY) })}
              </text>
              {scatter.pts.map((pt, idx) => {
                const cx =
                  scatter.PAD + (scatter.xs[idx] / scatter.maxX) * (scatter.W - scatter.PAD - 16);
                const cy =
                  scatter.H -
                  scatter.PAD -
                  (scatter.ys[idx] / scatter.maxY) * (scatter.H - scatter.PAD - 16);
                return (
                  <circle
                    key={pt.chat_id}
                    cx={cx}
                    cy={cy}
                    r={4.2}
                    fill={getProviderColor(pt.provider)}
                    fillOpacity={0.78}
                    style={{ cursor: "pointer" }}
                    onClick={() => onSelectChat(pt.chat_id)}
                  >
                    <title>
                      {scatterMode === "msgs_cost"
                        ? t("scatterTooltipMsgs", {
                            title: pt.title,
                            count: pt.message_count,
                            cost: fmtMoney(scatter.ys[idx]),
                          })
                        : t("scatterTooltipUA", {
                            title: pt.title,
                            user: Math.round(pt.avg_user_chars),
                            asst: Math.round(pt.avg_assistant_chars),
                          })}
                    </title>
                  </circle>
                );
              })}
            </svg>
          )}
        </div>
      </div>

      {/* Bar Chart Race + Project Gantt */}
      {(raceFrames.length > 0 || ganttData) && (
        <div className="gem-stats-grid-2">
          {raceFrames.length > 0 && currentFrame && (
            <div className="gem-stats-card">
              <div className="gem-stats-card-head">
                <h4>{t("raceTitle", { month: currentFrame.month })}</h4>
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <button
                    type="button"
                    className="gem-icon-btn"
                    onClick={() => {
                      if (!racePlaying && raceIdx >= raceFrames.length - 1) setRaceIdx(0);
                      setRacePlaying((p) => !p);
                    }}
                    title={racePlaying ? t("pause") : t("play")}
                  >
                    {racePlaying ? <Pause size={14} /> : <Play size={14} />}
                  </button>
                  <input
                    type="range"
                    min={0}
                    max={Math.max(0, raceFrames.length - 1)}
                    value={raceIdx}
                    onChange={(e) => {
                      setRacePlaying(false);
                      setRaceIdx(Number(e.target.value));
                    }}
                    style={{ width: 96 }}
                  />
                </div>
              </div>
              <div className="gem-stats-hbar-list compact">
                {currentFrame.items.map((it) => {
                  const pct = Math.max(4, Math.round((it.total / maxRaceVal) * 100));
                  return (
                    <div key={it.model} className="gem-hbar-item">
                      <div className="gem-hbar-meta">
                        <span className="gem-hbar-name">{it.model}</span>
                        <span className="gem-hbar-val">{formatNum(it.total)} {t("chatsShort")}</span>
                      </div>
                      <div className="gem-hbar-track">
                        <div className="gem-hbar-fill accent" style={{ width: `${pct}%` }} />
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {ganttData && (
            <div className="gem-stats-card">
              <div className="gem-stats-card-head">
                <h4>{t("ganttTitle")}</h4>
                <span className="gem-stats-muted">{t("clickToFilter")}</span>
              </div>
              <div className="gem-stats-hbar-list compact">
                {ganttData.projects.map((p) => {
                  const startPct = ((p.first_activity_at! - ganttData.minTs) / ganttData.span) * 100;
                  const widthPct = Math.max(
                    3,
                    ((p.last_activity_at! - p.first_activity_at!) / ganttData.span) * 100,
                  );
                  const d1 = new Date(p.first_activity_at! * 1000).toISOString().slice(0, 10);
                  const d2 = new Date(p.last_activity_at! * 1000).toISOString().slice(0, 10);
                  return (
                    <button
                      key={p.project_id}
                      type="button"
                      className="gem-hbar-item clickable"
                      onClick={() => onFilterProject(p.project_id)}
                      title={t("ganttTooltip", {
                        name: p.name,
                        d1,
                        d2,
                        chats: p.chats,
                        cost: fmtMoney(pickCost(costMode, p.cost_direct_usd, p.cost_cached_usd, p.cost_context_usd)),
                      })}
                    >
                      <div className="gem-hbar-meta">
                        <span className="gem-hbar-name">{p.name}</span>
                        <span className="gem-hbar-val">{p.chats} {t("chatsShort")}</span>
                      </div>
                      <div className="gem-hbar-track" style={{ position: "relative" }}>
                        <div
                          className="gem-hbar-fill tag"
                          style={{
                            position: "absolute",
                            left: `${Math.min(97, startPct)}%`,
                            width: `${Math.min(100 - Math.min(97, startPct), widthPct)}%`,
                          }}
                        />
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </div>
      )}
    </>
  );
}
