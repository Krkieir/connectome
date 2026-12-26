import { Compass, Flame, History, Moon, Network, Scale, Zap } from "lucide-react";
import type { ArchiveStats } from "../../api/types";
import { getProviderColor, getProviderLabel } from "../../utils/providers";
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
        <h3>Баттл моделей и «что если бы…»</h3>
      </div>

      <div className="gem-stats-grid-2">
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>Сколько бы стоил архив на других моделях</h4>
            {exact && exact.chats_with_exact_tokens > 0 && (
              <span className="gem-stats-muted">
                точн. usage: {exact.chats_with_exact_tokens} чат.
              </span>
            )}
          </div>
          {whatIf.length === 0 ? (
            <div className="gem-stats-empty">Нет данных</div>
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
                        title={`$${w.input_per_1m} in / $${w.output_per_1m} out per 1M`}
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
            <h4>Баттл моделей</h4>
            <span className="gem-stats-muted">код/1K · think · переген. · $/чат</span>
          </div>
          {battle.length === 0 ? (
            <div className="gem-stats-empty">Нет данных</div>
          ) : (
            <div className="gem-stats-top-list">
              {battle.slice(0, 8).map((b) => (
                <div key={`${b.provider}:${b.model}`} className="gem-top-chat-row" style={{ cursor: "default" }}>
                  <span
                    className="gem-legend-dot"
                    style={{ backgroundColor: getProviderColor(b.provider) }}
                  />
                  <span className="gem-top-title" title={`${b.model} (${b.chats} чат., ср. ответ ${Math.round(b.avg_reply_chars)} симв.)`}>
                    {b.model}
                  </span>
                  <span className="gem-top-metric">
                    {Math.round(b.code_density)}к · {Math.round(b.thinking_share_pct)}%t · {Math.round(b.regen_ratio * 100)}%r · {fmtMoney(b.avg_cost_cached_usd)}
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
        <h3>Стиль переписки, ритм и любимые темы</h3>
      </div>

      <div className="gem-stats-grid-2">
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>Стиль и темп диалога</h4>
            <span className="gem-stats-muted">
              {rhythm?.peak_hour != null
                ? `пик ${String(rhythm.peak_hour).padStart(2, "0")}:00`
                : ""}
            </span>
          </div>
          {style && (
            <div className="gem-stats-graph-summary">
              <div className="gem-graph-pill">
                <span>Вежливость</span>
                <strong>{formatNum(style.polite_messages)} ({pct100(style.polite_messages)})</strong>
              </div>
              <div className="gem-graph-pill">
                <span>Ошибки / фиксы</span>
                <strong>{formatNum(style.error_fix_messages)} ({pct100(style.error_fix_messages)})</strong>
              </div>
              <div className="gem-graph-pill">
                <span>«Почему / зачем»</span>
                <strong>{formatNum(style.why_messages)} ({pct100(style.why_messages)})</strong>
              </div>
              <div className="gem-graph-pill">
                <span>«Короче / проще»</span>
                <strong>{formatNum(style.brevity_messages)} ({pct100(style.brevity_messages)})</strong>
              </div>
              <div className="gem-graph-pill">
                <span>Капс</span>
                <strong>{formatNum(style.shout_caps_messages)}</strong>
              </div>
              <div className="gem-graph-pill">
                <span>LaTeX / таблицы</span>
                <strong>{formatNum(style.latex_messages)} / {formatNum(style.table_messages)}</strong>
              </div>
            </div>
          )}

          {rhythm && (
            <>
              <div className="gem-stats-subhead">Режим дня и недели</div>
              <div className="gem-stats-graph-summary">
                <div className="gem-graph-pill">
                  <span>Ночь (00–05)</span>
                  <strong>{Math.round(rhythm.night_share_pct)}%</strong>
                </div>
                <div className="gem-graph-pill">
                  <span>Выходные</span>
                  <strong>{Math.round(rhythm.weekend_share_pct)}%</strong>
                </div>
              </div>
            </>
          )}

          {pace && (pace.blitz_gaps + pace.normal_gaps + pace.deep_gaps > 0) && (
            <>
              <div className="gem-stats-subhead">
                <Zap size={12} style={{ verticalAlign: "text-bottom", marginRight: 4 }} />
                Темп (паузы: мед. {formatDuration(pace.median_gap_secs)})
              </div>
              <div className="gem-stats-graph-summary">
                <div className="gem-graph-pill">
                  <span>Блиц (&lt;1м)</span>
                  <strong>{formatNum(pace.blitz_gaps)}</strong>
                </div>
                <div className="gem-graph-pill">
                  <span>Вдумчиво (&gt;15м)</span>
                  <strong>{formatNum(pace.deep_gaps)}</strong>
                </div>
              </div>
            </>
          )}
        </div>

        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>Облако любимых слов и тренды</h4>
            <span className="gem-stats-muted">↑ растёт · ↓ затихает</span>
          </div>
          {keywords.length === 0 ? (
            <div className="gem-stats-empty">Недостаточно текста</div>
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
                    title={`${kw.count} раз в ${kw.chats} чат. (${kw.trend})`}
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
                Пиковые недели («запои»)
              </div>
              <div className="gem-stats-inline-legend">
                {pace.top_burst_weeks.map((bw) => (
                  <span key={bw.week} className="gem-top-badge">
                    {bw.week}: {bw.messages} сообщ.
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
            <h3>Археология архива и оптимизация</h3>
          </div>

          <div className="gem-stats-grid-2">
            {(onThisDay.length > 0 || forgotten.length > 0) && (
              <div className="gem-stats-card">
                {onThisDay.length > 0 && (
                  <>
                    <div className="gem-stats-card-head">
                      <h4>В этот день год назад</h4>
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
                    <div className="gem-stats-subhead">Забытые жемчужины (&gt;120 дн. назад)</div>
                    <div className="gem-stats-hubs">
                      {forgotten.slice(0, 5).map((c) => (
                        <button key={c.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(c.chat_id)}>
                          <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(c.provider) }} />
                          <span className="gem-top-title">{c.custom_title || c.title}</span>
                          <span className="gem-top-metric">{c.message_count} сообщ.</span>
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
                      <h4>Самые «жирные» по контексту</h4>
                      <span className="gem-stats-muted">можно разбить</span>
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
                            <span className="gem-top-metric">{overheadPct}% контекст · {fmtMoney(c.cost_context_usd ?? 0)}</span>
                          </button>
                        );
                      })}
                    </div>
                  </>
                )}
                {reentry.length > 0 && (
                  <>
                    <div className="gem-stats-subhead">Возвращался спустя недели</div>
                    <div className="gem-stats-hubs">
                      {reentry.slice(0, 4).map((c) => (
                        <button key={c.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(c.chat_id)}>
                          <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(c.provider) }} />
                          <span className="gem-top-title">{c.custom_title || c.title}</span>
                          <span className="gem-top-metric">пауза {Math.round(c.max_gap_days)} дн.</span>
                        </button>
                      ))}
                    </div>
                  </>
                )}
                {dense.length > 0 && (
                  <>
                    <div className="gem-stats-subhead">
                      <Compass size={12} style={{ verticalAlign: "text-bottom", marginRight: 4 }} />
                      Самые плотные (код / LaTeX / таблицы)
                    </div>
                    <div className="gem-stats-hubs">
                      {dense.slice(0, 3).map((c) => (
                        <button key={c.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(c.chat_id)}>
                          <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(c.provider) }} />
                          <span className="gem-top-title">{c.custom_title || c.title}</span>
                          <span className="gem-top-metric">{formatCompact(c.total_chars)} симв.</span>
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
              Магия графа: мосты, острова и кросс-провайдерные связки
            </h4>
          </div>
          <div className="gem-stats-graph-summary">
            <div className="gem-graph-pill">
              <span>Компонент / островов</span>
              <strong>{formatNum(gi.connected_components)} ({formatNum(gi.isolated_clusters)} малых)</strong>
            </div>
            <div className="gem-graph-pill">
              <span>Крупнейший кластер</span>
              <strong>{formatNum(gi.largest_component_size)} чат.</strong>
            </div>
            <div className="gem-graph-pill">
              <span>Кросс-провайдерных связей</span>
              <strong>{formatNum(gi.cross_provider_edges)}</strong>
            </div>
            <div className="gem-graph-pill">
              <span>Чатов-мостов</span>
              <strong>{formatNum(gi.top_bridge_chats.length)}</strong>
            </div>
          </div>

          {gi.provider_pairs.length > 0 && (
            <>
              <div className="gem-stats-subhead">Связки между провайдерами</div>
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
              <div className="gem-stats-subhead">Топ чатов-мостов</div>
              <div className="gem-stats-hubs">
                {gi.top_bridge_chats.slice(0, 5).map((b) => (
                  <button key={b.chat_id} type="button" className="gem-hub-row" onClick={() => onSelectChat(b.chat_id)}>
                    <span className="gem-legend-dot" style={{ backgroundColor: getProviderColor(b.provider) }} />
                    <span className="gem-top-title">{b.custom_title || b.title}</span>
                    <span className="gem-top-metric">{b.degree} связей</span>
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
