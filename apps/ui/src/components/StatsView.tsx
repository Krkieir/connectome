import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Activity,
  Bot,
  Calendar,
  Clock,
  Code2,
  DollarSign,
  FileText,
  Flame,
  FolderKanban,
  GitBranch,
  Image as ImageIcon,
  Layers,
  MessageSquare,
  Network,
  Pin,
  RefreshCw,
  Sparkles,
  Tag,
  User,
  Users,
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ArchiveStats,
  DailyActivityPoint,
  StatsQuery,
  TopChatItem,
} from "../api/types";
import { toneVar } from "../utils/palette";
import { getProviderColor, getProviderLabel } from "../utils/providers";
import { type ArchiveFilter, periodStart } from "../utils/archiveFilter";
import { useTranslator } from "../i18n";
import { statsDict } from "../i18n/locales/stats";
import {
  type CostMode,
  type Currency,
  formatCompact,
  formatDateRu,
  formatDeltaPct,
  formatDuration,
  formatMoney,
  formatNum,
  getCostModeHint,
  getCostModeLabel,
  pickCost,
} from "./stats/statsFormat";
import { StatsCharts } from "./stats/StatsCharts";
import { StatsInsights } from "./stats/StatsInsights";
import { StatsWrappedModal } from "./stats/StatsWrappedModal";

interface StatsViewProps {
  client: ApiClient;
  refreshSignal: number;
  filter: ArchiveFilter;
  onFilterChange: (next: ArchiveFilter) => void;
  onSelectChat: (chatId: string) => void;
  onSearchDate?: (date: string) => void;
}

type TimelineGranularity = "day" | "week" | "month";
type TimelineMetric = "messages" | "chats" | "chars";
type ProviderMetric = "chats" | "messages" | "chars" | "cost";
type TopChatTab = "messages" | "chars" | "cost" | "duration" | "branches" | "media";

const COST_STORAGE_KEY = "connectome.stats.costPrefs";

function loadCostPrefs(): { currency: Currency; rubRate: number; subUsd: number } {
  try {
    const raw = localStorage.getItem(COST_STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<{
        currency: Currency;
        rubRate: number;
        subUsd: number;
      }>;
      return {
        currency: parsed.currency === "RUB" ? "RUB" : "USD",
        rubRate:
          typeof parsed.rubRate === "number" && parsed.rubRate > 0
            ? parsed.rubRate
            : 90,
        subUsd:
          typeof parsed.subUsd === "number" && parsed.subUsd >= 0
            ? parsed.subUsd
            : 20,
      };
    }
  } catch {
    // ignore storage errors
  }
  return { currency: "USD", rubRate: 90, subUsd: 20 };
}

/** Соседние слои стопки контрастны друг другу */
const MODEL_PALETTE = [0, 3, 1, 5, 2, 4, 6].map(toneVar);

const OTHER_MODEL_KEY = "__other__";

function getIsoWeekKey(isoDay: string): string {
  const d = new Date(`${isoDay}T00:00:00Z`);
  if (Number.isNaN(d.getTime())) return isoDay;
  const day = d.getUTCDay() || 7;
  d.setUTCDate(d.getUTCDate() + 4 - day);
  const yearStart = new Date(Date.UTC(d.getUTCFullYear(), 0, 1));
  const weekNo = Math.ceil(
    ((d.getTime() - yearStart.getTime()) / 86400000 + 1) / 7,
  );
  return `${d.getUTCFullYear()}-W${String(weekNo).padStart(2, "0")}`;
}

export function StatsView({
  client,
  refreshSignal,
  filter,
  onFilterChange,
  onSelectChat,
}: StatsViewProps) {
  const t = useTranslator(statsDict);
  const weekdays = [
    t("weekdayMon"),
    t("weekdayTue"),
    t("weekdayWed"),
    t("weekdayThu"),
    t("weekdayFri"),
    t("weekdaySat"),
    t("weekdaySun"),
  ];
  const [selectedDayDetail, setSelectedDayDetail] =
    useState<DailyActivityPoint | null>(null);

  const [timelineGranularity, setTimelineGranularity] =
    useState<TimelineGranularity>("month");
  const [timelineMetric, setTimelineMetric] =
    useState<TimelineMetric>("messages");
  const [providerMetric, setProviderMetric] =
    useState<ProviderMetric>("chats");
  const [topChatTab, setTopChatTab] = useState<TopChatTab>("messages");
  const [costMode, setCostMode] = useState<CostMode>("cached");
  const [costPrefs, setCostPrefs] = useState(loadCostPrefs);
  const [showWrapped, setShowWrapped] = useState(false);

  const updateCostPrefs = (patch: Partial<typeof costPrefs>) => {
    setCostPrefs((prev) => {
      const next = { ...prev, ...patch };
      try {
        localStorage.setItem(COST_STORAGE_KEY, JSON.stringify(next));
      } catch {
        // ignore storage errors
      }
      return next;
    });
  };
  const fmtMoney = (usd: number) =>
    formatMoney(usd, costPrefs.currency, costPrefs.rubRate);

  const [stats, setStats] = useState<ArchiveStats | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const loadStats = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const query: StatsQuery = {
        provider: filter.provider || null,
        account_id: filter.account || null,
        tag: filter.tag || null,
        project_id: filter.project || null,
        date_from: periodStart(filter.period),
        date_to: null,
      };
      const res = await client.getStats(query);
      setStats(res);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [client, filter]);

  useEffect(() => {
    void loadStats();
  }, [loadStats, refreshSignal]);

  // 1. Heatmap cells (last 53 weeks = 371 days ending today)
  const heatmapData = useMemo(() => {
    if (!stats) return { weeks: [] as { date: string; count: number; point: DailyActivityPoint | null }[][], maxVal: 0 };
    const map = new Map<string, DailyActivityPoint>();
    for (const pt of stats.daily_activity) {
      map.set(pt.date, pt);
    }
    const today = new Date();
    today.setUTCHours(0, 0, 0, 0);
    // Align end to Sunday of current week
    const dow = (today.getUTCDay() + 6) % 7; // 0=Mon..6=Sun
    const endSunday = new Date(today);
    endSunday.setUTCDate(today.getUTCDate() + (6 - dow));

    const totalWeeks = 53;
    const startMonday = new Date(endSunday);
    startMonday.setUTCDate(endSunday.getUTCDate() - (totalWeeks * 7 - 1));

    const weeks: { date: string; count: number; point: DailyActivityPoint | null }[][] = [];
    let maxVal = 0;
    const cursor = new Date(startMonday);
    for (let w = 0; w < totalWeeks; w++) {
      const col: { date: string; count: number; point: DailyActivityPoint | null }[] = [];
      for (let d = 0; d < 7; d++) {
        const iso = cursor.toISOString().slice(0, 10);
        const point = map.get(iso) ?? null;
        const count = point ? point.messages : 0;
        if (count > maxVal) maxVal = count;
        col.push({ date: iso, count, point });
        cursor.setUTCDate(cursor.getUTCDate() + 1);
      }
      weeks.push(col);
    }
    return { weeks, maxVal };
  }, [stats]);

  // 2. Aggregated timeline series (day / week / month)
  const timelineSeries = useMemo(() => {
    if (!stats) return [];
    const buckets = new Map<string, { label: string; value: number; chats: number; messages: number; chars: number }>();
    for (const pt of stats.daily_activity) {
      const key =
        timelineGranularity === "day"
          ? pt.date
          : timelineGranularity === "week"
            ? getIsoWeekKey(pt.date)
            : pt.date.slice(0, 7);
      const cur = buckets.get(key) ?? {
        label: key,
        value: 0,
        chats: 0,
        messages: 0,
        chars: 0,
      };
      cur.chats += pt.chats;
      cur.messages += pt.messages;
      cur.chars += pt.chars;
      cur.value =
        timelineMetric === "messages"
          ? cur.messages
          : timelineMetric === "chats"
            ? cur.chats
            : cur.chars;
      buckets.set(key, cur);
    }
    const sorted = Array.from(buckets.values()).sort((a, b) =>
      a.label.localeCompare(b.label),
    );
    // Cap day view to last 60 active buckets so bars remain readable
    if (timelineGranularity === "day" && sorted.length > 60) {
      return sorted.slice(sorted.length - 60);
    }
    return sorted;
  }, [stats, timelineGranularity, timelineMetric]);

  // 3. Hour x Weekday matrix (7x24)
  const rhythmGrid = useMemo(() => {
    const grid: number[][] = Array.from({ length: 7 }, () =>
      Array.from({ length: 24 }, () => 0),
    );
    let maxCell = 0;
    if (!stats) return { grid, maxCell };
    for (const cell of stats.hourly_weekday_matrix) {
      if (cell.weekday >= 0 && cell.weekday < 7 && cell.hour >= 0 && cell.hour < 24) {
        grid[cell.weekday][cell.hour] = cell.messages;
        if (cell.messages > maxCell) maxCell = cell.messages;
      }
    }
    return { grid, maxCell };
  }, [stats]);

  // 4. Model evolution stacked by month (top 6 models + "Другие")
  const modelEvolution = useMemo(() => {
    if (!stats || stats.monthly_by_model.length === 0) {
      return { months: [] as string[], series: [] as string[], rows: new Map<string, Map<string, number>>(), maxTotal: 0 };
    }
    const totalsByModel = new Map<string, number>();
    for (const pt of stats.monthly_by_model) {
      totalsByModel.set(pt.model, (totalsByModel.get(pt.model) ?? 0) + pt.chats);
    }
    const topModels = Array.from(totalsByModel.entries())
      .sort((a, b) => b[1] - a[1])
      .slice(0, 6)
      .map(([m]) => m);
    const topSet = new Set(topModels);

    const rows = new Map<string, Map<string, number>>();
    let hasOther = false;
    for (const pt of stats.monthly_by_model) {
      const mKey = topSet.has(pt.model) ? pt.model : OTHER_MODEL_KEY;
      if (mKey === OTHER_MODEL_KEY) hasOther = true;
      let monthMap = rows.get(pt.month);
      if (!monthMap) {
        monthMap = new Map<string, number>();
        rows.set(pt.month, monthMap);
      }
      monthMap.set(mKey, (monthMap.get(mKey) ?? 0) + pt.chats);
    }

    const months = Array.from(rows.keys()).sort();
    const series = hasOther ? [...topModels, OTHER_MODEL_KEY] : topModels;
    let maxTotal = 0;
    for (const month of months) {
      const mMap = rows.get(month)!;
      let sum = 0;
      for (const v of mMap.values()) sum += v;
      if (sum > maxTotal) maxTotal = sum;
    }
    return { months, series, rows, maxTotal };
  }, [stats]);

  const toggleProvider = (provider: string) =>
    onFilterChange({
      ...filter,
      provider: filter.provider === provider ? "" : provider,
      account: "",
    });

  if (loading && !stats) {
    return (
      <div className="gem-stats-root">
        <div className="gem-stats-loading">
          <RefreshCw size={20} className="gem-spin" />
          <span>{t("loadingStats")}</span>
        </div>
      </div>
    );
  }

  if (error) {
    return (
      <div className="gem-stats-root">
        <div className="gem-stats-error">
          <p>{t("loadError", { error })}</p>
          <button
            type="button"
            className="gem-btn-secondary"
            onClick={() => void loadStats()}
          >
            {t("retry")}
          </button>
        </div>
      </div>
    );
  }

  if (!stats) return null;

  const ov = stats.overview;
  const maxTimelineVal = Math.max(
    1,
    ...timelineSeries.map((item) => item.value),
  );
  const maxLengthBucket = Math.max(
    1,
    ...stats.length_buckets.map((b) => b.chats),
  );
  const maxTagChats = Math.max(1, ...stats.top_tags.map((t) => t.chats));
  const totalProviderMetric = Math.max(
    providerMetric === "cost" ? 1e-9 : 1,
    stats.providers.reduce(
      (acc, p) =>
        acc +
        (providerMetric === "chats"
          ? p.chats
          : providerMetric === "messages"
            ? p.messages
            : providerMetric === "chars"
              ? p.chars
              : pickCost(
                  costMode,
                  p.cost_direct_usd,
                  p.cost_cached_usd,
                  p.cost_context_usd,
                )),
      0,
    ),
  );

  const totalCostUsd = pickCost(
    costMode,
    ov.estimated_cost_direct_usd,
    ov.estimated_cost_cached_usd,
    ov.estimated_cost_context_usd,
  );
  const avgCostUsd = pickCost(
    costMode,
    ov.avg_cost_per_chat_direct_usd,
    ov.avg_cost_per_chat_cached_usd,
    ov.avg_cost_per_chat_context_usd,
  );
  const medianCostUsd = pickCost(
    costMode,
    ov.median_chat_cost_direct_usd,
    ov.median_chat_cost_cached_usd,
    ov.median_chat_cost_context_usd,
  );

  const monthlyCostSeries = stats.monthly_cost ?? [];
  const maxMonthlyCost = Math.max(
    1e-9,
    ...monthlyCostSeries.map((pt) =>
      pickCost(costMode, pt.direct_usd, pt.cached_usd, pt.context_usd),
    ),
  );
  const activeCostMonths = monthlyCostSeries.length;
  const totalSubUsd = activeCostMonths * costPrefs.subUsd;
  const roiRatio = totalSubUsd > 0 ? totalCostUsd / totalSubUsd : 0;
  const roiDeltaUsd = totalCostUsd - totalSubUsd;

  const modelsByCost = [...stats.models].sort(
    (a, b) =>
      pickCost(costMode, b.cost_direct_usd, b.cost_cached_usd, b.cost_context_usd) -
      pickCost(costMode, a.cost_direct_usd, a.cost_cached_usd, a.cost_context_usd),
  );
  const maxModelCost = Math.max(
    1e-9,
    ...modelsByCost.map((m) =>
      pickCost(costMode, m.cost_direct_usd, m.cost_cached_usd, m.cost_context_usd),
    ),
  );

  const topChatsByCostSorted = [...(stats.top_chats_by_cost ?? [])].sort(
    (a, b) =>
      pickCost(costMode, b.cost_direct_usd, b.cost_cached_usd, b.cost_context_usd) -
      pickCost(costMode, a.cost_direct_usd, a.cost_cached_usd, a.cost_context_usd),
  );

  const topChatsList: TopChatItem[] =
    topChatTab === "messages"
      ? stats.top_chats_by_messages
      : topChatTab === "chars"
        ? stats.top_chats_by_chars
        : topChatTab === "cost"
          ? topChatsByCostSorted
          : topChatTab === "duration"
            ? (stats.top_chats_by_duration ?? [])
            : topChatTab === "branches"
              ? stats.top_chats_by_branches
              : stats.top_chats_by_media;

  const codeLanguages = stats.top_code_languages ?? [];
  const maxCodeBlocks = Math.max(1, ...codeLanguages.map((l) => l.blocks));
  const accounts = stats.accounts ?? [];
  const maxAccountChats = Math.max(1, ...accounts.map((a) => a.chats));
  const projectStats = stats.project_stats ?? [];
  const maxProjectChats = Math.max(1, ...projectStats.map((p) => p.chats));
  const passportStats = stats.passport_stats;
  const promptStats = stats.prompt_stats;
  const durationStats = stats.duration_stats;
  const health = stats.archive_health;
  const cyrPct = ov.cyrillic_share_pct ?? 0;
  const regenPct = Math.round((ov.regeneration_ratio ?? 0) * 100);

  const totalCharsAll = Math.max(1, ov.user_chars + ov.assistant_chars);
  const userCharPct = Math.round((ov.user_chars / totalCharsAll) * 100);
  const assistantCharPct = 100 - userCharPct;

  const totalMsgsUA = Math.max(1, ov.user_messages + ov.assistant_messages);
  const userMsgPct = Math.round((ov.user_messages / totalMsgsUA) * 100);
  const assistantMsgPct = 100 - userMsgPct;

  const totalGraphEdges = Math.max(1, stats.graph_stats.total_edges);

  return (
    <div className="gem-stats-root">
      {/* 0. Quick Highlights: Wrapped & Month-over-Month Delta */}
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          flexWrap: "wrap",
          gap: 10,
          paddingInline: 4,
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
          {stats.wrapped && (
            <span className="gem-top-badge" title={stats.wrapped.archetype_desc}>
              <Sparkles size={12} style={{ verticalAlign: "text-bottom", marginRight: 4 }} />
              {stats.wrapped.archetype_title}
            </span>
          )}
          {stats.month_delta && (() => {
            const md = stats.month_delta;
            const cDelta = formatDeltaPct(md.chats_cur, md.chats_prev);
            const $Delta = formatDeltaPct(md.cost_cur_cached_usd, md.cost_prev_cached_usd);
            return (
              <span className="gem-stats-muted" style={{ fontSize: 12 }}>
                {t("monthVs", {
                  cur: md.current_month,
                  prev: md.previous_month,
                  chats: md.chats_cur,
                })}
                {cDelta ? ` (${cDelta})` : ""} · {fmtMoney(md.cost_cur_cached_usd)}
                { $Delta ? ` (${$Delta})` : "" }
              </span>
            );
          })()}
          {stats.exact_usage && stats.exact_usage.chats_with_exact_tokens > 0 && (
            <span className="gem-top-badge">
              {t("exactUsage", { count: stats.exact_usage.chats_with_exact_tokens })}
            </span>
          )}
        </div>
        <button
          type="button"
          className="gem-btn-secondary gem-btn-tonal"
          onClick={() => setShowWrapped(true)}
        >
          <Sparkles size={14} />
          <span>{t("wrappedBtn")}</span>
        </button>
      </div>

      {/* 1. KPI Summary Cards */}
      <div className="gem-stats-kpi-grid">
        <div className="gem-stats-kpi-card">
          <div className="gem-stats-kpi-head">
            <span>{t("kpiChats")}</span>
            <MessageSquare size={16} />
          </div>
          <div className="gem-stats-kpi-value">{formatNum(ov.total_chats)}</div>
          <div className="gem-stats-kpi-sub">
            {t("kpiChatsSub", {
              pinned: formatNum(ov.pinned_chats),
              withCode: formatNum(ov.chats_with_code),
            })}
          </div>
        </div>

        <div className="gem-stats-kpi-card">
          <div className="gem-stats-kpi-head">
            <span>{t("kpiMessages")}</span>
            <Bot size={16} />
          </div>
          <div className="gem-stats-kpi-value">
            {formatNum(ov.total_messages)}
          </div>
          <div className="gem-stats-kpi-sub">
            {t("kpiMessagesSub", {
              user: formatCompact(ov.user_messages),
              assistant: formatCompact(ov.assistant_messages),
            })}
          </div>
        </div>

        <div
          className="gem-stats-kpi-card"
          title={t("kpiTextVolumeTitle", {
            tokens: formatNum(ov.estimated_tokens),
            naive: formatNum(ov.naive_estimated_tokens ?? Math.round(ov.total_chars / 4)),
          })}
        >
          <div className="gem-stats-kpi-head">
            <span>{t("kpiTextVolume")}</span>
            <FileText size={16} />
          </div>
          <div className="gem-stats-kpi-value">
            {formatCompact(ov.total_chars)} {t("charsShort")}
          </div>
          <div className="gem-stats-kpi-sub">
            {t("kpiTextVolumeSub", {
              tokens: formatCompact(ov.estimated_tokens),
              cyr: cyrPct > 0 ? t("kpiTextVolumeCyr", { pct: Math.round(cyrPct) }) : "",
              thinking: formatCompact(ov.total_thinking_chars),
            })}
          </div>
        </div>

        <div
          className="gem-stats-kpi-card"
          title={t("kpiApiEstimateTitle", {
            hint: getCostModeHint(costMode),
            inTok: formatCompact(
              costMode === "direct"
                ? ov.input_tokens ?? 0
                : ov.context_input_tokens ?? 0,
            ),
            outTok: formatCompact(ov.output_tokens ?? 0),
            thinkTok: formatCompact(ov.thinking_tokens ?? 0),
          })}
        >
          <div className="gem-stats-kpi-head">
            <span>{t("kpiApiEstimate")}</span>
            <DollarSign size={16} />
          </div>
          <div className="gem-stats-kpi-value">
            {fmtMoney(totalCostUsd)}
          </div>
          <div className="gem-stats-kpi-sub">
            {t("kpiApiEstimateSub", {
              avg: fmtMoney(avgCostUsd),
              med: fmtMoney(medianCostUsd),
            })}
          </div>
        </div>

        <div className="gem-stats-kpi-card">
          <div className="gem-stats-kpi-head">
            <span>{t("kpiMediaWidgets")}</span>
            <ImageIcon size={16} />
          </div>
          <div className="gem-stats-kpi-value">
            {formatNum(ov.total_attachments + ov.total_widgets)}
          </div>
          <div className="gem-stats-kpi-sub">
            {t("kpiMediaWidgetsSub", {
              attachments: formatNum(ov.total_attachments),
              widgets: formatNum(ov.total_widgets),
            })}
          </div>
        </div>

        <div className="gem-stats-kpi-card">
          <div className="gem-stats-kpi-head">
            <span>{t("kpiStreak")}</span>
            <Flame size={16} />
          </div>
          <div className="gem-stats-kpi-value">
            {ov.current_streak_days} {t("daysShort")}
          </div>
          <div className="gem-stats-kpi-sub">
            {t("kpiStreakSub", {
              longest: ov.longest_streak_days,
              active: ov.active_days_count,
            })}
          </div>
        </div>
      </div>

      {/* 2. Activity over time */}
      <div className="gem-stats-section-title">
        <Calendar size={16} />
        <h3>{t("activitySectionTitle")}</h3>
      </div>

      {/* Contribution Heatmap */}
      <div className="gem-stats-card gem-stats-full">
        <div className="gem-stats-card-head">
          <div>
            <h4>{t("heatmapTitle")}</h4>
            <span className="gem-stats-muted">
              {ov.most_productive_day
                ? t("mostProductiveDay", {
                    date: formatDateRu(ov.most_productive_day.date),
                    messages: ov.most_productive_day.messages,
                    chats: ov.most_productive_day.chats,
                  })
                : t("noActivityData")}
            </span>
          </div>
          <div className="gem-stats-heatmap-legend">
            <span>{t("less")}</span>
            {[0, 1, 2, 3, 4].map((lvl) => (
              <span key={lvl} className={`gem-hm-cell lvl-${lvl}`} />
            ))}
            <span>{t("more")}</span>
          </div>
        </div>

        <div className="gem-stats-heatmap-wrap">
          <div className="gem-stats-heatmap-days">
            {weekdays.map((wd, idx) => (
              <span key={idx} style={{ opacity: idx % 2 === 0 ? 1 : 0 }}>
                {wd}
              </span>
            ))}
          </div>
          <div className="gem-stats-heatmap-grid">
            {heatmapData.weeks.map((week, wIdx) => (
              <div key={wIdx} className="gem-hm-col">
                {week.map((cell) => {
                  const ratio =
                    heatmapData.maxVal > 0
                      ? cell.count / heatmapData.maxVal
                      : 0;
                  const lvl =
                    cell.count === 0
                      ? 0
                      : ratio < 0.25
                        ? 1
                        : ratio < 0.5
                          ? 2
                          : ratio < 0.75
                            ? 3
                            : 4;
                  const title = cell.point
                    ? t("heatmapCellActivity", {
                        date: formatDateRu(cell.date),
                        messages: cell.point.messages,
                        chats: cell.point.chats,
                      })
                    : t("heatmapCellEmpty", { date: formatDateRu(cell.date) });
                  return (
                    <button
                      key={cell.date}
                      type="button"
                      className={`gem-hm-cell lvl-${lvl} ${
                        selectedDayDetail?.date === cell.date ? "selected" : ""
                      }`}
                      title={title}
                      onClick={() =>
                        setSelectedDayDetail(
                          cell.point ?? {
                            date: cell.date,
                            chats: 0,
                            messages: 0,
                            chars: 0,
                          },
                        )
                      }
                    />
                  );
                })}
              </div>
            ))}
          </div>
        </div>

        {selectedDayDetail && (
          <div className="gem-stats-day-banner">
            <span>
              <strong>{formatDateRu(selectedDayDetail.date)}</strong>:{" "}
              {t("dayBanner", {
                chats: selectedDayDetail.chats,
                messages: selectedDayDetail.messages,
                chars: formatCompact(selectedDayDetail.chars),
              })}
            </span>
            <button
              type="button"
              className="gem-icon-btn"
              onClick={() => setSelectedDayDetail(null)}
              title={t("hide")}
            >
              <X size={14} />
            </button>
          </div>
        )}
      </div>

      {/* Timeline + Rhythm 2-col */}
      <div className="gem-stats-grid-2">
        {/* Timeline Bar/Area chart */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("timelineTitle")}</h4>
            <div className="gem-stats-controls-inline">
              <div className="gem-stats-segmented small">
                {(
                  [
                    ["day", t("granDay")],
                    ["week", t("granWeek")],
                    ["month", t("granMonth")],
                  ] as [TimelineGranularity, string][]
                ).map(([k, lbl]) => (
                  <button
                    key={k}
                    type="button"
                    className={timelineGranularity === k ? "active" : ""}
                    onClick={() => setTimelineGranularity(k)}
                  >
                    {lbl}
                  </button>
                ))}
              </div>
              <div className="gem-stats-segmented small">
                {(
                  [
                    ["messages", t("metricMessages")],
                    ["chats", t("metricChats")],
                    ["chars", t("metricChars")],
                  ] as [TimelineMetric, string][]
                ).map(([k, lbl]) => (
                  <button
                    key={k}
                    type="button"
                    className={timelineMetric === k ? "active" : ""}
                    onClick={() => setTimelineMetric(k)}
                  >
                    {lbl}
                  </button>
                ))}
              </div>
            </div>
          </div>

          {timelineSeries.length === 0 ? (
            <div className="gem-stats-empty">{t("noDataPeriod")}</div>
          ) : (
            <div className="gem-stats-bar-chart">
              <div className="gem-stats-bars">
                {timelineSeries.map((pt) => {
                  const pct = Math.max(
                    3,
                    Math.round((pt.value / maxTimelineVal) * 100),
                  );
                  return (
                    <div
                      key={pt.label}
                      className="gem-stats-bar-col"
                      title={t("timelineTooltip", {
                        label: pt.label,
                        chats: pt.chats,
                        messages: pt.messages,
                        chars: formatNum(pt.chars),
                      })}
                    >
                      <div className="gem-stats-bar-track">
                        <div
                          className="gem-stats-bar-fill"
                          style={{ height: `${pct}%` }}
                        />
                      </div>
                      <span className="gem-stats-bar-lbl">
                        {timelineSeries.length <= 14
                          ? pt.label.slice(-5)
                          : ""}
                      </span>
                    </div>
                  );
                })}
              </div>
              {timelineSeries.length > 14 && (
                <div className="gem-stats-axis-range">
                  <span>{timelineSeries[0].label}</span>
                  <span>{timelineSeries[timelineSeries.length - 1].label}</span>
                </div>
              )}
            </div>
          )}
        </div>

        {/* 2D Hour x Weekday Rhythm */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("rhythmTitle")}</h4>
            <span className="gem-stats-muted">{t("rhythmUtc")}</span>
          </div>

          <div className="gem-stats-rhythm">
            <div className="gem-stats-rhythm-hours">
              <span />
              {Array.from({ length: 24 }, (_, h) => (
                <span key={h} className="gem-rhythm-hr-lbl">
                  {h % 3 === 0 ? String(h).padStart(2, "0") : ""}
                </span>
              ))}
            </div>
            {rhythmGrid.grid.map((row, wd) => (
              <div key={wd} className="gem-stats-rhythm-row">
                <span className="gem-rhythm-wd-lbl">{weekdays[wd]}</span>
                {row.map((val, hr) => {
                  const ratio =
                    rhythmGrid.maxCell > 0 ? val / rhythmGrid.maxCell : 0;
                  const lvl =
                    val === 0
                      ? 0
                      : ratio < 0.25
                        ? 1
                        : ratio < 0.5
                          ? 2
                          : ratio < 0.75
                            ? 3
                            : 4;
                  return (
                    <div
                      key={hr}
                      className={`gem-rhythm-cell lvl-${lvl}`}
                      title={t("rhythmCellTitle", {
                        weekday: weekdays[wd],
                        hour: String(hr).padStart(2, "0"),
                        val,
                      })}
                    />
                  );
                })}
              </div>
            ))}
          </div>
        </div>
      </div>

      {/* 2b. Token Cost Estimate */}
      <div
        className="gem-stats-section-title"
        style={{ justifyContent: "space-between", flexWrap: "wrap", gap: 10 }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <DollarSign size={16} />
          <h3>{t("costSectionTitle")}</h3>
        </div>
        <div className="gem-stats-controls-inline" style={{ flexWrap: "wrap" }}>
          <div className="gem-stats-segmented small">
            {(["direct", "cached", "context"] as CostMode[]).map((mode) => (
              <button
                key={mode}
                type="button"
                className={costMode === mode ? "active" : ""}
                title={getCostModeHint(mode)}
                onClick={() => setCostMode(mode)}
              >
                {getCostModeLabel(mode)}
              </button>
            ))}
          </div>
          <div className="gem-stats-segmented small">
            {(["USD", "RUB"] as Currency[]).map((cur) => (
              <button
                key={cur}
                type="button"
                className={costPrefs.currency === cur ? "active" : ""}
                onClick={() => updateCostPrefs({ currency: cur })}
              >
                {cur === "USD" ? "$" : "₽"}
              </button>
            ))}
          </div>
          {costPrefs.currency === "RUB" && (
            <label className="gem-stats-muted" style={{ fontSize: 11, display: "flex", alignItems: "center", gap: 4 }}>
              {t("exchangeRate")}
              <input
                type="number"
                min={1}
                step={1}
                value={costPrefs.rubRate}
                onChange={(e) => {
                  const v = Number(e.target.value);
                  if (Number.isFinite(v) && v > 0) updateCostPrefs({ rubRate: v });
                }}
                style={{
                  width: 54,
                  padding: "2px 6px",
                  borderRadius: 6,
                  border: "1px solid var(--gem-sys-color--outline-variant)",
                  background: "var(--gem-sys-color--surface-container)",
                  color: "var(--gem-sys-color--on-surface)",
                  fontSize: 11,
                }}
              />
            </label>
          )}
        </div>
      </div>

      <div className="gem-stats-grid-2">
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("monthlyCostTitle", { currency: costPrefs.currency })}</h4>
            <span className="gem-stats-muted">
              1×: {fmtMoney(ov.estimated_cost_direct_usd ?? 0)} · API: {fmtMoney(ov.estimated_cost_context_usd ?? 0)}
            </span>
          </div>
          {monthlyCostSeries.length === 0 ? (
            <div className="gem-stats-empty">{t("noData")}</div>
          ) : (
            <div className="gem-stats-bar-chart">
              <div className="gem-stats-bars">
                {monthlyCostSeries.map((pt) => {
                  const val = pickCost(
                    costMode,
                    pt.direct_usd,
                    pt.cached_usd,
                    pt.context_usd,
                  );
                  const pct = val > 0 ? Math.max(3, Math.round((val / maxMonthlyCost) * 100)) : 0;
                  const perChat = pt.chats > 0 ? val / pt.chats : 0;
                  return (
                    <div
                      key={pt.month}
                      className="gem-stats-bar-col"
                      title={t("monthlyCostTooltip", {
                        month: pt.month,
                        chats: pt.chats,
                        mode: getCostModeLabel(costMode),
                        val: fmtMoney(val),
                        perChat: fmtMoney(perChat),
                        direct: fmtMoney(pt.direct_usd),
                        cached: fmtMoney(pt.cached_usd),
                        context: fmtMoney(pt.context_usd),
                      })}
                    >
                      <div className="gem-stats-bar-track">
                        <div
                          className="gem-stats-bar-fill"
                          style={{ height: `${pct}%` }}
                        />
                      </div>
                      <span className="gem-stats-bar-lbl">
                        {monthlyCostSeries.length <= 14 ? pt.month.slice(2) : ""}
                      </span>
                    </div>
                  );
                })}
              </div>
              {monthlyCostSeries.length > 14 && (
                <div className="gem-stats-axis-range">
                  <span>{monthlyCostSeries[0].month}</span>
                  <span>{monthlyCostSeries[monthlyCostSeries.length - 1].month}</span>
                </div>
              )}
            </div>
          )}

          {/* Subscription ROI comparison */}
          <div className="gem-stats-day-banner" style={{ marginTop: 10, flexWrap: "wrap", gap: 8 }}>
            <span style={{ fontSize: 12, display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
              {t("subscription")}
              <input
                type="number"
                min={0}
                step={5}
                value={costPrefs.subUsd}
                onChange={(e) => {
                  const v = Number(e.target.value);
                  if (Number.isFinite(v) && v >= 0) updateCostPrefs({ subUsd: v });
                }}
                style={{
                  width: 48,
                  padding: "1px 5px",
                  borderRadius: 6,
                  border: "1px solid var(--gem-sys-color--outline-variant)",
                  background: "var(--gem-sys-color--surface-container)",
                  color: "var(--gem-sys-color--on-surface)",
                  fontSize: 12,
                }}
              />
              <span>
                {t("perMonthEq", {
                  months: activeCostMonths,
                  total: fmtMoney(totalSubUsd),
                })}
              </span>
            </span>
            {totalSubUsd > 0 && (
              <strong style={{ fontSize: 12 }}>
                {roiDeltaUsd >= 0
                  ? t("roiSavings", {
                      ratio: roiRatio.toFixed(1),
                      delta: fmtMoney(roiDeltaUsd),
                    })
                  : t("roiOverpay", {
                      ratio: roiRatio.toFixed(2),
                      delta: fmtMoney(-roiDeltaUsd),
                    })}
              </strong>
            )}
          </div>
          {ov.most_expensive_day && (
            <div className="gem-stats-muted" style={{ fontSize: 11, marginTop: 6 }}>
              {t("expensiveDay", {
                date: formatDateRu(ov.most_expensive_day.date),
                cost: fmtMoney(
                  pickCost(
                    costMode,
                    ov.most_expensive_day.direct_usd,
                    ov.most_expensive_day.cached_usd,
                    ov.most_expensive_day.context_usd,
                  ),
                ),
                chats: ov.most_expensive_day.chats,
              })}
            </div>
          )}
        </div>

        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("costByModelTitle")}</h4>
            <span className="gem-stats-muted">
              {t("costByModelSub", {
                known: formatNum(ov.chats_with_known_model_pricing ?? 0),
                fallback: formatNum(ov.chats_with_fallback_pricing ?? 0),
              })}
            </span>
          </div>
          {modelsByCost.length === 0 ? (
            <div className="gem-stats-empty">{t("noData")}</div>
          ) : (
            <div className="gem-stats-hbar-list">
              {modelsByCost.slice(0, 8).map((m) => {
                const val = pickCost(
                  costMode,
                  m.cost_direct_usd,
                  m.cost_cached_usd,
                  m.cost_context_usd,
                );
                const pct = val > 0 ? Math.max(4, Math.round((val / maxModelCost) * 100)) : 0;
                const perChat = m.chats > 0 ? val / m.chats : 0;
                const tokIn =
                  costMode === "direct"
                    ? m.input_tokens ?? 0
                    : m.context_input_tokens ?? 0;
                const tokOut = m.output_tokens ?? 0;
                return (
                  <div key={`cost:${m.provider}:${m.model}`} className="gem-hbar-item">
                    <div className="gem-hbar-meta">
                      <span
                        className="gem-hbar-name"
                        title={t("modelCostTooltip", {
                          tier: m.pricing_tier || "default",
                          fallback: m.pricing_is_fallback ? t("modelCostFallbackHint") : "",
                          inTok: formatNum(tokIn),
                          outTok: formatNum(tokOut),
                        })}
                      >
                        <span
                          className="gem-legend-dot"
                          style={{ backgroundColor: getProviderColor(m.provider) }}
                        />
                        {m.model}
                        {m.pricing_is_fallback ? "*" : ""}
                      </span>
                      <span className="gem-hbar-val">
                        {fmtMoney(val)} · ~{fmtMoney(perChat)}{t("perChat")} · ~{formatCompact(tokIn + tokOut)} {t("tokensShort")}
                      </span>
                    </div>
                    <div className="gem-hbar-track">
                      <div
                        className="gem-hbar-fill"
                        style={{
                          width: `${pct}%`,
                          backgroundColor: getProviderColor(m.provider),
                        }}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>

      <div className="gem-stats-muted" style={{ fontSize: 11, paddingInline: 4 }}>
        {t("costFootnote", { hint: getCostModeHint(costMode) })}
        {(ov.chats_with_fallback_pricing ?? 0) > 0
          ? t("costFallbackNote", {
              count: formatNum(ov.chats_with_fallback_pricing ?? 0),
            })
          : ""}
      </div>

      {/* 3. Providers & Models */}
      <div className="gem-stats-section-title">
        <Sparkles size={16} />
        <h3>{t("providersSectionTitle")}</h3>
      </div>

      <div className="gem-stats-grid-2">
        {/* Providers Donut */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("providersTitle")}</h4>
            <div className="gem-stats-segmented small">
              {(
                [
                  ["chats", t("metricChats")],
                  ["messages", t("metricMessages")],
                  ["chars", t("metricChars")],
                  ["cost", "$"],
                ] as [ProviderMetric, string][]
              ).map(([k, lbl]) => (
                <button
                  key={k}
                  type="button"
                  className={providerMetric === k ? "active" : ""}
                  onClick={() => setProviderMetric(k)}
                >
                  {lbl}
                </button>
              ))}
            </div>
          </div>

          {stats.providers.length === 0 ? (
            <div className="gem-stats-empty">{t("noData")}</div>
          ) : (
            <div className="gem-stats-donut-wrap">
              <svg viewBox="0 0 120 120" className="gem-stats-donut-svg">
                {(() => {
                  let offset = 0;
                  const radius = 44;
                  const circ = 2 * Math.PI * radius;
                  return stats.providers.map((p) => {
                    const val =
                      providerMetric === "chats"
                        ? p.chats
                        : providerMetric === "messages"
                          ? p.messages
                          : providerMetric === "chars"
                            ? p.chars
                            : pickCost(
                                costMode,
                                p.cost_direct_usd,
                                p.cost_cached_usd,
                                p.cost_context_usd,
                              );
                    const frac = val / totalProviderMetric;
                    const dash = frac * circ;
                    const el = (
                      <circle
                        key={p.provider}
                        cx="60"
                        cy="60"
                        r={radius}
                        fill="none"
                        stroke={getProviderColor(p.provider)}
                        strokeWidth="16"
                        strokeDasharray={`${dash} ${circ - dash}`}
                        strokeDashoffset={-offset}
                        transform="rotate(-90 60 60)"
                        style={{ cursor: "pointer" }}
                        onClick={() =>
                          toggleProvider(p.provider)
                        }
                      >
                        <title>{`${p.provider}: ${providerMetric === "cost" ? fmtMoney(val) : formatNum(val)} (${Math.round(frac * 100)}%)`}</title>
                      </circle>
                    );
                    offset += dash;
                    return el;
                  });
                })()}
                <text
                  x="60"
                  y="58"
                  textAnchor="middle"
                  className="gem-donut-center-val"
                >
                  {providerMetric === "cost"
                    ? fmtMoney(totalProviderMetric > 1e-8 ? totalProviderMetric : 0)
                    : formatCompact(totalProviderMetric)}
                </text>
                <text
                  x="60"
                  y="72"
                  textAnchor="middle"
                  className="gem-donut-center-lbl"
                >
                  {providerMetric === "chats"
                    ? t("donutChats")
                    : providerMetric === "messages"
                      ? t("donutMsgs")
                      : providerMetric === "chars"
                        ? t("donutChars")
                        : costPrefs.currency}
                </text>
              </svg>

              <div className="gem-stats-donut-legend">
                {stats.providers.map((p) => {
                  const val =
                    providerMetric === "chats"
                      ? p.chats
                      : providerMetric === "messages"
                        ? p.messages
                        : providerMetric === "chars"
                          ? p.chars
                          : pickCost(
                              costMode,
                              p.cost_direct_usd,
                              p.cost_cached_usd,
                              p.cost_context_usd,
                            );
                  const pct = Math.round((val / totalProviderMetric) * 100);
                  return (
                    <button
                      key={p.provider}
                      type="button"
                      className={`gem-legend-row ${
                        filter.provider === p.provider ? "active" : ""
                      }`}
                      onClick={() =>
                        toggleProvider(p.provider)
                      }
                    >
                      <span
                        className="gem-legend-dot"
                        style={{ backgroundColor: getProviderColor(p.provider) }}
                      />
                      <span className="gem-legend-name">{getProviderLabel(p.provider)}</span>
                      <span className="gem-legend-val">
                        {providerMetric === "cost"
                          ? fmtMoney(val)
                          : formatCompact(val)}{" "}
                        ({pct}%)
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </div>

        {/* Models breakdown */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("modelsAndThinking")}</h4>
            <span className="gem-stats-muted">{t("topModels")}</span>
          </div>
          {stats.models.length === 0 ? (
            <div className="gem-stats-empty">{t("noData")}</div>
          ) : (
            <div className="gem-stats-hbar-list">
              {stats.models.slice(0, 10).map((m) => {
                const maxChats = Math.max(1, stats.models[0].chats);
                const pct = Math.max(4, Math.round((m.chats / maxChats) * 100));
                return (
                  <div key={`${m.provider}:${m.model}`} className="gem-hbar-item">
                    <div className="gem-hbar-meta">
                      <span className="gem-hbar-name" title={m.model}>
                        <span
                          className="gem-legend-dot"
                          style={{ backgroundColor: getProviderColor(m.provider) }}
                        />
                        {m.model}
                      </span>
                      <span className="gem-hbar-val">
                        {m.chats} {t("chatsShort")} · {formatCompact(m.messages)} {t("messagesShort")}
                        {m.thinking_messages > 0 &&
                          ` · think ${m.thinking_messages} (${Math.round(m.thinking_share_pct ?? 0)}%)`}
                      </span>
                    </div>
                    <div className="gem-hbar-track">
                      <div
                        className="gem-hbar-fill"
                        style={{
                          width: `${pct}%`,
                          backgroundColor: getProviderColor(m.provider),
                        }}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>

      {/* Model Evolution over time */}
      {modelEvolution.months.length > 0 && (
        <div className="gem-stats-card gem-stats-full">
          <div className="gem-stats-card-head">
            <h4>{t("modelEvolutionTitle")}</h4>
            <div className="gem-stats-inline-legend">
              {modelEvolution.series.map((m, idx) => (
                <span key={m} className="gem-inline-legend-item">
                  <span
                    className="gem-legend-dot"
                    style={{
                      backgroundColor:
                        MODEL_PALETTE[idx % MODEL_PALETTE.length],
                    }}
                  />
                  {m === OTHER_MODEL_KEY ? t("otherModels") : m}
                </span>
              ))}
            </div>
          </div>
          <div className="gem-stats-stacked-bars">
            {modelEvolution.months.map((month) => {
              const mMap = modelEvolution.rows.get(month)!;
              let total = 0;
              for (const v of mMap.values()) total += v;
              const colHeightPct = Math.max(
                4,
                Math.round((total / Math.max(1, modelEvolution.maxTotal)) * 100),
              );
              return (
                <div key={month} className="gem-stacked-col">
                  <div className="gem-stacked-track">
                    <div
                      className="gem-stacked-stack"
                      style={{ height: `${colHeightPct}%` }}
                    >
                      {modelEvolution.series.map((m, idx) => {
                        const val = mMap.get(m) ?? 0;
                        if (val === 0) return null;
                        const segPct = (val / total) * 100;
                        const label = m === OTHER_MODEL_KEY ? t("otherModels") : m;
                        return (
                          <div
                            key={m}
                            style={{
                              height: `${segPct}%`,
                              backgroundColor:
                                MODEL_PALETTE[idx % MODEL_PALETTE.length],
                            }}
                            title={`${month} · ${label}: ${val} ${t("chatsShort")}`}
                          />
                        );
                      })}
                    </div>
                  </div>
                  <span className="gem-stats-bar-lbl">
                    {modelEvolution.months.length <= 18
                      ? month.slice(2)
                      : ""}
                  </span>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Accounts breakdown (when multiple accounts or labels exist) */}
      {accounts.length > 0 && (
        <div className="gem-stats-card gem-stats-full">
          <div className="gem-stats-card-head">
            <h4>
              <Users size={15} style={{ verticalAlign: "text-bottom", marginRight: 6 }} />
              {t("accountsTitle")}
            </h4>
            <span className="gem-stats-muted">{t("clickToFilter")}</span>
          </div>
          <div className="gem-stats-hbar-list">
            {accounts.map((acc) => {
              const pct = Math.max(4, Math.round((acc.chats / maxAccountChats) * 100));
              const filterVal = acc.account_id || `label:${acc.account_label}`;
              const costVal = pickCost(
                costMode,
                acc.cost_direct_usd,
                acc.cost_cached_usd,
                acc.cost_context_usd,
              );
              const isSelected = filter.account === filterVal;
              const clickable = acc.account_label !== "Без аккаунта";
              return (
                <button
                  key={`${acc.provider}:${filterVal}`}
                  type="button"
                  disabled={!clickable}
                  className={`gem-hbar-item ${clickable ? "clickable" : ""} ${
                    isSelected ? "active" : ""
                  }`}
                  onClick={() =>
                    clickable &&
                    onFilterChange({
                      ...filter,
                      provider: acc.provider,
                      account: isSelected ? "" : filterVal,
                    })
                  }
                >
                  <div className="gem-hbar-meta">
                    <span className="gem-hbar-name">
                      <span
                        className="gem-legend-dot"
                        style={{ backgroundColor: getProviderColor(acc.provider) }}
                      />
                      {getProviderLabel(acc.provider)} · {acc.account_label}
                    </span>
                    <span className="gem-hbar-val">
                      {formatNum(acc.chats)} {t("chatsShort")} · {formatCompact(acc.messages)} {t("messagesShort")} · {fmtMoney(costVal)}
                    </span>
                  </div>
                  <div className="gem-hbar-track">
                    <div
                      className="gem-hbar-fill"
                      style={{
                        width: `${pct}%`,
                        backgroundColor: getProviderColor(acc.provider),
                      }}
                    />
                  </div>
                </button>
              );
            })}
          </div>
        </div>
      )}

      {/* 4. Depth & Structure */}
      <div className="gem-stats-section-title">
        <Layers size={16} />
        <h3>{t("depthSectionTitle")}</h3>
      </div>

      <div className="gem-stats-grid-2">
        {/* Chat length distribution */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("lengthDistTitle")}</h4>
            <span className="gem-stats-muted">{t("messagesInChat")}</span>
          </div>
          <div className="gem-stats-hbar-list">
            {stats.length_buckets.map((b) => {
              const pct = Math.round((b.chats / maxLengthBucket) * 100);
              return (
                <div key={b.label} className="gem-hbar-item">
                  <div className="gem-hbar-meta">
                    <span className="gem-hbar-name">{t("lengthBucket", { label: b.label })}</span>
                    <span className="gem-hbar-val">{formatNum(b.chats)} {t("chatsShort")}</span>
                  </div>
                  <div className="gem-hbar-track">
                    <div
                      className="gem-hbar-fill accent"
                      style={{ width: `${Math.max(b.chats > 0 ? 3 : 0, pct)}%` }}
                    />
                  </div>
                </div>
              );
            })}
          </div>
        </div>

        {/* User / Assistant proportions & content types */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("balanceTitle")}</h4>
          </div>

          <div className="gem-stats-ratio-block">
            <div className="gem-ratio-label">
              <span>
                <User size={13} /> {t("youMsgs", { pct: userMsgPct })}
              </span>
              <span>
                <Bot size={13} /> {t("aiMsgs", { pct: assistantMsgPct })}
              </span>
            </div>
            <div className="gem-ratio-bar">
              <div className="gem-ratio-user" style={{ width: `${userMsgPct}%` }} />
              <div
                className="gem-ratio-assistant"
                style={{ width: `${assistantMsgPct}%` }}
              />
            </div>

            <div className="gem-ratio-label" style={{ marginTop: 12 }}>
              <span>{t("youText", { pct: userCharPct })}</span>
              <span>{t("aiText", { pct: assistantCharPct })}</span>
            </div>
            <div className="gem-ratio-bar">
              <div className="gem-ratio-user" style={{ width: `${userCharPct}%` }} />
              <div
                className="gem-ratio-assistant"
                style={{ width: `${assistantCharPct}%` }}
              />
            </div>
          </div>

          <div className="gem-stats-mini-grid">
            <div className="gem-mini-stat">
              <Code2 size={15} />
              <div>
                <strong>{formatNum(ov.chats_with_code)}</strong>
                <span>{t("chatsWithCode")}</span>
              </div>
            </div>
            <div className="gem-mini-stat">
              <GitBranch size={15} />
              <div>
                <strong>{formatNum(ov.branched_chats)}</strong>
                <span>{t("withBranching", { count: formatNum(ov.non_active_branch_messages) })}</span>
              </div>
            </div>
            <div className="gem-mini-stat">
              <Sparkles size={15} />
              <div>
                <strong>{formatNum(ov.thinking_messages)}</strong>
                <span>{t("thinkingMessages")}</span>
              </div>
            </div>
            <div className="gem-mini-stat">
              <Pin size={15} />
              <div>
                <strong>{formatNum(ov.annotated_chats)}</strong>
                <span>{t("annotatedChats")}</span>
              </div>
            </div>
          </div>
        </div>
      </div>

      {/* Top Chats Leaderboard */}
      <div className="gem-stats-card gem-stats-full">
        <div className="gem-stats-card-head">
          <h4>{t("topChatsTitle")}</h4>
          <div className="gem-stats-segmented small">
            {(
              [
                ["messages", t("tabMessages")],
                ["chars", t("tabChars")],
                ["cost", t("tabCost")],
                ["duration", t("tabDuration")],
                ["branches", t("tabBranches")],
                ["media", t("tabMedia")],
              ] as [TopChatTab, string][]
            ).map(([k, lbl]) => (
              <button
                key={k}
                type="button"
                className={topChatTab === k ? "active" : ""}
                onClick={() => setTopChatTab(k)}
              >
                {lbl}
              </button>
            ))}
          </div>
        </div>

        {topChatsList.length === 0 ? (
          <div className="gem-stats-empty">{t("noMatchingChats")}</div>
        ) : (
          <div className="gem-stats-top-list">
            {topChatsList.map((chat, idx) => (
              <button
                key={chat.chat_id}
                type="button"
                className="gem-top-chat-row"
                onClick={() => onSelectChat(chat.chat_id)}
              >
                <span className="gem-top-rank">#{idx + 1}</span>
                <span
                  className="gem-legend-dot"
                  style={{ backgroundColor: getProviderColor(chat.provider) }}
                />
                <span className="gem-top-title">
                  {chat.custom_title || chat.title}
                </span>
                {chat.model && (
                  <span className="gem-top-badge">{chat.model}</span>
                )}
                <span className="gem-top-metric">
                  {topChatTab === "messages" && `${formatNum(chat.message_count)} ${t("messagesShort")}`}
                  {topChatTab === "chars" && `${formatCompact(chat.total_chars)} ${t("charsShort")}`}
                  {topChatTab === "cost" &&
                    `${fmtMoney(
                      pickCost(
                        costMode,
                        chat.cost_direct_usd,
                        chat.cost_cached_usd,
                        chat.cost_context_usd,
                      ),
                    )} · ~${formatCompact(
                      (costMode === "direct"
                        ? chat.input_tokens ?? 0
                        : chat.context_input_tokens ?? 0) +
                        (chat.output_tokens ?? 0),
                    )} ${t("tokensShort")}${chat.pricing_is_fallback ? "*" : ""}`}
                  {topChatTab === "duration" &&
                    `${formatDuration(chat.duration_secs ?? 0)} · ${chat.message_count} ${t("messagesShort")}`}
                  {topChatTab === "branches" && `${formatNum(chat.branch_messages)} ${t("branchesShort")}`}
                  {topChatTab === "media" &&
                    `${chat.attachment_count} ${t("attachmentsShort")} · ${chat.widget_count} ${t("widgetsShort")}`}
                </span>
              </button>
            ))}
          </div>
        )}
      </div>

      {/* 4b. Code, Prompts & Duration */}
      <div className="gem-stats-section-title">
        <Code2 size={16} />
        <h3>{t("codeSectionTitle")}</h3>
      </div>

      <div className="gem-stats-grid-2">
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("codeLanguagesTitle")}</h4>
            <span className="gem-stats-muted">{t("fencedBlocks")}</span>
          </div>
          {codeLanguages.length === 0 ? (
            <div className="gem-stats-empty">{t("noCodeBlocks")}</div>
          ) : (
            <div className="gem-stats-hbar-list">
              {codeLanguages.slice(0, 10).map((lang) => {
                const pct = Math.max(4, Math.round((lang.blocks / maxCodeBlocks) * 100));
                return (
                  <div key={lang.language} className="gem-hbar-item">
                    <div className="gem-hbar-meta">
                      <span className="gem-hbar-name">{lang.language}</span>
                      <span className="gem-hbar-val">
                        {formatNum(lang.blocks)} {t("blocksShort")} · {lang.chats} {t("chatsShort")} · {formatCompact(lang.chars)} {t("charsShort")}
                      </span>
                    </div>
                    <div className="gem-hbar-track">
                      <div className="gem-hbar-fill accent" style={{ width: `${pct}%` }} />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("promptsDurationTitle")}</h4>
            <span className="gem-stats-muted">
              <Clock size={13} style={{ verticalAlign: "text-bottom", marginRight: 4 }} />
              {t("chatSpan")}
            </span>
          </div>

          <div className="gem-stats-mini-grid">
            <div className="gem-mini-stat">
              <User size={15} />
              <div>
                <strong>
                  {Math.round(promptStats?.avg_user_chars ?? 0)} / {Math.round(promptStats?.median_user_chars ?? 0)}
                </strong>
                <span>{t("promptLenAvgMed")}</span>
              </div>
            </div>
            <div className="gem-mini-stat">
              <Bot size={15} />
              <div>
                <strong>
                  {Math.round(promptStats?.avg_assistant_chars ?? 0)} / {Math.round(promptStats?.median_assistant_chars ?? 0)}
                </strong>
                <span>
                  {t("replyRatio", { ratio: (promptStats?.response_expansion_ratio ?? 0).toFixed(1) })}
                </span>
              </div>
            </div>
            <div className="gem-mini-stat">
              <Clock size={15} />
              <div>
                <strong>
                  {formatDuration(durationStats?.avg_duration_secs ?? 0)} / {formatDuration(durationStats?.median_duration_secs ?? 0)}
                </strong>
                <span>
                  {t("durationMaxMulti", {
                    max: formatDuration(durationStats?.max_duration_secs ?? 0),
                    multi: durationStats?.multi_day_chats ?? 0,
                  })}
                </span>
              </div>
            </div>
            <div className="gem-mini-stat">
              <GitBranch size={15} />
              <div>
                <strong>
                  {t("regenSummary", {
                    pct: regenPct,
                    med: (ov.median_chat_messages ?? 0).toFixed(0),
                  })}
                </strong>
                <span>{t("regenSub")}</span>
              </div>
            </div>
          </div>

          {promptStats && (
            <>
              <div className="gem-stats-subhead">{t("yourPromptLength")}</div>
              <div className="gem-stats-hbar-list compact">
                {(() => {
                  const rows = [
                    { key: "short", label: t("promptShort"), val: promptStats.short_prompts },
                    { key: "medium", label: t("promptMedium"), val: promptStats.medium_prompts },
                    { key: "long", label: t("promptLong"), val: promptStats.long_prompts },
                    { key: "huge", label: t("promptHuge"), val: promptStats.huge_prompts },
                  ];
                  const maxP = Math.max(1, ...rows.map((r) => r.val));
                  return rows.map((r) => (
                    <div key={r.key} className="gem-hbar-item">
                      <div className="gem-hbar-meta">
                        <span className="gem-hbar-name">{r.label}</span>
                        <span className="gem-hbar-val">{formatNum(r.val)}</span>
                      </div>
                      <div className="gem-hbar-track">
                        <div
                          className="gem-hbar-fill accent"
                          style={{
                            width: `${r.val > 0 ? Math.max(3, Math.round((r.val / maxP) * 100)) : 0}%`,
                          }}
                        />
                      </div>
                    </div>
                  ));
                })()}
              </div>
            </>
          )}
        </div>
      </div>

      {/* 4c. Projects & Passports */}
      <div className="gem-stats-section-title">
        <FolderKanban size={16} />
        <h3>{t("projectsSectionTitle")}</h3>
      </div>

      <div className="gem-stats-grid-2">
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("topProjectsTitle")}</h4>
            <span className="gem-stats-muted">{t("clickToFilter")}</span>
          </div>
          {projectStats.length === 0 ? (
            <div className="gem-stats-empty">{t("noLinkedProjects")}</div>
          ) : (
            <div className="gem-stats-hbar-list">
              {projectStats.slice(0, 10).map((p) => {
                const pct = Math.max(4, Math.round((p.chats / maxProjectChats) * 100));
                const costVal = pickCost(
                  costMode,
                  p.cost_direct_usd,
                  p.cost_cached_usd,
                  p.cost_context_usd,
                );
                return (
                  <button
                    key={p.project_id}
                    type="button"
                    className={`gem-hbar-item clickable ${
                      filter.project === p.project_id ? "active" : ""
                    }`}
                    onClick={() =>
                      onFilterChange({
                        ...filter,
                        project: filter.project === p.project_id ? "" : p.project_id,
                      })
                    }
                  >
                    <div className="gem-hbar-meta">
                      <span className="gem-hbar-name" title={`${p.kind} · ${p.status}`}>
                        {p.name}
                      </span>
                      <span className="gem-hbar-val">
                        {p.chats} {t("chatsShort")} · {formatCompact(p.messages)} {t("messagesShort")} · {fmtMoney(costVal)}
                      </span>
                    </div>
                    <div className="gem-hbar-track">
                      <div className="gem-hbar-fill tag" style={{ width: `${pct}%` }} />
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("passportsTitle")}</h4>
            <span className="gem-stats-muted">
              {t("passportsCount", { count: formatNum(passportStats?.total_passports ?? 0) })}
            </span>
          </div>

          <div className="gem-stats-graph-summary">
            <div className="gem-graph-pill">
              <span>{t("inProjects")}</span>
              <strong>{formatNum(passportStats?.project_linked_chats ?? 0)}</strong>
            </div>
            <div className="gem-graph-pill">
              <span>{t("oneOff")}</span>
              <strong>{formatNum(passportStats?.one_off_chats ?? 0)}</strong>
            </div>
            <div className="gem-graph-pill">
              <span>Inbox</span>
              <strong>{formatNum(passportStats?.inbox_chats ?? 0)}</strong>
            </div>
            <div className="gem-graph-pill">
              <span>{t("continuations")}</span>
              <strong>
                {formatNum(passportStats?.total_continuations ?? 0)} (
                {formatNum(passportStats?.chats_with_continuations ?? 0)} {t("chatsShort")})
              </strong>
            </div>
          </div>

          {(passportStats?.top_domains.length ?? 0) > 0 && (
            <>
              <div className="gem-stats-subhead">{t("topDomains")}</div>
              <div className="gem-stats-inline-legend">
                {passportStats!.top_domains.slice(0, 10).map((d) => (
                  <span key={d.label} className="gem-top-badge">
                    {d.label}: {d.count}
                  </span>
                ))}
              </div>
            </>
          )}

          {(passportStats?.top_artifacts.length ?? 0) > 0 && (
            <>
              <div className="gem-stats-subhead">{t("topArtifacts")}</div>
              <div className="gem-stats-inline-legend">
                {passportStats!.top_artifacts.slice(0, 10).map((a) => (
                  <span key={a.label} className="gem-top-badge">
                    {a.label}: {a.count}
                  </span>
                ))}
              </div>
            </>
          )}
        </div>
      </div>

      {/* 5. Tags & Knowledge Graph */}
      <div className="gem-stats-section-title">
        <Network size={16} />
        <h3>{t("tagsGraphSectionTitle")}</h3>
      </div>

      <div className="gem-stats-grid-2">
        {/* Top Tags */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>
              <Tag size={15} style={{ verticalAlign: "text-bottom", marginRight: 6 }} />
              {t("topTagsTitle")}
            </h4>
            <span className="gem-stats-muted">{t("clickToFilter")}</span>
          </div>
          {stats.top_tags.length === 0 ? (
            <div className="gem-stats-empty">{t("noTagsYet")}</div>
          ) : (
            <div className="gem-stats-hbar-list">
              {stats.top_tags.slice(0, 12).map((tItem) => {
                const pct = Math.max(
                  4,
                  Math.round((tItem.chats / maxTagChats) * 100),
                );
                return (
                  <button
                    key={tItem.tag}
                    type="button"
                    className={`gem-hbar-item clickable ${
                      filter.tag === tItem.tag ? "active" : ""
                    }`}
                    onClick={() =>
                      onFilterChange({ ...filter, tag: filter.tag === tItem.tag ? "" : tItem.tag })
                    }
                  >
                    <div className="gem-hbar-meta">
                      <span className="gem-hbar-name">#{tItem.tag}</span>
                      <span className="gem-hbar-val">
                        {t("tagAvgSub", {
                          chats: tItem.chats,
                          avg: tItem.avg_messages.toFixed(1),
                        })}
                      </span>
                    </div>
                    <div className="gem-hbar-track">
                      <div className="gem-hbar-fill tag" style={{ width: `${pct}%` }} />
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {/* Graph & Annotations */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>{t("graphLinksTitle")}</h4>
            <span className="gem-stats-muted">
              {t("graphLinksCount", { count: formatNum(stats.graph_stats.total_edges) })}
            </span>
          </div>

          <div className="gem-stats-graph-summary">
            <div className="gem-graph-pill">
              <span>Semantic</span>
              <strong>
                {formatNum(stats.graph_stats.semantic_edges)} (
                {Math.round(
                  (stats.graph_stats.semantic_edges / totalGraphEdges) * 100,
                )}
                %)
              </strong>
            </div>
            <div className="gem-graph-pill">
              <span>Manual</span>
              <strong>
                {formatNum(stats.graph_stats.manual_edges)} (
                {Math.round(
                  (stats.graph_stats.manual_edges / totalGraphEdges) * 100,
                )}
                %)
              </strong>
            </div>
            <div className="gem-graph-pill">
              <span>Tag</span>
              <strong>
                {formatNum(stats.graph_stats.tag_edges)} (
                {Math.round(
                  (stats.graph_stats.tag_edges / totalGraphEdges) * 100,
                )}
                %)
              </strong>
            </div>
            <div className="gem-graph-pill">
              <span>{t("connectedIsolated")}</span>
              <strong>
                {formatNum(stats.graph_stats.connected_chats)} /{" "}
                {formatNum(stats.graph_stats.isolated_chats)}
              </strong>
            </div>
          </div>

          <div className="gem-stats-subhead">{t("annotationCoverage")}</div>
          <div className="gem-stats-hbar-list compact">
            {[
              { key: "tags", label: t("covTags"), val: ov.chats_with_tags },
              { key: "notes", label: t("covNotes"), val: ov.chats_with_notes },
              { key: "title", label: t("covCustomTitle"), val: ov.chats_with_custom_title },
              { key: "pinned", label: t("covPinned"), val: ov.pinned_chats },
            ].map((row) => {
              const denom = Math.max(1, ov.total_chats);
              const pct = Math.round((row.val / denom) * 100);
              return (
                <div key={row.key} className="gem-hbar-item">
                  <div className="gem-hbar-meta">
                    <span className="gem-hbar-name">{row.label}</span>
                    <span className="gem-hbar-val">
                      {formatNum(row.val)} ({pct}%)
                    </span>
                  </div>
                  <div className="gem-hbar-track">
                    <div
                      className="gem-hbar-fill accent"
                      style={{ width: `${row.val > 0 ? Math.max(2, pct) : 0}%` }}
                    />
                  </div>
                </div>
              );
            })}
          </div>

          {stats.graph_stats.top_hubs.length > 0 && (
            <>
              <div className="gem-stats-subhead">{t("topGraphHubs")}</div>
              <div className="gem-stats-hubs">
                {stats.graph_stats.top_hubs.slice(0, 5).map((hub) => (
                  <button
                    key={hub.chat_id}
                    type="button"
                    className="gem-hub-row"
                    onClick={() => onSelectChat(hub.chat_id)}
                  >
                    <span
                      className="gem-legend-dot"
                      style={{ backgroundColor: getProviderColor(hub.provider) }}
                    />
                    <span className="gem-top-title">
                      {hub.custom_title || hub.title}
                    </span>
                    <span className="gem-top-metric">{hub.degree} {t("linksSuffix")}</span>
                  </button>
                ))}
              </div>
            </>
          )}
        </div>
      </div>
      <StatsCharts
        stats={stats}
        costMode={costMode}
        fmtMoney={fmtMoney}
        onSelectChat={onSelectChat}
        onFilterProject={(pid) =>
          onFilterChange({ ...filter, project: filter.project === pid ? "" : pid })
        }
      />

      <StatsInsights
        stats={stats}
        costMode={costMode}
        fmtMoney={fmtMoney}
        onSelectChat={onSelectChat}
      />

      {/* Archive Health */}
      {health && (
        <div className="gem-stats-card gem-stats-full">
          <div className="gem-stats-card-head">
            <h4>
              <Activity size={15} style={{ verticalAlign: "text-bottom", marginRight: 6 }} />
              {t("archiveHealthTitle")}
            </h4>
            <span className="gem-stats-muted">
              {t("vectorChunks", { count: formatNum(health.total_embedding_chunks) })}
            </span>
          </div>
          <div className="gem-stats-hbar-list compact">
            {[
              { key: "emb", label: t("healthEmbeddings"), val: health.chats_with_embeddings },
              { key: "pass", label: t("healthPassports"), val: health.chats_with_passports },
              { key: "sum", label: t("healthSummaries"), val: health.chats_with_ai_summaries },
              { key: "mod", label: t("healthModel"), val: health.chats_with_model },
              { key: "ts", label: t("healthTimestamps"), val: health.chats_with_timestamps },
            ].map((row) => {
              const denom = Math.max(1, ov.total_chats);
              const pct = Math.round((row.val / denom) * 100);
              return (
                <div key={row.key} className="gem-hbar-item">
                  <div className="gem-hbar-meta">
                    <span className="gem-hbar-name">{row.label}</span>
                    <span className="gem-hbar-val">
                      {formatNum(row.val)} / {formatNum(ov.total_chats)} ({pct}%)
                    </span>
                  </div>
                  <div className="gem-hbar-track">
                    <div
                      className="gem-hbar-fill accent"
                      style={{ width: `${row.val > 0 ? Math.max(2, pct) : 0}%` }}
                    />
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {showWrapped && (
        <StatsWrappedModal
          stats={stats}
          costMode={costMode}
          fmtMoney={fmtMoney}
          onClose={() => setShowWrapped(false)}
        />
      )}
    </div>
  );
}
