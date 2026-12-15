import { useCallback, useEffect, useMemo, useState } from "react";
import {
  BarChart3,
  Bot,
  Calendar,
  Code2,
  FileText,
  Flame,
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
  X,
} from "lucide-react";
import type { ApiClient } from "../api/client";
import type {
  ArchiveStats,
  DailyActivityPoint,
  GoogleAccountSummary,
  StatsQuery,
  TopChatItem,
} from "../api/types";
import { AccountSelect } from "./AccountSelect";
import { ProviderSelect } from "./ProviderSelect";
import { getProviderColor } from "../utils/providers";
import {
  accountsForProviderFilter,
  buildAccountCatalog,
} from "../utils/accounts";

interface StatsViewProps {
  client: ApiClient;
  refreshSignal: number;
  accounts?: GoogleAccountSummary[];
  onSelectChat: (chatId: string) => void;
  onSearchDate?: (date: string) => void;
}

type PeriodPreset = "7d" | "30d" | "90d" | "1y" | "all";
type TimelineGranularity = "day" | "week" | "month";
type TimelineMetric = "messages" | "chats" | "chars";
type ProviderMetric = "chats" | "messages" | "chars";
type TopChatTab = "messages" | "chars" | "branches" | "media";

const PROVIDER_COLORS: Record<string, string> = {
  gemini: getProviderColor("gemini"),
  chatgpt: getProviderColor("chatgpt"),
  claude: getProviderColor("claude"),
  deepseek: getProviderColor("deepseek"),
  perplexity: getProviderColor("perplexity"),
  connectome: getProviderColor("connectome"),
  other: getProviderColor("other"),
};

const MODEL_PALETTE = [
  "#6ea8fe",
  "#81c995",
  "#c58af9",
  "#fdd663",
  "#fa903e",
  "#f28b82",
  "#78d9ec",
  "#8e918f",
];

const WEEKDAYS_RU = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];

function providerColor(provider: string): string {
  return PROVIDER_COLORS[provider.toLowerCase()] ?? "#8e918f";
}

function formatNum(n: number): string {
  return n.toLocaleString("ru-RU");
}

function formatCompact(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 10_000) return `${(n / 1_000).toFixed(1)}K`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return String(n);
}

function formatDateRu(isoDay: string): string {
  const parts = isoDay.slice(0, 10).split("-");
  if (parts.length !== 3) return isoDay;
  return `${parts[2]}.${parts[1]}.${parts[0]}`;
}

function computeDateFrom(preset: PeriodPreset): string | null {
  if (preset === "all") return null;
  const now = new Date();
  const days =
    preset === "7d" ? 7 : preset === "30d" ? 30 : preset === "90d" ? 90 : 365;
  now.setUTCDate(now.getUTCDate() - days);
  return now.toISOString().slice(0, 10);
}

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
  accounts = [],
  onSelectChat,
}: StatsViewProps) {
  const [period, setPeriod] = useState<PeriodPreset>("all");
  const [selectedProvider, setSelectedProvider] = useState<string>("");
  const [selectedAccount, setSelectedAccount] = useState<string>("");
  const [selectedTag, setSelectedTag] = useState<string>("");
  const [selectedDayDetail, setSelectedDayDetail] =
    useState<DailyActivityPoint | null>(null);

  const [timelineGranularity, setTimelineGranularity] =
    useState<TimelineGranularity>("month");
  const [timelineMetric, setTimelineMetric] =
    useState<TimelineMetric>("messages");
  const [providerMetric, setProviderMetric] =
    useState<ProviderMetric>("chats");
  const [topChatTab, setTopChatTab] = useState<TopChatTab>("messages");

  const [stats, setStats] = useState<ArchiveStats | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const loadStats = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const query: StatsQuery = {
        provider: selectedProvider || null,
        account_id: selectedAccount || null,
        tag: selectedTag || null,
        date_from: computeDateFrom(period),
        date_to: null,
      };
      const res = await client.getStats(query);
      setStats(res);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [client, period, selectedProvider, selectedAccount, selectedTag]);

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
      const mKey = topSet.has(pt.model) ? pt.model : "Другие";
      if (mKey === "Другие") hasOther = true;
      let monthMap = rows.get(pt.month);
      if (!monthMap) {
        monthMap = new Map<string, number>();
        rows.set(pt.month, monthMap);
      }
      monthMap.set(mKey, (monthMap.get(mKey) ?? 0) + pt.chats);
    }

    const months = Array.from(rows.keys()).sort();
    const series = hasOther ? [...topModels, "Другие"] : topModels;
    let maxTotal = 0;
    for (const month of months) {
      const mMap = rows.get(month)!;
      let sum = 0;
      for (const v of mMap.values()) sum += v;
      if (sum > maxTotal) maxTotal = sum;
    }
    return { months, series, rows, maxTotal };
  }, [stats]);

  const accountCatalog = useMemo(
    () => buildAccountCatalog(accounts, stats?.available_accounts ?? []),
    [accounts, stats],
  );

  const accountGroups = useMemo(
    () => accountsForProviderFilter(accountCatalog, selectedProvider),
    [accountCatalog, selectedProvider],
  );

  const hasActiveFilters = Boolean(
    period !== "all" || selectedProvider || selectedAccount || selectedTag,
  );

  const resetFilters = () => {
    setPeriod("all");
    setSelectedProvider("");
    setSelectedAccount("");
    setSelectedTag("");
    setSelectedDayDetail(null);
  };

  if (loading && !stats) {
    return (
      <div className="gem-stats-root">
        <div className="gem-stats-loading">
          <RefreshCw size={20} className="gem-spin" />
          <span>Собираем статистику архива…</span>
        </div>
      </div>
    );
  }

  if (error) {
    return (
      <div className="gem-stats-root">
        <div className="gem-stats-error">
          <p>Не удалось загрузить статистику: {error}</p>
          <button
            type="button"
            className="gem-btn-secondary"
            onClick={() => void loadStats()}
          >
            Повторить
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
    1,
    stats.providers.reduce(
      (acc, p) =>
        acc +
        (providerMetric === "chats"
          ? p.chats
          : providerMetric === "messages"
            ? p.messages
            : p.chars),
      0,
    ),
  );

  const topChatsList: TopChatItem[] =
    topChatTab === "messages"
      ? stats.top_chats_by_messages
      : topChatTab === "chars"
        ? stats.top_chats_by_chars
        : topChatTab === "branches"
          ? stats.top_chats_by_branches
          : stats.top_chats_by_media;

  const totalCharsAll = Math.max(1, ov.user_chars + ov.assistant_chars);
  const userCharPct = Math.round((ov.user_chars / totalCharsAll) * 100);
  const assistantCharPct = 100 - userCharPct;

  const totalMsgsUA = Math.max(1, ov.user_messages + ov.assistant_messages);
  const userMsgPct = Math.round((ov.user_messages / totalMsgsUA) * 100);
  const assistantMsgPct = 100 - userMsgPct;

  const totalGraphEdges = Math.max(1, stats.graph_stats.total_edges);

  return (
    <div className="gem-stats-root">
      {/* Header & Global Filters */}
      <div className="gem-stats-header">
        <div className="gem-stats-title-group">
          <BarChart3 size={20} />
          <h2>Статистика архива</h2>
          {loading && <RefreshCw size={14} className="gem-spin" />}
        </div>

        <div className="gem-stats-filters">
          <div className="gem-stats-segmented">
            {(
              [
                ["7d", "7 дн."],
                ["30d", "30 дн."],
                ["90d", "90 дн."],
                ["1y", "Год"],
                ["all", "Всё время"],
              ] as [PeriodPreset, string][]
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                className={period === key ? "active" : ""}
                onClick={() => setPeriod(key)}
              >
                {label}
              </button>
            ))}
          </div>

          <ProviderSelect
            className="gem-stats-select"
            value={selectedProvider}
            availableProviders={stats.available_providers}
            onChange={(val) => {
              setSelectedProvider(val);
              setSelectedAccount("");
            }}
          />

          <AccountSelect
            className="gem-stats-select"
            value={selectedAccount}
            onChange={(val) => {
              setSelectedAccount(val);
              if (val && !selectedProvider && accountGroups.targetProvider) {
                setSelectedProvider(accountGroups.targetProvider);
              }
            }}
            targetProvider={accountGroups.targetProvider}
            connected={accountGroups.connected}
            historical={accountGroups.historical}
          />

          <select
            className="gem-stats-select"
            value={selectedTag}
            onChange={(e) => setSelectedTag(e.target.value)}
            title="Фильтр по тегу"
          >
            <option value="">Все теги</option>
            {stats.available_tags.map((t) => (
              <option key={t} value={t}>
                #{t}
              </option>
            ))}
          </select>

          {hasActiveFilters && (
            <button
              type="button"
              className="gem-stats-reset-btn"
              onClick={resetFilters}
              title="Сбросить фильтры"
            >
              <X size={14} />
              Сбросить
            </button>
          )}

          <button
            type="button"
            className="gem-icon-btn"
            onClick={() => void loadStats()}
            title="Обновить статистику"
          >
            <RefreshCw size={16} />
          </button>
        </div>
      </div>

      {/* 1. KPI Summary Cards */}
      <div className="gem-stats-kpi-grid">
        <div className="gem-stats-kpi-card">
          <div className="gem-stats-kpi-head">
            <span>Чаты</span>
            <MessageSquare size={16} />
          </div>
          <div className="gem-stats-kpi-value">{formatNum(ov.total_chats)}</div>
          <div className="gem-stats-kpi-sub">
            {formatNum(ov.pinned_chats)} закреплено · {formatNum(ov.chats_with_code)} с кодом
          </div>
        </div>

        <div className="gem-stats-kpi-card">
          <div className="gem-stats-kpi-head">
            <span>Сообщения</span>
            <Bot size={16} />
          </div>
          <div className="gem-stats-kpi-value">
            {formatNum(ov.total_messages)}
          </div>
          <div className="gem-stats-kpi-sub">
            Вы: {formatCompact(ov.user_messages)} · ИИ: {formatCompact(ov.assistant_messages)}
          </div>
        </div>

        <div className="gem-stats-kpi-card">
          <div className="gem-stats-kpi-head">
            <span>Объём текста</span>
            <FileText size={16} />
          </div>
          <div className="gem-stats-kpi-value">
            {formatCompact(ov.total_chars)} симв.
          </div>
          <div className="gem-stats-kpi-sub">
            ~{formatCompact(ov.estimated_tokens)} токенов · thinking: {formatCompact(ov.total_thinking_chars)}
          </div>
        </div>

        <div className="gem-stats-kpi-card">
          <div className="gem-stats-kpi-head">
            <span>Медиа и виджеты</span>
            <ImageIcon size={16} />
          </div>
          <div className="gem-stats-kpi-value">
            {formatNum(ov.total_attachments + ov.total_widgets)}
          </div>
          <div className="gem-stats-kpi-sub">
            {formatNum(ov.total_attachments)} вложений · {formatNum(ov.total_widgets)} виджетов
          </div>
        </div>

        <div className="gem-stats-kpi-card">
          <div className="gem-stats-kpi-head">
            <span>Серия активности</span>
            <Flame size={16} />
          </div>
          <div className="gem-stats-kpi-value">
            {ov.current_streak_days} дн.
          </div>
          <div className="gem-stats-kpi-sub">
            Рекорд: {ov.longest_streak_days} дн. · Активных дней: {ov.active_days_count}
          </div>
        </div>
      </div>

      {/* 2. Activity over time */}
      <div className="gem-stats-section-title">
        <Calendar size={16} />
        <h3>Активность во времени</h3>
      </div>

      {/* Contribution Heatmap */}
      <div className="gem-stats-card gem-stats-full">
        <div className="gem-stats-card-head">
          <div>
            <h4>Тепловая карта активности (53 недели)</h4>
            <span className="gem-stats-muted">
              {ov.most_productive_day
                ? `Самый продуктивный день: ${formatDateRu(ov.most_productive_day.date)} (${ov.most_productive_day.messages} сообщ., ${ov.most_productive_day.chats} чат.)`
                : "Нет данных об активности"}
            </span>
          </div>
          <div className="gem-stats-heatmap-legend">
            <span>Меньше</span>
            {[0, 1, 2, 3, 4].map((lvl) => (
              <span key={lvl} className={`gem-hm-cell lvl-${lvl}`} />
            ))}
            <span>Больше</span>
          </div>
        </div>

        <div className="gem-stats-heatmap-wrap">
          <div className="gem-stats-heatmap-days">
            {WEEKDAYS_RU.map((wd, idx) => (
              <span key={wd} style={{ opacity: idx % 2 === 0 ? 1 : 0 }}>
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
                    ? `${formatDateRu(cell.date)}: ${cell.point.messages} сообщ., ${cell.point.chats} чат.`
                    : `${formatDateRu(cell.date)}: нет активности`;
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
              {selectedDayDetail.chats} чат., {selectedDayDetail.messages}{" "}
              сообщ., {formatCompact(selectedDayDetail.chars)} симв.
            </span>
            <button
              type="button"
              className="gem-icon-btn"
              onClick={() => setSelectedDayDetail(null)}
              title="Скрыть"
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
            <h4>Динамика активности</h4>
            <div className="gem-stats-controls-inline">
              <div className="gem-stats-segmented small">
                {(
                  [
                    ["day", "День"],
                    ["week", "Нед"],
                    ["month", "Мес"],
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
                    ["messages", "Сообщ."],
                    ["chats", "Чаты"],
                    ["chars", "Симв."],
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
            <div className="gem-stats-empty">Нет данных за выбранный период</div>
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
                      title={`${pt.label}\nЧаты: ${pt.chats}\nСообщения: ${pt.messages}\nСимволы: ${formatNum(pt.chars)}`}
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
            <h4>Ритм по часам и дням недели</h4>
            <span className="gem-stats-muted">Время сообщений (UTC)</span>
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
                <span className="gem-rhythm-wd-lbl">{WEEKDAYS_RU[wd]}</span>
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
                      title={`${WEEKDAYS_RU[wd]}, ${String(hr).padStart(2, "0")}:00–${String(hr).padStart(2, "0")}:59 — ${val} сообщ.`}
                    />
                  );
                })}
              </div>
            ))}
          </div>
        </div>
      </div>

      {/* 3. Providers & Models */}
      <div className="gem-stats-section-title">
        <Sparkles size={16} />
        <h3>Провайдеры и модели</h3>
      </div>

      <div className="gem-stats-grid-2">
        {/* Providers Donut */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>Провайдеры</h4>
            <div className="gem-stats-segmented small">
              {(
                [
                  ["chats", "Чаты"],
                  ["messages", "Сообщ."],
                  ["chars", "Симв."],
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
            <div className="gem-stats-empty">Нет данных</div>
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
                          : p.chars;
                    const frac = val / totalProviderMetric;
                    const dash = frac * circ;
                    const el = (
                      <circle
                        key={p.provider}
                        cx="60"
                        cy="60"
                        r={radius}
                        fill="none"
                        stroke={providerColor(p.provider)}
                        strokeWidth="16"
                        strokeDasharray={`${dash} ${circ - dash}`}
                        strokeDashoffset={-offset}
                        transform="rotate(-90 60 60)"
                        style={{ cursor: "pointer" }}
                        onClick={() =>
                          setSelectedProvider((cur) =>
                            cur === p.provider ? "" : p.provider,
                          )
                        }
                      >
                        <title>{`${p.provider}: ${formatNum(val)} (${Math.round(frac * 100)}%)`}</title>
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
                  {formatCompact(totalProviderMetric)}
                </text>
                <text
                  x="60"
                  y="72"
                  textAnchor="middle"
                  className="gem-donut-center-lbl"
                >
                  {providerMetric === "chats"
                    ? "чатов"
                    : providerMetric === "messages"
                      ? "сообщ."
                      : "симв."}
                </text>
              </svg>

              <div className="gem-stats-donut-legend">
                {stats.providers.map((p) => {
                  const val =
                    providerMetric === "chats"
                      ? p.chats
                      : providerMetric === "messages"
                        ? p.messages
                        : p.chars;
                  const pct = Math.round((val / totalProviderMetric) * 100);
                  return (
                    <button
                      key={p.provider}
                      type="button"
                      className={`gem-legend-row ${
                        selectedProvider === p.provider ? "active" : ""
                      }`}
                      onClick={() =>
                        setSelectedProvider((cur) =>
                          cur === p.provider ? "" : p.provider,
                        )
                      }
                    >
                      <span
                        className="gem-legend-dot"
                        style={{ backgroundColor: providerColor(p.provider) }}
                      />
                      <span className="gem-legend-name">{p.provider}</span>
                      <span className="gem-legend-val">
                        {formatCompact(val)} ({pct}%)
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
            <h4>Модели и Thinking</h4>
            <span className="gem-stats-muted">Топ моделей</span>
          </div>
          {stats.models.length === 0 ? (
            <div className="gem-stats-empty">Нет данных</div>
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
                          style={{ backgroundColor: providerColor(m.provider) }}
                        />
                        {m.model}
                      </span>
                      <span className="gem-hbar-val">
                        {m.chats} чат. · {formatCompact(m.messages)} сообщ.
                        {m.thinking_messages > 0 &&
                          ` · 🧠 ${m.thinking_messages}`}
                      </span>
                    </div>
                    <div className="gem-hbar-track">
                      <div
                        className="gem-hbar-fill"
                        style={{
                          width: `${pct}%`,
                          backgroundColor: providerColor(m.provider),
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
            <h4>Эволюция моделей по месяцам (чаты)</h4>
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
                  {m}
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
                        return (
                          <div
                            key={m}
                            style={{
                              height: `${segPct}%`,
                              backgroundColor:
                                MODEL_PALETTE[idx % MODEL_PALETTE.length],
                            }}
                            title={`${month} · ${m}: ${val} чат.`}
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

      {/* 4. Depth & Structure */}
      <div className="gem-stats-section-title">
        <Layers size={16} />
        <h3>Глубина и структура диалогов</h3>
      </div>

      <div className="gem-stats-grid-2">
        {/* Chat length distribution */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>Распределение длины чатов</h4>
            <span className="gem-stats-muted">Сообщений в чате</span>
          </div>
          <div className="gem-stats-hbar-list">
            {stats.length_buckets.map((b) => {
              const pct = Math.round((b.chats / maxLengthBucket) * 100);
              return (
                <div key={b.label} className="gem-hbar-item">
                  <div className="gem-hbar-meta">
                    <span className="gem-hbar-name">{b.label} сообщ.</span>
                    <span className="gem-hbar-val">{formatNum(b.chats)} чат.</span>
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
            <h4>Баланс диалога и структура контента</h4>
          </div>

          <div className="gem-stats-ratio-block">
            <div className="gem-ratio-label">
              <span>
                <User size={13} /> Вы ({userMsgPct}% сообщ.)
              </span>
              <span>
                <Bot size={13} /> ИИ ({assistantMsgPct}% сообщ.)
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
              <span>Вы ({userCharPct}% текста)</span>
              <span>ИИ ({assistantCharPct}% текста)</span>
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
                <span>чатов с кодом</span>
              </div>
            </div>
            <div className="gem-mini-stat">
              <GitBranch size={15} />
              <div>
                <strong>{formatNum(ov.branched_chats)}</strong>
                <span>с ветвлением ({formatNum(ov.non_active_branch_messages)} отв.)</span>
              </div>
            </div>
            <div className="gem-mini-stat">
              <Sparkles size={15} />
              <div>
                <strong>{formatNum(ov.thinking_messages)}</strong>
                <span>сообщений с thinking</span>
              </div>
            </div>
            <div className="gem-mini-stat">
              <Pin size={15} />
              <div>
                <strong>{formatNum(ov.annotated_chats)}</strong>
                <span>с аннотациями</span>
              </div>
            </div>
          </div>
        </div>
      </div>

      {/* Top Chats Leaderboard */}
      <div className="gem-stats-card gem-stats-full">
        <div className="gem-stats-card-head">
          <h4>Топ чатов</h4>
          <div className="gem-stats-segmented small">
            {(
              [
                ["messages", "По сообщениям"],
                ["chars", "По объёму"],
                ["branches", "По ветвлению"],
                ["media", "По медиа/виджетам"],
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
          <div className="gem-stats-empty">Нет подходящих чатов</div>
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
                  style={{ backgroundColor: providerColor(chat.provider) }}
                />
                <span className="gem-top-title">
                  {chat.custom_title || chat.title}
                </span>
                {chat.model && (
                  <span className="gem-top-badge">{chat.model}</span>
                )}
                <span className="gem-top-metric">
                  {topChatTab === "messages" && `${formatNum(chat.message_count)} сообщ.`}
                  {topChatTab === "chars" && `${formatCompact(chat.total_chars)} симв.`}
                  {topChatTab === "branches" && `${formatNum(chat.branch_messages)} ветвл.`}
                  {topChatTab === "media" &&
                    `${chat.attachment_count} влож. · ${chat.widget_count} видж.`}
                </span>
              </button>
            ))}
          </div>
        )}
      </div>

      {/* 5. Tags & Knowledge Graph */}
      <div className="gem-stats-section-title">
        <Network size={16} />
        <h3>Теги и граф знаний</h3>
      </div>

      <div className="gem-stats-grid-2">
        {/* Top Tags */}
        <div className="gem-stats-card">
          <div className="gem-stats-card-head">
            <h4>
              <Tag size={15} style={{ verticalAlign: "text-bottom", marginRight: 6 }} />
              Топ тегов
            </h4>
            <span className="gem-stats-muted">Клик фильтрует</span>
          </div>
          {stats.top_tags.length === 0 ? (
            <div className="gem-stats-empty">Теги ещё не добавлены</div>
          ) : (
            <div className="gem-stats-hbar-list">
              {stats.top_tags.slice(0, 12).map((t) => {
                const pct = Math.max(
                  4,
                  Math.round((t.chats / maxTagChats) * 100),
                );
                return (
                  <button
                    key={t.tag}
                    type="button"
                    className={`gem-hbar-item clickable ${
                      selectedTag === t.tag ? "active" : ""
                    }`}
                    onClick={() =>
                      setSelectedTag((cur) => (cur === t.tag ? "" : t.tag))
                    }
                  >
                    <div className="gem-hbar-meta">
                      <span className="gem-hbar-name">#{t.tag}</span>
                      <span className="gem-hbar-val">
                        {t.chats} чат. · ср. {t.avg_messages.toFixed(1)} сообщ.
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
            <h4>Граф связей и аннотации</h4>
            <span className="gem-stats-muted">
              {formatNum(stats.graph_stats.total_edges)} связей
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
              <span>Связных / Изолир.</span>
              <strong>
                {formatNum(stats.graph_stats.connected_chats)} /{" "}
                {formatNum(stats.graph_stats.isolated_chats)}
              </strong>
            </div>
          </div>

          <div className="gem-stats-subhead">Покрытие аннотациями</div>
          <div className="gem-stats-hbar-list compact">
            {[
              { label: "С тегами", val: ov.chats_with_tags },
              { label: "С заметками", val: ov.chats_with_notes },
              { label: "Своё название", val: ov.chats_with_custom_title },
              { label: "Закреплённые", val: ov.pinned_chats },
            ].map((row) => {
              const denom = Math.max(1, ov.total_chats);
              const pct = Math.round((row.val / denom) * 100);
              return (
                <div key={row.label} className="gem-hbar-item">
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
              <div className="gem-stats-subhead">Топ хабов графа</div>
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
                      style={{ backgroundColor: providerColor(hub.provider) }}
                    />
                    <span className="gem-top-title">
                      {hub.custom_title || hub.title}
                    </span>
                    <span className="gem-top-metric">{hub.degree} связей</span>
                  </button>
                ))}
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
