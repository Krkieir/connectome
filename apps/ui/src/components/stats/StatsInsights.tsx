import { Compass, Flame, History, Moon, Network, Scale, Zap } from "lucide-react";
import type { ArchiveStats } from "../../api/types";
import { getProviderColor, getProviderLabel } from "../../utils/providers";
import { useTranslator } from "../../i18n";
import { statsDict } from "../../i18n/locales/stats";
import {
  type CostMode,
  formatCompact,
  formatDateRu,
  formatDuration,
  formatNum,
  pickCost,
} from "./statsFormat";

interface StatsInsightsProps {
  stats: ArchiveStats;
  costMode: CostMode;
  fmtMoney: (usd: number) => string;
  onSelectChat: (chatId: string) => void;
}

export function StatsInsights({
  stats,
  costMode,
  fmtMoney,
  onSelectChat,
}: StatsInsightsProps) {
  const t = useTranslator(statsDict);
  const whatIf = stats.what_if_costs ?? [];
  const maxWhatIf = Math.max(
    1e-9,
    ...whatIf.map((w) => pickCost(costMode, w.direct_usd, w.cached_usd, w.context_usd)),
  );
  const battle = stats.model_battle ?? [];
  const style = stats.style_markers;
  const rhythm = stats.rhythm_summary;
  const pace = stats.pace_stats;
  const keywords = stats.top_keywords ?? [];
  const onThisDay = stats.on_this_day ?? [];
  const forgotten = stats.forgotten_gems ?? [];
  const reentry = stats.reentry_chats ?? [];
  const heavy = stats.heavy_context_chats ?? [];
  const dense = stats.top_chats_by_density ?? [];
  const gi = stats.graph_insights;
  const exact = stats.exact_usage;

  const userDenom = Math.max(1, style?.total_user_messages ?? 0);
  const pct100 = (n: number) => `${Math.round((n / userDenom) * 100)}%`;

  return (
    <>
      {/* 1. What-If Model Calculator & Model Battle */}
      <div className="gem-stats-section-title">
        <Scale size={16} />
        <h3>{t("insightsSectionTitle")}</h3>
      </div>

      <div className="gem-stats-grid-2">
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("whatIfTitle")}</h4>
            {exact && exact.chats_with_exact_tokens > 0 && (
              <span className="gem-stats-muted">
                {t("whatIfExactUsage", { count: exact.chats_with_exact_tokens })}
              </span>
            )}
          </div>
          {whatIf.length === 0 ? (
            <div className="gem-stats-empty">{t("noData")}</div>
          ) : (
            <div className="gem-stats-hbar-list compact">
              {whatIf.slice(0, 10).map((w) => {
                const val = pickCost(costMode, w.direct_usd, w.cached_usd, w.context_usd);
                const pct = val > 0 ? Math.max(3, Math.round((val / maxWhatIf) * 100)) : 0;
                return (
                  <div key={w.label} className="gem-hbar-item">
                    <div className="gem-hbar-meta">
                      <span
                        className="gem-hbar-name"
                        title={t("whatIfRateTitle", { inPrice: w.input_per_1m, outPrice: w.output_per_1m })}
                      >
                        <span
                          className="gem-legend-dot"
                          style={{ backgroundColor: getProviderColor(w.provider) }}
                        />
                        {w.label}
                      </span>
                      <span className="gem-hbar-val">{fmtMoney(val)}</span>
                    </div>
                    <div className="gem-hbar-track">
                      <div
                        className="gem-hbar-fill"
                        style={{
                          width: `${pct}%`,
                          backgroundColor: getProviderColor(w.provider),
                        }}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("modelBattleTitle")}</h4>
            <span className="gem-stats-muted">{t("modelBattleSub")}</span>
          </div>
          {battle.length === 0 ? (
            <div className="gem-stats-empty">{t("noData")}</div>
          ) : (
            <div className="gem-stats-top-list">
              {battle.slice(0, 8).map((b) => (
                <div key={`${b.provider}:${b.model}`} className="gem-top-chat-row" style={{ cursor: "default" }}>
                  <span
                    className="gem-legend-dot"
                    style={{ backgroundColor: getProviderColor(b.provider) }}
                  />
                  <span
                    className="gem-top-title"
                    title={t("modelBattleTitleTip", {
                      model: b.model,
                      chats: b.chats,
                      avg: Math.round(b.avg_reply_chars),
                    })}
                  >
                    {b.model}
                  </span>
                  <span className="gem-top-metric">
                    {Math.round(b.code_density)}{t("modelBattleCodeSuffix")} · {Math.round(b.thinking_share_pct)}%t · {Math.round(b.regen_ratio * 100)}%r · {fmtMoney(b.avg_cost_cached_usd)}
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      {/* 2. Style, Night Owl, Pace & Keywords */}
      <div className="gem-stats-section-title">
        <Moon size={16} />
        <h3>{t("styleSectionTitle")}</h3>
      </div>

      <div className="gem-stats-grid-2">
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("stylePaceTitle")}</h4>
            <span className="gem-stats-muted">
              {rhythm?.peak_hour != null
                ? `${t("peakPrefix")} ${String(rhythm.peak_hour).padStart(2, "0")}:00`
                : ""}
            </span>
          </div>
          {style && (
            <div className="gem-stats-graph-summary">
              <div className="gem-graph-pill">
                <span>{t("polite")}</span>
                <strong>{formatNum(style.polite_messages)} ({pct100(style.polite_messages)})</strong>
              </div>
              <div className="gem-graph-pill">
                <span>{t("errorFix")}</span>
                <strong>{formatNum(style.error_fix_messages)} ({pct100(style.error_fix_messages)})</strong>
              </div>
              <div className="gem-graph-pill">
                <span>{t("whyQuestions")}</span>
                <strong>{formatNum(style.why_messages)} ({pct100(style.why_messages)})</strong>
              </div>
              <div className="gem-graph-pill">
                <span>{t("brevity")}</span>
                <strong>{formatNum(style.brevity_messages)} ({pct100(style.brevity_messages)})</strong>
              </div>
              <div className="gem-graph-pill">
                <span>{t("caps")}</span>
                <strong>{formatNum(style.shout_caps_messages)}</strong>
              </div>
              <div className="gem-graph-pill">
                <span>{t("latexTables")}</span>
                <strong>{formatNum(style.latex_messages)} / {formatNum(style.table_messages)}</strong>
              </div>
            </div>
          )}

          {rhythm && (
            <>
              <div className="gem-stats-subhead">{t("dayWeekSchedule")}</div>
              <div className="gem-stats-graph-summary">
                <div className="gem-graph-pill">
                  <span>{t("nightHours")}</span>
                  <strong>{Math.round(rhythm.night_share_pct)}%</strong>
                </div>
                <div className="gem-graph-pill">
                  <span>{t("weekends")}</span>
                  <strong>{Math.round(rhythm.weekend_share_pct)}%</strong>
                </div>
              </div>
            </>
          )}

          {pace && (pace.blitz_gaps + pace.normal_gaps + pace.deep_gaps > 0) && (
            <>
              <div className="gem-stats-subhead">
                <Zap size={12} style={{ verticalAlign: "text-bottom", marginRight: 4 }} />
                {t("paceSub", { median: formatDuration(pace.median_gap_secs) })}
              </div>
              <div className="gem-stats-graph-summary">
                <div className="gem-graph-pill">
                  <span>{t("blitzGaps")}</span>
                  <strong>{formatNum(pace.blitz_gaps)}</strong>
                </div>
                <div className="gem-graph-pill">
                  <span>{t("deepGaps")}</span>
                  <strong>{formatNum(pace.deep_gaps)}</strong>
                </div>
              </div>
            </>
          )}
        </div>

        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("keywordsTitle")}</h4>
            <span className="gem-stats-muted">{t("keywordsSub")}</span>
          </div>
          {keywords.length === 0 ? (
            <div className="gem-stats-empty">{t("notEnoughText")}</div>
          ) : (
            <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
              {keywords.slice(0, 32).map((kw, idx) => {
                const arrow = kw.trend === "rising" ? " ↑" : kw.trend === "fading" ? " ↓" : "";
                const size = idx < 5 ? 14 : idx < 14 ? 12 : 11;
                return (
                  <span
                    key={kw.word}
                    className="gem-top-badge"
                    style={{ fontSize: size }}
                    title={t("keywordTip", { count: kw.count, chats: kw.chats, trend: kw.trend })}
                  >
                    {kw.word}
                    {arrow}
                  </span>
                );
              })}
            </div>
          )}

          {pace && pace.top_burst_weeks.length > 0 && (
            <>
              <div className="gem-stats-subhead">
                <Flame size={12} style={{ verticalAlign: "text-bottom", marginRight: 4 }} />
                {t("burstWeeksTitle")}
              </div>
              <div className="gem-stats-inline-legend">
                {pace.top_burst_weeks.map((bw) => (
                  <span key={bw.week} className="gem-top-badge">
                    {t("burstWeekItem", { week: bw.week, messages: bw.messages })}
                  </span>
                ))}
              </div>
            </>
          )}
        </div>
      </div>

      {/* 3. Archaeology & Optimization */}
      {(onThisDay.length > 0 || forgotten.length > 0 || reentry.length > 0 || heavy.length > 0 || dense.length > 0) && (
        <>
          <div className="gem-stats-section-title">
            <History size={16} />
            <h3>{t("archaeologyTitle")}</h3>
          </div>

          <div className="gem-stats-grid-2">
            {(onThisDay.length > 0 || forgotten.length > 0) && (
              <div className="gem-stats-card">
                {onThisDay.length > 0 && (
                  <>
                    <div className="gem-stats-card-head">
                      <h4>{t("onThisDayTitle")}</h4>
                    </div>
                    <div className="gem-stats-hubs">
                      {onThisDay.slice(0, 4).map((c) => (
                        <button key={c.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(c.chat_id)}>
                          <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(c.provider) }} />
                          <span className="gem-top-title">{c.custom_title || c.title}</span>
                          <span className="gem-top-metric">{formatDateRu(c.updated_at)}</span>
                        </button>
                      ))}
                    </div>
                  </>
                )}
                {forgotten.length > 0 && (
                  <>
                    <div className="gem-stats-subhead">{t("forgottenGemsTitle")}</div>
                    <div className="gem-stats-hubs">
                      {forgotten.slice(0, 5).map((c) => (
                        <button key={c.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(c.chat_id)}>
                          <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(c.provider) }} />
                          <span className="gem-top-title">{c.custom_title || c.title}</span>
                          <span className="gem-top-metric">{c.message_count} {t("messagesShort")}</span>
                        </button>
                      ))}
                    </div>
                  </>
                )}
              </div>
            )}

            {(heavy.length > 0 || reentry.length > 0 || dense.length > 0) && (
              <div className="gem-stats-card">
                {heavy.length > 0 && (
                  <>
                    <div className="gem-stats-card-head">
                      <h4>{t("heavyContextTitle")}</h4>
                      <span className="gem-stats-muted">{t("canSplit")}</span>
                    </div>
                    <div className="gem-stats-hubs">
                      {heavy.slice(0, 4).map((c) => {
                        const overheadPct =
                          c.cost_context_usd && c.cost_context_usd > 0
                            ? Math.round(
                                ((c.cost_context_usd - (c.cost_direct_usd ?? 0)) /
                                  c.cost_context_usd) *
                                  100,
                              )
                            : 0;
                        return (
                          <button key={c.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(c.chat_id)}>
                            <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(c.provider) }} />
                            <span className="gem-top-title">{c.custom_title || c.title}</span>
                            <span className="gem-top-metric">
                              {t("heavyContextMetric", {
                                pct: overheadPct,
                                cost: fmtMoney(c.cost_context_usd ?? 0),
                              })}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </>
                )}
                {reentry.length > 0 && (
                  <>
                    <div className="gem-stats-subhead">{t("reentryTitle")}</div>
                    <div className="gem-stats-hubs">
                      {reentry.slice(0, 4).map((c) => (
                        <button key={c.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(c.chat_id)}>
                          <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(c.provider) }} />
                          <span className="gem-top-title">{c.custom_title || c.title}</span>
                          <span className="gem-top-metric">{t("reentryPause", { days: Math.round(c.max_gap_days) })}</span>
                        </button>
                      ))}
                    </div>
                  </>
                )}
                {dense.length > 0 && (
                  <>
                    <div className="gem-stats-subhead">
                      <Compass size={12} style={{ verticalAlign: "text-bottom", marginRight: 4 }} />
                      {t("denseChatsTitle")}
                    </div>
                    <div className="gem-stats-hubs">
                      {dense.slice(0, 3).map((c) => (
                        <button key={c.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(c.chat_id)}>
                          <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(c.provider) }} />
                          <span className="gem-top-title">{c.custom_title || c.title}</span>
                          <span className="gem-top-metric">{formatCompact(c.total_chars)} {t("charsShort")}</span>
                        </button>
                      ))}
                    </div>
                  </>
                )}
              </div>
            )}
          </div>
        </>
      )}

      {/* 4. Graph Magic: Bridges, Islands & Cross-Provider Links */}
      {gi && (gi.connected_components > 0 || gi.cross_provider_edges > 0 || gi.top_bridge_chats.length > 0) && (
        <div className="gem-stats-card gem-stats-full">
          <div className="gem-stats-card-head">
            <h4>
              <Network size={15} style={{ verticalAlign: "text-bottom", marginRight: 6 }} />
              {t("graphMagicTitle")}
            </h4>
          </div>
          <div className="gem-stats-graph-summary">
            <div className="gem-graph-pill">
              <span>{t("componentsIslands")}</span>
              <strong>
                {t("clustersSmall", {
                  total: formatNum(gi.connected_components),
                  small: formatNum(gi.isolated_clusters),
                })}
              </strong>
            </div>
            <div className="gem-graph-pill">
              <span>{t("largestCluster")}</span>
              <strong>{formatNum(gi.largest_component_size)} {t("chatsShort")}</strong>
            </div>
            <div className="gem-graph-pill">
              <span>{t("crossProviderEdges")}</span>
              <strong>{formatNum(gi.cross_provider_edges)}</strong>
            </div>
            <div className="gem-graph-pill">
              <span>{t("bridgeChats")}</span>
              <strong>{formatNum(gi.top_bridge_chats.length)}</strong>
            </div>
          </div>

          {gi.provider_pairs.length > 0 && (
            <>
              <div className="gem-stats-subhead">{t("providerLinksTitle")}</div>
              <div className="gem-stats-inline-legend">
                {gi.provider_pairs.slice(0, 8).map((pp) => (
                  <span key={`${pp.provider_a}:${pp.provider_b}`} className="gem-top-badge">
                    {getProviderLabel(pp.provider_a)} ↔ {getProviderLabel(pp.provider_b)}: {pp.edges}
                  </span>
                ))}
              </div>
            </>
          )}

          {gi.top_bridge_chats.length > 0 && (
            <>
              <div className="gem-stats-subhead">{t("topBridgeChatsTitle")}</div>
              <div className="gem-stats-hubs">
                {gi.top_bridge_chats.slice(0, 5).map((b) => (
                  <button key={b.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(b.chat_id)}>
                    <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(b.provider) }} />
                    <span className="gem-top-title">{b.custom_title || b.title}</span>
                    <span className="gem-top-metric">{b.degree} {t("linksSuffix")}</span>
                  </button>
                ))}
              </div>
            </>
          )}
        </div>
      )}
    </>
  );
}
