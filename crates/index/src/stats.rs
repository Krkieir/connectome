use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::params_from_iter;
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

use crate::pricing::{TokenCostEstimate, WhatIfCostItem, compute_what_if_costs, resolve_model_pricing};
use crate::projects::parse_rfc3339_unix_secs;
use crate::stats_extra::{
    BurstWeekStat, ExactUsageStats, GraphInsights, KeywordStat, ModelBattleStat, MonthDeltaStats,
    PaceStats, ReentryChatItem, RhythmSummary, ScatterPoint, StyleMarkerStats, WrappedSummary,
    compute_graph_insights, compute_month_delta, compute_wrapped_summary,
};
use crate::stats_text::{
    analyze_user_style, compute_median_f64, compute_median_i64, count_cyrillic_and_other,
    detect_rich_markup, estimate_tokens_from_counts, extract_code_blocks, extract_keywords,
};
use crate::{AccountFilterOption, IndexDb, IndexError};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StatsQuery {
    pub provider: Option<String>,
    #[serde(default)]
    pub account_id: Option<String>,
    pub tag: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DailyActivityPoint {
    pub date: String,
    pub chats: i64,
    pub messages: i64,
    pub chars: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MonthlyProviderPoint {
    pub month: String,
    pub provider: String,
    pub chats: i64,
    pub messages: i64,
    pub chars: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MonthlyModelPoint {
    pub month: String,
    pub model: String,
    pub chats: i64,
    pub messages: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HourWeekdayCell {
    /// 0 = Monday .. 6 = Sunday
    pub weekday: u8,
    /// 0..23
    pub hour: u8,
    pub messages: i64,
    pub chats: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DailyCostPoint {
    pub date: String,
    pub chats: i64,
    pub direct_usd: f64,
    pub cached_usd: f64,
    pub context_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonthlyCostPoint {
    pub month: String,
    pub chats: i64,
    pub direct_usd: f64,
    pub cached_usd: f64,
    pub context_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CodeLanguageStat {
    pub language: String,
    pub blocks: i64,
    pub chats: i64,
    pub chars: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AccountStat {
    pub provider: String,
    pub account_id: Option<String>,
    pub account_label: String,
    pub chats: i64,
    pub messages: i64,
    pub chars: i64,
    pub attachments: i64,
    pub widgets: i64,
    pub cost_direct_usd: f64,
    pub cost_cached_usd: f64,
    pub cost_context_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectStat {
    pub project_id: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub chats: i64,
    pub messages: i64,
    pub chars: i64,
    pub cost_direct_usd: f64,
    pub cost_cached_usd: f64,
    pub cost_context_usd: f64,
    pub first_activity_at: Option<i64>,
    pub last_activity_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LabelCountStat {
    pub label: String,
    pub count: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PassportOverviewStats {
    pub total_passports: i64,
    pub one_off_chats: i64,
    pub project_linked_chats: i64,
    pub inbox_chats: i64,
    pub chats_with_continuations: i64,
    pub total_continuations: i64,
    pub top_domains: Vec<LabelCountStat>,
    pub top_artifacts: Vec<LabelCountStat>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PromptStats {
    pub avg_user_chars: f64,
    pub median_user_chars: f64,
    pub avg_assistant_chars: f64,
    pub median_assistant_chars: f64,
    pub response_expansion_ratio: f64,
    pub short_prompts: i64,
    pub medium_prompts: i64,
    pub long_prompts: i64,
    pub huge_prompts: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DurationStats {
    pub avg_duration_secs: f64,
    pub median_duration_secs: f64,
    pub max_duration_secs: i64,
    pub multi_day_chats: i64,
    pub total_span_hours: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveHealthStats {
    pub chats_with_embeddings: i64,
    pub total_embedding_chunks: i64,
    pub chats_with_passports: i64,
    pub chats_with_ai_summaries: i64,
    pub chats_with_model: i64,
    pub chats_with_timestamps: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderStat {
    pub provider: String,
    pub chats: i64,
    pub messages: i64,
    pub chars: i64,
    pub attachments: i64,
    pub widgets: i64,
    #[serde(default)]
    pub input_tokens: i64,
    #[serde(default)]
    pub output_tokens: i64,
    #[serde(default)]
    pub context_input_tokens: i64,
    #[serde(default)]
    pub cost_direct_usd: f64,
    #[serde(default)]
    pub cost_cached_usd: f64,
    #[serde(default)]
    pub cost_context_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelStat {
    pub model: String,
    pub provider: String,
    pub chats: i64,
    pub messages: i64,
    pub chars: i64,
    pub thinking_messages: i64,
    pub thinking_chars: i64,
    pub assistant_chars: i64,
    #[serde(default)]
    pub input_tokens: i64,
    #[serde(default)]
    pub output_tokens: i64,
    #[serde(default)]
    pub context_input_tokens: i64,
    #[serde(default)]
    pub cost_direct_usd: f64,
    #[serde(default)]
    pub cost_cached_usd: f64,
    #[serde(default)]
    pub cost_context_usd: f64,
    #[serde(default)]
    pub pricing_tier: String,
    #[serde(default)]
    pub pricing_is_fallback: bool,
    #[serde(default)]
    pub thinking_share_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LengthBucket {
    pub label: String,
    pub min_msgs: i64,
    pub max_msgs: Option<i64>,
    pub chats: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TopChatItem {
    pub chat_id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub provider: String,
    pub model: Option<String>,
    pub updated_at: String,
    pub message_count: i64,
    pub total_chars: i64,
    pub branch_messages: i64,
    pub attachment_count: i64,
    pub widget_count: i64,
    #[serde(default)]
    pub input_tokens: i64,
    #[serde(default)]
    pub output_tokens: i64,
    #[serde(default)]
    pub context_input_tokens: i64,
    #[serde(default)]
    pub cost_direct_usd: f64,
    #[serde(default)]
    pub cost_cached_usd: f64,
    #[serde(default)]
    pub cost_context_usd: f64,
    #[serde(default)]
    pub pricing_tier: String,
    #[serde(default)]
    pub pricing_is_fallback: bool,
    #[serde(default)]
    pub duration_secs: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TagStat {
    pub tag: String,
    pub chats: i64,
    pub total_messages: i64,
    pub avg_messages: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphHubItem {
    pub chat_id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub provider: String,
    pub degree: i64,
    pub semantic_degree: i64,
    pub manual_degree: i64,
    pub tag_degree: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphOverviewStats {
    pub total_edges: i64,
    pub semantic_edges: i64,
    pub manual_edges: i64,
    pub tag_edges: i64,
    pub connected_chats: i64,
    pub isolated_chats: i64,
    pub top_hubs: Vec<GraphHubItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OverviewStats {
    pub total_chats: i64,
    pub total_messages: i64,
    pub user_messages: i64,
    pub assistant_messages: i64,
    pub total_chars: i64,
    pub user_chars: i64,
    pub assistant_chars: i64,
    pub total_thinking_chars: i64,
    pub thinking_messages: i64,
    pub estimated_tokens: i64,
    #[serde(default)]
    pub naive_estimated_tokens: i64,
    #[serde(default)]
    pub cyrillic_share_pct: f64,
    #[serde(default)]
    pub regeneration_ratio: f64,
    #[serde(default)]
    pub median_chat_messages: f64,
    #[serde(default)]
    pub median_chat_cost_direct_usd: f64,
    #[serde(default)]
    pub median_chat_cost_cached_usd: f64,
    #[serde(default)]
    pub median_chat_cost_context_usd: f64,
    #[serde(default)]
    pub most_expensive_day: Option<DailyCostPoint>,
    #[serde(default)]
    pub input_tokens: i64,
    #[serde(default)]
    pub output_tokens: i64,
    #[serde(default)]
    pub thinking_tokens: i64,
    #[serde(default)]
    pub context_input_tokens: i64,
    #[serde(default)]
    pub estimated_cost_direct_usd: f64,
    #[serde(default)]
    pub estimated_cost_cached_usd: f64,
    #[serde(default)]
    pub estimated_cost_context_usd: f64,
    #[serde(default)]
    pub avg_cost_per_chat_direct_usd: f64,
    #[serde(default)]
    pub avg_cost_per_chat_cached_usd: f64,
    #[serde(default)]
    pub avg_cost_per_chat_context_usd: f64,
    #[serde(default)]
    pub chats_with_known_model_pricing: i64,
    #[serde(default)]
    pub chats_with_fallback_pricing: i64,
    pub total_attachments: i64,
    pub total_widgets: i64,
    pub branched_chats: i64,
    pub non_active_branch_messages: i64,
    pub pinned_chats: i64,
    pub annotated_chats: i64,
    pub chats_with_notes: i64,
    pub chats_with_custom_title: i64,
    pub chats_with_tags: i64,
    pub chats_with_code: i64,
    pub current_streak_days: i64,
    pub longest_streak_days: i64,
    pub active_days_count: i64,
    pub most_productive_day: Option<DailyActivityPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ArchiveStats {
    pub overview: OverviewStats,
    pub daily_activity: Vec<DailyActivityPoint>,
    pub monthly_by_provider: Vec<MonthlyProviderPoint>,
    pub monthly_by_model: Vec<MonthlyModelPoint>,
    #[serde(default)]
    pub monthly_cost: Vec<MonthlyCostPoint>,
    pub hourly_weekday_matrix: Vec<HourWeekdayCell>,
    pub providers: Vec<ProviderStat>,
    pub models: Vec<ModelStat>,
    pub length_buckets: Vec<LengthBucket>,
    pub top_chats_by_messages: Vec<TopChatItem>,
    pub top_chats_by_chars: Vec<TopChatItem>,
    #[serde(default)]
    pub top_chats_by_cost: Vec<TopChatItem>,
    #[serde(default)]
    pub top_chats_by_duration: Vec<TopChatItem>,
    pub top_chats_by_branches: Vec<TopChatItem>,
    pub top_chats_by_media: Vec<TopChatItem>,
    #[serde(default)]
    pub top_code_languages: Vec<CodeLanguageStat>,
    #[serde(default)]
    pub accounts: Vec<AccountStat>,
    #[serde(default)]
    pub project_stats: Vec<ProjectStat>,
    #[serde(default)]
    pub passport_stats: PassportOverviewStats,
    #[serde(default)]
    pub prompt_stats: PromptStats,
    #[serde(default)]
    pub duration_stats: DurationStats,
    #[serde(default)]
    pub archive_health: ArchiveHealthStats,
    #[serde(default)]
    pub style_markers: StyleMarkerStats,
    #[serde(default)]
    pub rhythm_summary: RhythmSummary,
    #[serde(default)]
    pub pace_stats: PaceStats,
    #[serde(default)]
    pub top_keywords: Vec<KeywordStat>,
    #[serde(default)]
    pub what_if_costs: Vec<WhatIfCostItem>,
    #[serde(default)]
    pub model_battle: Vec<ModelBattleStat>,
    #[serde(default)]
    pub heavy_context_chats: Vec<TopChatItem>,
    #[serde(default)]
    pub top_chats_by_density: Vec<TopChatItem>,
    #[serde(default)]
    pub on_this_day: Vec<TopChatItem>,
    #[serde(default)]
    pub forgotten_gems: Vec<TopChatItem>,
    #[serde(default)]
    pub reentry_chats: Vec<ReentryChatItem>,
    #[serde(default)]
    pub scatter_points: Vec<ScatterPoint>,
    #[serde(default)]
    pub graph_insights: GraphInsights,
    #[serde(default)]
    pub month_delta: Option<MonthDeltaStats>,
    #[serde(default)]
    pub exact_usage: ExactUsageStats,
    #[serde(default)]
    pub wrapped: WrappedSummary,
    pub top_tags: Vec<TagStat>,
    pub graph_stats: GraphOverviewStats,
    pub available_providers: Vec<String>,
    #[serde(default)]
    pub available_accounts: Vec<AccountFilterOption>,
    pub available_tags: Vec<String>,
}

fn build_chat_where(query: &StatsQuery, alias: &str) -> (String, Vec<Value>) {
    let mut clauses = Vec::new();
    let mut params = Vec::new();

    if let Some(provider) = query
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all")
    {
        clauses.push(format!("{alias}.provider = ?"));
        params.push(Value::Text(provider.to_string()));
    }

    if let Some(acc) = query
        .account_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(lbl) = acc.strip_prefix("label:") {
            clauses.push(format!("{alias}.account_label = ?"));
            params.push(Value::Text(lbl.to_string()));
        } else {
            clauses.push(format!("{alias}.account_id = ?"));
            params.push(Value::Text(acc.to_string()));
        }
    }

    if let Some(tag) = query
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        clauses.push(format!(
            "EXISTS (SELECT 1 FROM chat_tags ct WHERE ct.chat_id = {alias}.chat_id AND ct.tag = ?)"
        ));
        params.push(Value::Text(tag.to_string()));
    }

    if let Some(project_id) = query
        .project_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        clauses.push(format!(
            "EXISTS (SELECT 1 FROM chat_projects cp WHERE cp.chat_id = {alias}.chat_id AND cp.project_id = ?)"
        ));
        params.push(Value::Text(project_id.to_string()));
    }

    if let Some(date_from) = query
        .date_from
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let day = date_from.get(..10).unwrap_or(date_from);
        clauses.push(format!("substr({alias}.updated_at, 1, 10) >= ?"));
        params.push(Value::Text(day.to_string()));
    }

    if let Some(date_to) = query
        .date_to
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let day = date_to.get(..10).unwrap_or(date_to);
        clauses.push(format!("substr({alias}.updated_at, 1, 10) <= ?"));
        params.push(Value::Text(day.to_string()));
    }

    if clauses.is_empty() {
        (String::new(), params)
    } else {
        (format!("WHERE {}", clauses.join(" AND ")), params)
    }
}

/// Inverse of `parse_day_number`: converts days since Unix epoch to `(year, month, day)`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

/// Computes `(iso_year, iso_week)` from a day number (days since Unix epoch).
fn iso_week_from_day_number(day_num: i64) -> (i64, u32) {
    // 1970-01-01 was Thursday (ISO weekday 4 -> 0=Mon..6=Sun is 3).
    let dow_mon0 = (day_num + 3).rem_euclid(7);
    let thursday = day_num + (3 - dow_mon0);
    let (y, _, _) = civil_from_days(thursday);
    let jan1 = parse_day_number(&format!("{y:04}-01-01")).unwrap_or(thursday);
    let week = ((thursday - jan1) / 7) + 1;
    (y, week as u32)
}

fn day_of_year(year: i64, month: u32, day: u32) -> i64 {
    let jan1 = parse_day_number(&format!("{year:04}-01-01")).unwrap_or(0);
    let cur = parse_day_number(&format!("{year:04}-{month:02}-{day:02}")).unwrap_or(jan1);
    cur - jan1 + 1
}

/// Converts a `YYYY-MM-DD` string into days since Unix epoch (Howard Hinnant's civil-from-days algorithm).
fn parse_day_number(date_str: &str) -> Option<i64> {
    if date_str.len() < 10 {
        return None;
    }
    let y: i64 = date_str[0..4].parse().ok()?;
    let m: i64 = date_str[5..7].parse().ok()?;
    let d: i64 = date_str[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

fn compute_streaks(days_sorted: &[String]) -> (i64, i64) {
    let mut day_nums: Vec<i64> = days_sorted
        .iter()
        .filter_map(|d| parse_day_number(d))
        .collect();
    day_nums.sort_unstable();
    day_nums.dedup();
    if day_nums.is_empty() {
        return (0, 0);
    }

    let mut longest = 1i64;
    let mut current = 1i64;
    for pair in day_nums.windows(2) {
        if pair[1] == pair[0] + 1 {
            current += 1;
            if current > longest {
                longest = current;
            }
        } else {
            current = 1;
        }
    }

    // `current` at the end of the sorted list is the streak ending on the latest active day.
    (current, longest)
}

pub fn get_archive_stats(db: &IndexDb, query: &StatsQuery) -> Result<ArchiveStats, IndexError> {
    let conn = db.lock_conn()?;
    let (where_sql, where_params) = build_chat_where(query, "c");

    // 0. Available filter options (unfiltered)
    let available_providers = {
        let mut stmt =
            conn.prepare("SELECT DISTINCT provider FROM chats ORDER BY provider ASC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out
    };

    let available_accounts = {
        let mut stmt = conn.prepare(
            "SELECT provider,
                    NULLIF(account_id, '') AS acc_id,
                    COALESCE(MAX(NULLIF(account_label, '')), NULLIF(account_id, ''), '') AS acc_label,
                    COUNT(*) AS cnt
             FROM chats
             WHERE (account_id IS NOT NULL AND account_id != '')
                OR (account_label IS NOT NULL AND account_label != '')
             GROUP BY provider, COALESCE(NULLIF(account_id, ''), 'label:' || account_label)
             ORDER BY provider ASC, cnt DESC, acc_label ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AccountFilterOption {
                provider: r.get(0)?,
                account_id: r.get(1)?,
                account_label: r.get(2)?,
                chat_count: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out
    };

    let available_tags = {
        let mut stmt = conn.prepare("SELECT DISTINCT tag FROM chat_tags ORDER BY tag ASC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out
    };

    // 1. Chat-level overview
    let chat_overview_sql = format!(
        "SELECT
            COUNT(*),
            COALESCE(SUM(c.message_count), 0),
            COALESCE(SUM(c.attachment_count), 0),
            COALESCE(SUM(c.widget_count), 0),
            COALESCE(SUM(CASE WHEN c.is_pinned != 0 THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN c.notes_md != '' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN c.custom_title IS NOT NULL AND c.custom_title != '' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN EXISTS (SELECT 1 FROM chat_tags ct WHERE ct.chat_id = c.chat_id) THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN c.is_pinned != 0 OR c.notes_md != '' OR (c.custom_title IS NOT NULL AND c.custom_title != '') OR EXISTS (SELECT 1 FROM chat_tags ct WHERE ct.chat_id = c.chat_id) THEN 1 ELSE 0 END), 0)
         FROM chats c
         {where_sql}"
    );
    let (
        total_chats,
        total_messages_from_chats,
        total_attachments,
        total_widgets,
        pinned_chats,
        chats_with_notes,
        chats_with_custom_title,
        chats_with_tags,
        annotated_chats,
    ): (i64, i64, i64, i64, i64, i64, i64, i64, i64) = conn.query_row(
        &chat_overview_sql,
        params_from_iter(where_params.iter()),
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
            ))
        },
    )?;

    // 2. Message-level overview
    let msg_overview_sql = format!(
        "SELECT
            COUNT(m.id),
            COALESCE(SUM(CASE WHEN m.role = 'user' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN m.role = 'assistant' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(LENGTH(m.content_md)), 0),
            COALESCE(SUM(CASE WHEN m.role = 'user' THEN LENGTH(m.content_md) ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN m.role = 'assistant' THEN LENGTH(m.content_md) ELSE 0 END), 0),
            COALESCE(SUM(LENGTH(m.thinking)), 0),
            COALESCE(SUM(CASE WHEN LENGTH(m.thinking) > 0 THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN m.is_active_branch = 0 THEN 1 ELSE 0 END), 0),
            COUNT(DISTINCT CASE WHEN m.is_active_branch = 0 THEN m.chat_id END),
            COUNT(DISTINCT CASE WHEN instr(m.content_md, '```') > 0 THEN m.chat_id END)
         FROM messages m
         JOIN chats c ON c.chat_id = m.chat_id
         {where_sql}"
    );
    let (
        total_messages_rows,
        user_messages,
        assistant_messages,
        total_chars,
        user_chars,
        assistant_chars,
        total_thinking_chars,
        thinking_messages,
        non_active_branch_messages,
        branched_chats,
        chats_with_code,
    ): (i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64) = conn.query_row(
        &msg_overview_sql,
        params_from_iter(where_params.iter()),
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
            ))
        },
    )?;
    let total_messages = if total_messages_rows > 0 {
        total_messages_rows
    } else {
        total_messages_from_chats
    };

    // 3. Daily activity (chats by updated_at date, messages/chars by COALESCE(NULLIF(m.timestamp,''), c.updated_at))
    let mut daily_map: BTreeMap<String, DailyActivityPoint> = BTreeMap::new();
    {
        let chat_daily_sql = format!(
            "SELECT substr(c.updated_at, 1, 10) AS day, COUNT(*)
             FROM chats c
             {where_sql}
             GROUP BY day"
        );
        let mut stmt = conn.prepare(&chat_daily_sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (day, chats) = row?;
            if parse_day_number(&day).is_some() {
                daily_map.insert(
                    day.clone(),
                    DailyActivityPoint {
                        date: day,
                        chats,
                        messages: 0,
                        chars: 0,
                    },
                );
            }
        }
    }
    {
        let msg_daily_sql = format!(
            "SELECT substr(COALESCE(NULLIF(m.timestamp, ''), c.updated_at), 1, 10) AS day,
                    COUNT(*),
                    COALESCE(SUM(LENGTH(m.content_md)), 0)
             FROM messages m
             JOIN chats c ON c.chat_id = m.chat_id
             {where_sql}
             GROUP BY day"
        );
        let mut stmt = conn.prepare(&msg_daily_sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (day, messages, chars) = row?;
            if parse_day_number(&day).is_some() {
                let entry = daily_map.entry(day.clone()).or_insert(DailyActivityPoint {
                    date: day,
                    chats: 0,
                    messages: 0,
                    chars: 0,
                });
                entry.messages += messages;
                entry.chars += chars;
            }
        }
    }
    let daily_activity: Vec<DailyActivityPoint> = daily_map.into_values().collect();
    let active_days_list: Vec<String> = daily_activity
        .iter()
        .filter(|d| d.messages > 0 || d.chats > 0)
        .map(|d| d.date.clone())
        .collect();
    let active_days_count = active_days_list.len() as i64;
    let (current_streak_days, longest_streak_days) = compute_streaks(&active_days_list);
    let most_productive_day = daily_activity
        .iter()
        .max_by_key(|d| (d.messages, d.chats, d.chars))
        .cloned();

    // 4. Monthly by provider
    let monthly_by_provider = {
        let mut map: BTreeMap<(String, String), MonthlyProviderPoint> = BTreeMap::new();
        let chat_sql = format!(
            "SELECT substr(c.updated_at, 1, 7) AS month, c.provider, COUNT(*)
             FROM chats c
             {where_sql}
             GROUP BY month, c.provider"
        );
        let mut stmt = conn.prepare(&chat_sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (month, provider, chats) = row?;
            if month.len() == 7 {
                map.insert(
                    (month.clone(), provider.clone()),
                    MonthlyProviderPoint {
                        month,
                        provider,
                        chats,
                        messages: 0,
                        chars: 0,
                    },
                );
            }
        }

        let msg_sql = format!(
            "SELECT substr(COALESCE(NULLIF(m.timestamp, ''), c.updated_at), 1, 7) AS month,
                    c.provider,
                    COUNT(*),
                    COALESCE(SUM(LENGTH(m.content_md)), 0)
             FROM messages m
             JOIN chats c ON c.chat_id = m.chat_id
             {where_sql}
             GROUP BY month, c.provider"
        );
        let mut stmt = conn.prepare(&msg_sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        for row in rows {
            let (month, provider, messages, chars) = row?;
            if month.len() == 7 {
                let entry = map
                    .entry((month.clone(), provider.clone()))
                    .or_insert(MonthlyProviderPoint {
                        month,
                        provider,
                        chats: 0,
                        messages: 0,
                        chars: 0,
                    });
                entry.messages += messages;
                entry.chars += chars;
            }
        }
        map.into_values().collect()
    };

    // 5. Monthly by model
    let monthly_by_model = {
        let sql = format!(
            "SELECT substr(c.updated_at, 1, 7) AS month,
                    COALESCE(NULLIF(TRIM(c.model), ''), 'unknown') AS model_name,
                    COUNT(*) AS chats,
                    COALESCE(SUM(c.message_count), 0)
             FROM chats c
             {where_sql}
             GROUP BY month, model_name
             ORDER BY month ASC, chats DESC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            Ok(MonthlyModelPoint {
                month: r.get(0)?,
                model: r.get(1)?,
                chats: r.get(2)?,
                messages: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            let item = row?;
            if item.month.len() == 7 {
                out.push(item);
            }
        }
        out
    };

    // 6. Hourly x Weekday rhythm matrix
    let hourly_weekday_matrix = {
        let extra_cond = if where_sql.is_empty() {
            "WHERE strftime('%H', COALESCE(NULLIF(m.timestamp, ''), c.updated_at)) IS NOT NULL"
                .to_string()
        } else {
            format!(
                "{where_sql} AND strftime('%H', COALESCE(NULLIF(m.timestamp, ''), c.updated_at)) IS NOT NULL"
            )
        };
        let sql = format!(
            "SELECT CAST(strftime('%w', COALESCE(NULLIF(m.timestamp, ''), c.updated_at)) AS INTEGER) AS dow,
                    CAST(strftime('%H', COALESCE(NULLIF(m.timestamp, ''), c.updated_at)) AS INTEGER) AS hr,
                    COUNT(*),
                    COUNT(DISTINCT m.chat_id)
             FROM messages m
             JOIN chats c ON c.chat_id = m.chat_id
             {extra_cond}
             GROUP BY dow, hr"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (dow_sun0, hr, messages, chats) = row?;
            if (0..=6).contains(&dow_sun0) && (0..=23).contains(&hr) {
                let weekday_mon0 = ((dow_sun0 + 6) % 7) as u8;
                out.push(HourWeekdayCell {
                    weekday: weekday_mon0,
                    hour: hr as u8,
                    messages,
                    chats,
                });
            }
        }
        out
    };

    // 6b. Per-chat Cyrillic-aware tokens, exact tokens, costs, code languages, style, keywords, gaps, durations, accounts
    #[derive(Default)]
    struct ChatTextAccum {
        input_cyr: i64,
        input_oth: i64,
        assistant_cyr: i64,
        assistant_oth: i64,
        thinking_cyr: i64,
        thinking_oth: i64,
        ctx_cyr: i64,
        ctx_oth: i64,
        cum_input_cyr: i64,
        cum_input_oth: i64,
        branch_msgs: i64,
        has_timestamp: bool,
        code_chars: i64,
        user_msg_count: i64,
        assistant_msg_count: i64,
        active_assistant_count: i64,
        latex_or_table_hits: i64,
        exact_in: i64,
        exact_out: i64,
        exact_cache: i64,
        exact_msgs: i64,
        prev_ts_secs: Option<i64>,
        max_gap_secs: i64,
        gaps_over_7d: i64,
    }

    struct ChatMetaRow {
        chat_id: String,
        title: String,
        custom_title: Option<String>,
        provider: String,
        account_id: Option<String>,
        account_label: Option<String>,
        model: Option<String>,
        model_key: String,
        updated_at: String,
        message_count: i64,
        attachment_count: i64,
        widget_count: i64,
        is_pinned: bool,
        duration_secs: i64,
    }

    struct ComputedChatCost {
        estimate: TokenCostEstimate,
        pricing_tier: &'static str,
        pricing_is_fallback: bool,
        duration_secs: i64,
    }

    let chat_metas: Vec<ChatMetaRow> = {
        let sql = format!(
            "SELECT c.chat_id, c.title, c.custom_title, c.provider, c.account_id, c.account_label,
                    c.model, c.created_at, c.updated_at, c.message_count, c.attachment_count,
                    c.widget_count, c.is_pinned
             FROM chats c
             {where_sql}"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            let model: Option<String> = r.get(6)?;
            let model_key = model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("unknown")
                .to_string();
            let created_at: String = r.get(7)?;
            let updated_at: String = r.get(8)?;
            let duration_secs = match (
                parse_rfc3339_unix_secs(&created_at),
                parse_rfc3339_unix_secs(&updated_at),
            ) {
                (Some(c), Some(u)) => (u - c).max(0),
                _ => 0,
            };
            Ok(ChatMetaRow {
                chat_id: r.get(0)?,
                title: r.get(1)?,
                custom_title: r.get(2)?,
                provider: r.get(3)?,
                account_id: r.get(4)?,
                account_label: r.get(5)?,
                model,
                model_key,
                updated_at,
                message_count: r.get(9)?,
                attachment_count: r.get(10)?,
                widget_count: r.get(11)?,
                is_pinned: r.get::<_, i64>(12)? != 0,
                duration_secs,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out
    };

    let chat_updated_day_map: HashMap<&str, Option<i64>> = chat_metas
        .iter()
        .map(|m| (m.chat_id.as_str(), m.updated_at.get(..10).and_then(parse_day_number)))
        .collect();
    let max_archive_day = chat_updated_day_map
        .values()
        .filter_map(|v| *v)
        .max()
        .unwrap_or(0);
    let recent_cutoff_day = max_archive_day - 90;

    let mut chat_text_accums: HashMap<String, ChatTextAccum> =
        HashMap::with_capacity(chat_metas.len());
    let mut code_lang_map: HashMap<String, (i64, HashSet<String>, i64)> = HashMap::new();
    let mut keyword_map: HashMap<String, (i64, HashSet<String>, i64, i64)> = HashMap::new();
    let mut user_msg_lens: Vec<i64> = Vec::new();
    let mut assistant_msg_lens: Vec<i64> = Vec::new();
    let mut gap_secs_vec: Vec<i64> = Vec::new();
    let mut blitz_gaps = 0i64;
    let mut normal_gaps = 0i64;
    let mut deep_gaps = 0i64;
    let mut style_markers = StyleMarkerStats::default();
    let mut active_assistant_msgs = 0i64;
    let mut total_cyrillic_chars = 0i64;
    let mut total_other_chars = 0i64;
    let mut short_prompts = 0i64;
    let mut medium_prompts = 0i64;
    let mut long_prompts = 0i64;
    let mut huge_prompts = 0i64;

    {
        let msg_sql = format!(
            "SELECT m.chat_id, m.role, m.is_active_branch, m.timestamp, m.content_md, m.thinking,
                    m.input_tokens, m.output_tokens, m.cache_read_tokens
             FROM messages m
             JOIN chats c ON c.chat_id = m.chat_id
             {where_sql}
             ORDER BY m.chat_id ASC, m.id ASC"
        );
        let mut stmt = conn.prepare(&msg_sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, Option<i64>>(7)?,
                r.get::<_, Option<i64>>(8)?,
            ))
        })?;
        for row in rows {
            let (chat_id, role, is_active, ts_opt, content_md, thinking, ex_in, ex_out, ex_cache) =
                row?;
            let (c_cyr, c_oth) = count_cyrillic_and_other(&content_md);
            let (t_cyr, t_oth) = count_cyrillic_and_other(&thinking);
            let content_len = c_cyr + c_oth;
            total_cyrillic_chars += c_cyr + t_cyr;
            total_other_chars += c_oth + t_oth;

            let blocks = extract_code_blocks(&content_md);
            let has_code_blocks = !blocks.is_empty();
            let mut msg_code_chars = 0i64;
            for (lang, blen) in blocks {
                msg_code_chars += blen;
                let entry = code_lang_map
                    .entry(lang)
                    .or_insert_with(|| (0, HashSet::new(), 0));
                entry.0 += 1;
                entry.1.insert(chat_id.clone());
                entry.2 += blen;
            }

            let (has_latex, has_table) = detect_rich_markup(&content_md);
            if has_latex {
                style_markers.latex_messages += 1;
            }
            if has_table {
                style_markers.table_messages += 1;
            }

            let msg_day = ts_opt
                .as_deref()
                .and_then(|s| s.get(..10))
                .and_then(parse_day_number)
                .or_else(|| chat_updated_day_map.get(chat_id.as_str()).copied().flatten());
            let is_recent = msg_day.is_some_and(|d| d >= recent_cutoff_day);

            if role == "user" {
                style_markers.total_user_messages += 1;
                let sf = analyze_user_style(&content_md, has_code_blocks);
                if sf.polite {
                    style_markers.polite_messages += 1;
                }
                if sf.error_fix {
                    style_markers.error_fix_messages += 1;
                }
                if sf.why_question {
                    style_markers.why_messages += 1;
                }
                if sf.brevity {
                    style_markers.brevity_messages += 1;
                }
                if sf.shout_caps {
                    style_markers.shout_caps_messages += 1;
                }
                if sf.has_code {
                    style_markers.user_code_messages += 1;
                }
                for w in extract_keywords(&content_md, 24) {
                    let entry = keyword_map
                        .entry(w)
                        .or_insert_with(|| (0, HashSet::new(), 0, 0));
                    entry.0 += 1;
                    entry.1.insert(chat_id.clone());
                    if is_recent {
                        entry.2 += 1;
                    } else {
                        entry.3 += 1;
                    }
                }
            }

            let acc = chat_text_accums.entry(chat_id).or_default();
            acc.thinking_cyr += t_cyr;
            acc.thinking_oth += t_oth;
            acc.code_chars += msg_code_chars;
            if has_latex || has_table {
                acc.latex_or_table_hits += 1;
            }
            if ex_in.is_some() || ex_out.is_some() || ex_cache.is_some() {
                acc.exact_in += ex_in.unwrap_or(0).max(0);
                acc.exact_out += ex_out.unwrap_or(0).max(0);
                acc.exact_cache += ex_cache.unwrap_or(0).max(0);
                acc.exact_msgs += 1;
            }
            if let Some(ts_str) = ts_opt.as_deref().filter(|s| !s.trim().is_empty()) {
                acc.has_timestamp = true;
                if let Some(ts_secs) = parse_rfc3339_unix_secs(ts_str) {
                    if let Some(prev) = acc.prev_ts_secs {
                        let gap = (ts_secs - prev).max(0);
                        if gap > 0 {
                            if is_active != 0 && gap <= 86_400 {
                                gap_secs_vec.push(gap);
                                if gap < 60 {
                                    blitz_gaps += 1;
                                } else if gap <= 900 {
                                    normal_gaps += 1;
                                } else {
                                    deep_gaps += 1;
                                }
                            }
                            if gap > acc.max_gap_secs {
                                acc.max_gap_secs = gap;
                            }
                            if gap >= 7 * 86_400 {
                                acc.gaps_over_7d += 1;
                            }
                        }
                    }
                    acc.prev_ts_secs = Some(ts_secs);
                }
            }
            if is_active == 0 {
                acc.branch_msgs += 1;
            }
            if role == "assistant" {
                acc.assistant_msg_count += 1;
                assistant_msg_lens.push(content_len);
                acc.assistant_cyr += c_cyr;
                acc.assistant_oth += c_oth;
                if is_active != 0 {
                    active_assistant_msgs += 1;
                    acc.active_assistant_count += 1;
                    acc.cum_input_cyr += acc.ctx_cyr;
                    acc.cum_input_oth += acc.ctx_oth;
                    acc.ctx_cyr += c_cyr;
                    acc.ctx_oth += c_oth;
                }
            } else {
                if role == "user" {
                    acc.user_msg_count += 1;
                    user_msg_lens.push(content_len);
                    if content_len < 100 {
                        short_prompts += 1;
                    } else if content_len < 500 {
                        medium_prompts += 1;
                    } else if content_len < 2000 {
                        long_prompts += 1;
                    } else {
                        huge_prompts += 1;
                    }
                }
                acc.input_cyr += c_cyr;
                acc.input_oth += c_oth;
                if is_active != 0 {
                    acc.ctx_cyr += c_cyr;
                    acc.ctx_oth += c_oth;
                }
            }
        }
    }

    let mut top_code_languages: Vec<CodeLanguageStat> = code_lang_map
        .into_iter()
        .map(|(language, (blocks, chat_set, chars))| CodeLanguageStat {
            language,
            blocks,
            chats: chat_set.len() as i64,
            chars,
        })
        .collect();
    top_code_languages.sort_by(|a, b| b.blocks.cmp(&a.blocks).then_with(|| b.chars.cmp(&a.chars)));
    top_code_languages.truncate(15);

    let mut chat_costs: HashMap<String, ComputedChatCost> = HashMap::with_capacity(chat_metas.len());
    let mut daily_cost_map: BTreeMap<String, DailyCostPoint> = BTreeMap::new();
    let mut monthly_cost_map: BTreeMap<String, MonthlyCostPoint> = BTreeMap::new();
    let mut provider_cost_map: HashMap<String, TokenCostEstimate> = HashMap::new();
    let mut model_cost_map: HashMap<(String, String), (TokenCostEstimate, &'static str, bool)> =
        HashMap::new();
    let mut account_map: HashMap<(String, String), AccountStat> = HashMap::new();
    let mut cost_total = TokenCostEstimate::default();
    let mut chats_with_known_model_pricing = 0i64;
    let mut chats_with_fallback_pricing = 0i64;
    let mut chats_with_model = 0i64;
    let mut chats_with_timestamps = 0i64;
    let mut top_chats_by_cost: Vec<TopChatItem> = Vec::new();
    let mut top_chats_by_duration: Vec<TopChatItem> = Vec::new();
    let mut chat_msg_counts_vec: Vec<i64> = Vec::with_capacity(chat_metas.len());
    let mut chat_cost_direct_vec: Vec<f64> = Vec::with_capacity(chat_metas.len());
    let mut chat_cost_cached_vec: Vec<f64> = Vec::with_capacity(chat_metas.len());
    let mut chat_cost_context_vec: Vec<f64> = Vec::with_capacity(chat_metas.len());
    let mut chat_durations_vec: Vec<i64> = Vec::with_capacity(chat_metas.len());
    let mut multi_day_chats = 0i64;
    let mut total_span_secs = 0i64;
    let mut max_duration_secs = 0i64;

    for meta in &chat_metas {
        if meta.model.as_deref().is_some_and(|s| !s.trim().is_empty()) {
            chats_with_model += 1;
        }
        let acc = chat_text_accums.get(&meta.chat_id);
        let (
            input_cyr,
            input_oth,
            assistant_cyr,
            assistant_oth,
            thinking_cyr,
            thinking_oth,
            cum_input_cyr,
            cum_input_oth,
            branch_msgs,
            has_ts,
        ) = match acc {
            Some(a) => (
                a.input_cyr,
                a.input_oth,
                a.assistant_cyr,
                a.assistant_oth,
                a.thinking_cyr,
                a.thinking_oth,
                a.cum_input_cyr,
                a.cum_input_oth,
                a.branch_msgs,
                a.has_timestamp,
            ),
            None => (0, 0, 0, 0, 0, 0, 0, 0, 0, false),
        };
        if has_ts {
            chats_with_timestamps += 1;
        }
        let chat_chars = input_cyr + input_oth + assistant_cyr + assistant_oth;
        let input_tokens = if acc.is_some_and(|a| a.exact_msgs > 0 && a.exact_in > 0) {
            acc.map(|a| a.exact_in).unwrap_or(0)
        } else {
            estimate_tokens_from_counts(input_cyr, input_oth)
        };
        let thinking_tokens = estimate_tokens_from_counts(thinking_cyr, thinking_oth);
        let output_tokens = if acc.is_some_and(|a| a.exact_msgs > 0 && a.exact_out > 0) {
            acc.map(|a| a.exact_out).unwrap_or(0)
        } else {
            estimate_tokens_from_counts(
                assistant_cyr + thinking_cyr,
                assistant_oth + thinking_oth,
            )
        };
        let context_input_tokens = if acc.is_some_and(|a| a.exact_msgs > 0 && a.exact_cache > 0) {
            let ex_in = acc.map(|a| a.exact_in).unwrap_or(0);
            let ex_cache = acc.map(|a| a.exact_cache).unwrap_or(0);
            (ex_in + ex_cache).max(input_tokens)
        } else {
            estimate_tokens_from_counts(cum_input_cyr, cum_input_oth).max(input_tokens)
        };
        let pricing = resolve_model_pricing(&meta.model_key, &meta.provider);
        let est = pricing.estimate_cost(
            input_tokens,
            output_tokens,
            thinking_tokens,
            context_input_tokens,
        );

        if pricing.is_fallback {
            chats_with_fallback_pricing += 1;
        } else {
            chats_with_known_model_pricing += 1;
        }

        chat_msg_counts_vec.push(meta.message_count);
        chat_cost_direct_vec.push(est.direct_usd);
        chat_cost_cached_vec.push(est.cached_usd);
        chat_cost_context_vec.push(est.context_usd);
        if meta.duration_secs > 0 {
            chat_durations_vec.push(meta.duration_secs);
            total_span_secs += meta.duration_secs;
            if meta.duration_secs > max_duration_secs {
                max_duration_secs = meta.duration_secs;
            }
            if meta.duration_secs >= 86_400 {
                multi_day_chats += 1;
            }
        }

        cost_total.input_tokens += est.input_tokens;
        cost_total.output_tokens += est.output_tokens;
        cost_total.thinking_tokens += est.thinking_tokens;
        cost_total.context_input_tokens += est.context_input_tokens;
        cost_total.direct_usd += est.direct_usd;
        cost_total.cached_usd += est.cached_usd;
        cost_total.context_usd += est.context_usd;

        let prov_entry = provider_cost_map.entry(meta.provider.clone()).or_default();
        prov_entry.input_tokens += est.input_tokens;
        prov_entry.output_tokens += est.output_tokens;
        prov_entry.context_input_tokens += est.context_input_tokens;
        prov_entry.direct_usd += est.direct_usd;
        prov_entry.cached_usd += est.cached_usd;
        prov_entry.context_usd += est.context_usd;

        let mod_entry = model_cost_map
            .entry((meta.model_key.clone(), meta.provider.clone()))
            .or_insert_with(|| (TokenCostEstimate::default(), pricing.tier, pricing.is_fallback));
        mod_entry.0.input_tokens += est.input_tokens;
        mod_entry.0.output_tokens += est.output_tokens;
        mod_entry.0.context_input_tokens += est.context_input_tokens;
        mod_entry.0.direct_usd += est.direct_usd;
        mod_entry.0.cached_usd += est.cached_usd;
        mod_entry.0.context_usd += est.context_usd;

        let acc_id_key = meta
            .account_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| {
                meta.account_label
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|l| format!("label:{l}"))
            })
            .unwrap_or_else(|| "__none__".to_string());
        let acc_display = meta
            .account_label
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| meta.account_id.as_deref().filter(|s| !s.is_empty()))
            .unwrap_or("Без аккаунта")
            .to_string();
        let acc_entry = account_map
            .entry((meta.provider.clone(), acc_id_key))
            .or_insert_with(|| AccountStat {
                provider: meta.provider.clone(),
                account_id: meta.account_id.clone().filter(|s| !s.is_empty()),
                account_label: acc_display,
                chats: 0,
                messages: 0,
                chars: 0,
                attachments: 0,
                widgets: 0,
                cost_direct_usd: 0.0,
                cost_cached_usd: 0.0,
                cost_context_usd: 0.0,
            });
        acc_entry.chats += 1;
        acc_entry.messages += meta.message_count;
        acc_entry.chars += chat_chars;
        acc_entry.attachments += meta.attachment_count;
        acc_entry.widgets += meta.widget_count;
        acc_entry.cost_direct_usd += est.direct_usd;
        acc_entry.cost_cached_usd += est.cached_usd;
        acc_entry.cost_context_usd += est.context_usd;

        let day = meta.updated_at.get(..10).unwrap_or("");
        if parse_day_number(day).is_some() {
            let d_entry = daily_cost_map
                .entry(day.to_string())
                .or_insert_with(|| DailyCostPoint {
                    date: day.to_string(),
                    chats: 0,
                    direct_usd: 0.0,
                    cached_usd: 0.0,
                    context_usd: 0.0,
                });
            d_entry.chats += 1;
            d_entry.direct_usd += est.direct_usd;
            d_entry.cached_usd += est.cached_usd;
            d_entry.context_usd += est.context_usd;
        }

        let month = meta.updated_at.get(..7).unwrap_or("");
        if month.len() == 7 {
            let m_entry = monthly_cost_map
                .entry(month.to_string())
                .or_insert_with(|| MonthlyCostPoint {
                    month: month.to_string(),
                    chats: 0,
                    direct_usd: 0.0,
                    cached_usd: 0.0,
                    context_usd: 0.0,
                });
            m_entry.chats += 1;
            m_entry.direct_usd += est.direct_usd;
            m_entry.cached_usd += est.cached_usd;
            m_entry.context_usd += est.context_usd;
        }

        let make_item = || TopChatItem {
            chat_id: meta.chat_id.clone(),
            title: meta.title.clone(),
            custom_title: meta.custom_title.clone(),
            provider: meta.provider.clone(),
            model: meta.model.clone(),
            updated_at: meta.updated_at.clone(),
            message_count: meta.message_count,
            total_chars: chat_chars,
            branch_messages: branch_msgs,
            attachment_count: meta.attachment_count,
            widget_count: meta.widget_count,
            input_tokens: est.input_tokens,
            output_tokens: est.output_tokens,
            context_input_tokens: est.context_input_tokens,
            cost_direct_usd: est.direct_usd,
            cost_cached_usd: est.cached_usd,
            cost_context_usd: est.context_usd,
            pricing_tier: pricing.tier.to_string(),
            pricing_is_fallback: pricing.is_fallback,
            duration_secs: meta.duration_secs,
        };

        if est.cached_usd > 0.0 || est.direct_usd > 0.0 || est.context_usd > 0.0 {
            top_chats_by_cost.push(make_item());
        }
        if meta.duration_secs > 0 {
            top_chats_by_duration.push(make_item());
        }

        chat_costs.insert(
            meta.chat_id.clone(),
            ComputedChatCost {
                estimate: est,
                pricing_tier: pricing.tier,
                pricing_is_fallback: pricing.is_fallback,
                duration_secs: meta.duration_secs,
            },
        );
    }

    let monthly_cost: Vec<MonthlyCostPoint> = monthly_cost_map.into_values().collect();
    let most_expensive_day = daily_cost_map.into_values().max_by(|a, b| {
        a.cached_usd
            .partial_cmp(&b.cached_usd)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    top_chats_by_cost.sort_by(|a, b| {
        b.cost_cached_usd
            .partial_cmp(&a.cost_cached_usd)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    top_chats_by_cost.truncate(15);

    top_chats_by_duration.sort_by(|a, b| {
        b.duration_secs
            .cmp(&a.duration_secs)
            .then_with(|| b.message_count.cmp(&a.message_count))
    });
    top_chats_by_duration.truncate(10);

    let mut accounts: Vec<AccountStat> = account_map.into_values().collect();
    accounts.sort_by(|a, b| b.chats.cmp(&a.chats).then_with(|| b.messages.cmp(&a.messages)));

    let median_chat_messages = compute_median_i64(&mut chat_msg_counts_vec);
    let median_chat_cost_direct_usd = compute_median_f64(&mut chat_cost_direct_vec);
    let median_chat_cost_cached_usd = compute_median_f64(&mut chat_cost_cached_vec);
    let median_chat_cost_context_usd = compute_median_f64(&mut chat_cost_context_vec);

    let duration_stats = DurationStats {
        avg_duration_secs: if chat_durations_vec.is_empty() {
            0.0
        } else {
            total_span_secs as f64 / chat_durations_vec.len() as f64
        },
        median_duration_secs: compute_median_i64(&mut chat_durations_vec),
        max_duration_secs,
        multi_day_chats,
        total_span_hours: total_span_secs as f64 / 3600.0,
    };

    let avg_user_chars = if user_msg_lens.is_empty() {
        0.0
    } else {
        user_msg_lens.iter().sum::<i64>() as f64 / user_msg_lens.len() as f64
    };
    let avg_assistant_chars = if assistant_msg_lens.is_empty() {
        0.0
    } else {
        assistant_msg_lens.iter().sum::<i64>() as f64 / assistant_msg_lens.len() as f64
    };
    let prompt_stats = PromptStats {
        avg_user_chars,
        median_user_chars: compute_median_i64(&mut user_msg_lens),
        avg_assistant_chars,
        median_assistant_chars: compute_median_i64(&mut assistant_msg_lens),
        response_expansion_ratio: if avg_user_chars > 0.0 {
            avg_assistant_chars / avg_user_chars
        } else {
            0.0
        },
        short_prompts,
        medium_prompts,
        long_prompts,
        huge_prompts,
    };

    let mut top_keywords: Vec<KeywordStat> = keyword_map
        .into_iter()
        .filter(|(_, (cnt, chats, _, _))| *cnt >= 2 && chats.len() >= 1)
        .map(|(word, (count, chats, rec, old))| {
            let trend = if old == 0 && rec >= 2 {
                "rising"
            } else if rec > 0 && old > 0 {
                let ratio = rec as f64 / old as f64;
                if ratio >= 0.75 {
                    "rising"
                } else if ratio <= 0.25 {
                    "fading"
                } else {
                    "steady"
                }
            } else if rec == 0 && old >= 3 {
                "fading"
            } else {
                "steady"
            };
            KeywordStat {
                word,
                count,
                chats: chats.len() as i64,
                trend: trend.to_string(),
            }
        })
        .collect();
    top_keywords.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| b.chats.cmp(&a.chats)));
    top_keywords.truncate(40);

    let avg_gap_secs = if gap_secs_vec.is_empty() {
        0.0
    } else {
        gap_secs_vec.iter().sum::<i64>() as f64 / gap_secs_vec.len() as f64
    };
    let median_gap_secs = compute_median_i64(&mut gap_secs_vec);
    let top_burst_weeks = {
        let mut week_map: HashMap<String, (i64, i64)> = HashMap::new();
        for d in &daily_activity {
            if let Some(dn) = parse_day_number(&d.date) {
                let (wy, wk) = iso_week_from_day_number(dn);
                let label = format!("{wy:04}-W{wk:02}");
                let entry = week_map.entry(label).or_insert((0, 0));
                entry.0 += d.messages;
                entry.1 += d.chats;
            }
        }
        let mut list: Vec<BurstWeekStat> = week_map
            .into_iter()
            .map(|(week, (messages, chats))| BurstWeekStat {
                week,
                messages,
                chats,
            })
            .collect();
        list.sort_by(|a, b| b.messages.cmp(&a.messages).then_with(|| b.chats.cmp(&a.chats)));
        list.truncate(5);
        list
    };
    let pace_stats = PaceStats {
        avg_gap_secs,
        median_gap_secs,
        blitz_gaps,
        normal_gaps,
        deep_gaps,
        top_burst_weeks,
    };

    let rhythm_summary = {
        let mut hour_totals = [0i64; 24];
        let mut night = 0i64;
        let mut morning = 0i64;
        let mut day_t = 0i64;
        let mut evening = 0i64;
        let mut weekday = 0i64;
        let mut weekend = 0i64;
        for cell in &hourly_weekday_matrix {
            let h = cell.hour as usize;
            if h < 24 {
                hour_totals[h] += cell.messages;
                match cell.hour {
                    0..=5 => night += cell.messages,
                    6..=11 => morning += cell.messages,
                    12..=17 => day_t += cell.messages,
                    _ => evening += cell.messages,
                }
            }
            if cell.weekday >= 5 {
                weekend += cell.messages;
            } else {
                weekday += cell.messages;
            }
        }
        let total_r = (night + morning + day_t + evening).max(0);
        let (peak_hour, peak_hour_messages) = hour_totals
            .iter()
            .enumerate()
            .max_by_key(|(_, v)| **v)
            .filter(|(_, v)| **v > 0)
            .map(|(h, v)| (Some(h as u8), *v))
            .unwrap_or((None, 0));
        RhythmSummary {
            peak_hour,
            peak_hour_messages,
            night_messages: night,
            morning_messages: morning,
            day_messages: day_t,
            evening_messages: evening,
            weekday_messages: weekday,
            weekend_messages: weekend,
            night_share_pct: if total_r > 0 {
                (night as f64 / total_r as f64) * 100.0
            } else {
                0.0
            },
            weekend_share_pct: if total_r > 0 {
                (weekend as f64 / total_r as f64) * 100.0
            } else {
                0.0
            },
        }
    };

    let mut exact_usage = ExactUsageStats::default();
    let mut heavy_context_chats: Vec<TopChatItem> = Vec::new();
    let mut density_candidates: Vec<(f64, TopChatItem)> = Vec::new();
    let mut on_this_day: Vec<TopChatItem> = Vec::new();
    let mut forgotten_candidates: Vec<(i64, TopChatItem)> = Vec::new();
    let mut reentry_chats: Vec<ReentryChatItem> = Vec::new();
    let mut scatter_candidates: Vec<ScatterPoint> = Vec::new();
    let mut model_battle_map: HashMap<(String, String), (i64, i64, i64, i64, i64, i64, i64, f64)> =
        HashMap::new();

    let today_days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs() / 86_400) as i64)
        .unwrap_or(max_archive_day);
    let (today_year, today_month, today_day) = civil_from_days(today_days);
    let today_doy = day_of_year(today_year, today_month, today_day);
    let forgotten_cutoff_day = max_archive_day - 120;

    for meta in &chat_metas {
        if let Some(acc) = chat_text_accums.get(&meta.chat_id) {
            if acc.exact_msgs > 0 {
                exact_usage.chats_with_exact_tokens += 1;
                exact_usage.messages_with_exact_tokens += acc.exact_msgs;
                exact_usage.input_tokens += acc.exact_in;
                exact_usage.output_tokens += acc.exact_out;
                exact_usage.cache_read_tokens += acc.exact_cache;
            }
            if acc.gaps_over_7d > 0 || acc.max_gap_secs >= 7 * 86_400 {
                reentry_chats.push(ReentryChatItem {
                    chat_id: meta.chat_id.clone(),
                    title: meta.title.clone(),
                    custom_title: meta.custom_title.clone(),
                    provider: meta.provider.clone(),
                    max_gap_days: acc.max_gap_secs as f64 / 86_400.0,
                    gaps_over_7d: acc.gaps_over_7d,
                    message_count: meta.message_count,
                });
            }
            let assistant_chars = acc.assistant_cyr + acc.assistant_oth;
            let thinking_chars = acc.thinking_cyr + acc.thinking_oth;
            let cc_cost = chat_costs
                .get(&meta.chat_id)
                .map(|c| c.estimate.cached_usd)
                .unwrap_or(0.0);
            let mb = model_battle_map
                .entry((meta.model_key.clone(), meta.provider.clone()))
                .or_insert((0, 0, 0, 0, 0, 0, 0, 0.0));
            mb.0 += 1; // chats
            mb.1 += assistant_chars;
            mb.2 += acc.assistant_msg_count;
            mb.3 += acc.code_chars;
            mb.4 += thinking_chars;
            mb.5 += acc.branch_msgs;
            mb.6 += acc.active_assistant_count;
            mb.7 += cc_cost;
        }
        if let Some(cc) = chat_costs.get(&meta.chat_id) {
            let acc_opt = chat_text_accums.get(&meta.chat_id);
            let user_chars = acc_opt.map(|a| a.input_cyr + a.input_oth).unwrap_or(0);
            let asst_chars = acc_opt.map(|a| a.assistant_cyr + a.assistant_oth).unwrap_or(0);
            let u_msgs = acc_opt.map(|a| a.user_msg_count.max(1)).unwrap_or(1);
            let a_msgs = acc_opt.map(|a| a.assistant_msg_count.max(1)).unwrap_or(1);
            let code_chars = acc_opt.map(|a| a.code_chars).unwrap_or(0);
            let latex_table = acc_opt.map(|a| a.latex_or_table_hits).unwrap_or(0);
            let code_density = if asst_chars > 0 {
                (code_chars as f64 / asst_chars as f64) * 1000.0
            } else {
                0.0
            };

            let item = TopChatItem {
                chat_id: meta.chat_id.clone(),
                title: meta.title.clone(),
                custom_title: meta.custom_title.clone(),
                provider: meta.provider.clone(),
                model: meta.model.clone(),
                updated_at: meta.updated_at.clone(),
                message_count: meta.message_count,
                total_chars: user_chars + asst_chars,
                branch_messages: acc_opt.map(|a| a.branch_msgs).unwrap_or(0),
                attachment_count: meta.attachment_count,
                widget_count: meta.widget_count,
                input_tokens: cc.estimate.input_tokens,
                output_tokens: cc.estimate.output_tokens,
                context_input_tokens: cc.estimate.context_input_tokens,
                cost_direct_usd: cc.estimate.direct_usd,
                cost_cached_usd: cc.estimate.cached_usd,
                cost_context_usd: cc.estimate.context_usd,
                pricing_tier: cc.pricing_tier.to_string(),
                pricing_is_fallback: cc.pricing_is_fallback,
                duration_secs: cc.duration_secs,
            };

            if cc.estimate.context_usd > 0.0
                && (cc.estimate.context_usd - cc.estimate.direct_usd) / cc.estimate.context_usd >= 0.55
            {
                heavy_context_chats.push(item.clone());
            }

            if meta.message_count >= 2 && (code_chars > 0 || latex_table > 0) {
                let d_score = code_density + (latex_table as f64 * 150.0);
                density_candidates.push((d_score, item.clone()));
            }

            if let Some(day_str) = meta.updated_at.get(..10)
                && let Some(dn) = parse_day_number(day_str)
            {
                let (cy, cm, cd) = civil_from_days(dn);
                if cy < today_year {
                    let same_md_diff = (day_of_year(cy, cm, cd) - today_doy).abs();
                    if same_md_diff <= 3 {
                        on_this_day.push(item.clone());
                    }
                }
                if dn <= forgotten_cutoff_day
                    && (meta.is_pinned || meta.message_count >= 12 || code_chars >= 400)
                {
                    let val_score = (if meta.is_pinned { 100 } else { 0 })
                        + meta.message_count
                        + (code_chars / 200);
                    forgotten_candidates.push((val_score, item.clone()));
                }
            }

            if meta.message_count > 0 {
                scatter_candidates.push(ScatterPoint {
                    chat_id: meta.chat_id.clone(),
                    title: meta.custom_title.clone().unwrap_or_else(|| meta.title.clone()),
                    provider: meta.provider.clone(),
                    message_count: meta.message_count,
                    cost_direct_usd: cc.estimate.direct_usd,
                    cost_cached_usd: cc.estimate.cached_usd,
                    cost_context_usd: cc.estimate.context_usd,
                    avg_user_chars: user_chars as f64 / u_msgs as f64,
                    avg_assistant_chars: asst_chars as f64 / a_msgs as f64,
                    code_density,
                });
            }
        }
    }

    heavy_context_chats.sort_by(|a, b| {
        let oa = a.cost_context_usd - a.cost_direct_usd;
        let ob = b.cost_context_usd - b.cost_direct_usd;
        ob.partial_cmp(&oa).unwrap_or(std::cmp::Ordering::Equal)
    });
    heavy_context_chats.truncate(10);

    density_candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let top_chats_by_density: Vec<TopChatItem> =
        density_candidates.into_iter().take(10).map(|(_, i)| i).collect();

    on_this_day.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    on_this_day.truncate(8);

    forgotten_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let forgotten_gems: Vec<TopChatItem> =
        forgotten_candidates.into_iter().take(8).map(|(_, i)| i).collect();

    reentry_chats.sort_by(|a, b| {
        b.max_gap_days
            .partial_cmp(&a.max_gap_days)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    reentry_chats.truncate(10);

    scatter_candidates.sort_by(|a, b| {
        b.cost_cached_usd
            .partial_cmp(&a.cost_cached_usd)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    scatter_candidates.truncate(220);

    let mut model_battle: Vec<ModelBattleStat> = model_battle_map
        .into_iter()
        .map(
            |((model, provider), (chats, a_chars, a_msgs, code_c, t_chars, br, act_a, cost_sum))| {
                ModelBattleStat {
                    model,
                    provider,
                    chats,
                    avg_reply_chars: if a_msgs > 0 {
                        a_chars as f64 / a_msgs as f64
                    } else {
                        0.0
                    },
                    code_density: if a_chars > 0 {
                        (code_c as f64 / a_chars as f64) * 1000.0
                    } else {
                        0.0
                    },
                    thinking_share_pct: if a_chars + t_chars > 0 {
                        (t_chars as f64 / (a_chars + t_chars) as f64) * 100.0
                    } else {
                        0.0
                    },
                    regen_ratio: if act_a > 0 {
                        br as f64 / act_a as f64
                    } else {
                        0.0
                    },
                    avg_cost_cached_usd: if chats > 0 {
                        cost_sum / chats as f64
                    } else {
                        0.0
                    },
                }
            },
        )
        .collect();
    model_battle.sort_by(|a, b| b.chats.cmp(&a.chats));
    model_battle.truncate(10);

    let what_if_costs = compute_what_if_costs(
        cost_total.input_tokens,
        cost_total.output_tokens,
        cost_total.thinking_tokens,
        cost_total.context_input_tokens,
    );
    let month_delta = compute_month_delta(&monthly_cost);

    // 6c. Projects, passports, and archive health (filtered chats)
    let (project_stats, passport_stats, archive_health) = {
        let mut proj_map: HashMap<String, ProjectStat> = HashMap::new();
        {
            let sql = format!(
                "SELECT p.id, p.name, p.kind, p.status, p.first_activity_at, p.last_activity_at,
                        cp.chat_id, c.message_count
                 FROM chat_projects cp
                 JOIN projects p ON p.id = cp.project_id
                 JOIN chats c ON c.chat_id = cp.chat_id
                 {where_sql}"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                ))
            })?;
            for row in rows {
                let (pid, name, kind, status, first_at, last_at, cid, msgs) = row?;
                let entry = proj_map.entry(pid.clone()).or_insert_with(|| ProjectStat {
                    project_id: pid,
                    name,
                    kind,
                    status,
                    chats: 0,
                    messages: 0,
                    chars: 0,
                    cost_direct_usd: 0.0,
                    cost_cached_usd: 0.0,
                    cost_context_usd: 0.0,
                    first_activity_at: first_at,
                    last_activity_at: last_at,
                });
                entry.chats += 1;
                entry.messages += msgs;
                if let Some(acc) = chat_text_accums.get(&cid) {
                    entry.chars +=
                        acc.input_cyr + acc.input_oth + acc.assistant_cyr + acc.assistant_oth;
                }
                if let Some(cc) = chat_costs.get(&cid) {
                    entry.cost_direct_usd += cc.estimate.direct_usd;
                    entry.cost_cached_usd += cc.estimate.cached_usd;
                    entry.cost_context_usd += cc.estimate.context_usd;
                }
            }
        }
        let mut p_stats: Vec<ProjectStat> = proj_map.into_values().collect();
        p_stats.sort_by(|a, b| {
            b.chats
                .cmp(&a.chats)
                .then_with(|| {
                    b.cost_cached_usd
                        .partial_cmp(&a.cost_cached_usd)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });

        let project_linked_chats: i64 = conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT c.chat_id)
                 FROM chats c
                 JOIN chat_projects cp ON cp.chat_id = c.chat_id
                 {where_sql}"
            ),
            params_from_iter(where_params.iter()),
            |r| r.get(0),
        )?;

        let mut total_passports = 0i64;
        let mut one_off_chats = 0i64;
        let mut chats_with_continuations = 0i64;
        let mut total_continuations = 0i64;
        let mut domain_counts: HashMap<String, i64> = HashMap::new();
        let mut artifact_counts: HashMap<String, i64> = HashMap::new();
        {
            let sql = format!(
                "SELECT cp.is_one_off, cp.domains_json, cp.artifacts_json, cp.continuations_json
                 FROM chat_passports cp
                 JOIN chats c ON c.chat_id = cp.chat_id
                 {where_sql}"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (is_one_off, domains_json, artifacts_json, cont_json) = row?;
                total_passports += 1;
                if is_one_off != 0 {
                    one_off_chats += 1;
                }
                if let Ok(arr) = serde_json::from_str::<Vec<String>>(&domains_json) {
                    for d in arr {
                        let key = d.trim().to_lowercase();
                        if !key.is_empty() {
                            *domain_counts.entry(key).or_insert(0) += 1;
                        }
                    }
                }
                if let Ok(arr) = serde_json::from_str::<Vec<String>>(&artifacts_json) {
                    for a in arr {
                        let key = a.trim().to_lowercase();
                        if !key.is_empty() {
                            *artifact_counts.entry(key).or_insert(0) += 1;
                        }
                    }
                }
                if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(&cont_json)
                    && !arr.is_empty()
                {
                    chats_with_continuations += 1;
                    total_continuations += arr.len() as i64;
                }
            }
        }
        let inbox_chats: i64 = {
            let inbox_cond = if where_sql.is_empty() {
                "WHERE NOT EXISTS (SELECT 1 FROM chat_projects cp WHERE cp.chat_id = c.chat_id)
                   AND NOT EXISTS (SELECT 1 FROM chat_passports pa WHERE pa.chat_id = c.chat_id AND pa.is_one_off != 0)"
                    .to_string()
            } else {
                format!(
                    "{where_sql}
                       AND NOT EXISTS (SELECT 1 FROM chat_projects cp WHERE cp.chat_id = c.chat_id)
                       AND NOT EXISTS (SELECT 1 FROM chat_passports pa WHERE pa.chat_id = c.chat_id AND pa.is_one_off != 0)"
                )
            };
            conn.query_row(
                &format!("SELECT COUNT(*) FROM chats c {inbox_cond}"),
                params_from_iter(where_params.iter()),
                |r| r.get(0),
            )?
        };

        let mut top_domains: Vec<LabelCountStat> = domain_counts
            .into_iter()
            .map(|(label, count)| LabelCountStat { label, count })
            .collect();
        top_domains.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
        top_domains.truncate(12);

        let mut top_artifacts: Vec<LabelCountStat> = artifact_counts
            .into_iter()
            .map(|(label, count)| LabelCountStat { label, count })
            .collect();
        top_artifacts.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
        top_artifacts.truncate(12);

        let (chats_with_embeddings, total_embedding_chunks): (i64, i64) = conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT e.chat_id), COUNT(e.chat_id)
                 FROM embedding_meta e
                 JOIN chats c ON c.chat_id = e.chat_id
                 {where_sql}"
            ),
            params_from_iter(where_params.iter()),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;

        let chats_with_ai_summaries: i64 = conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT s.chat_id)
                 FROM ai_chat_summaries s
                 JOIN chats c ON c.chat_id = s.chat_id
                 {where_sql}"
            ),
            params_from_iter(where_params.iter()),
            |r| r.get(0),
        )?;

        (
            p_stats,
            PassportOverviewStats {
                total_passports,
                one_off_chats,
                project_linked_chats,
                inbox_chats,
                chats_with_continuations,
                total_continuations,
                top_domains,
                top_artifacts,
            },
            ArchiveHealthStats {
                chats_with_embeddings,
                total_embedding_chunks,
                chats_with_passports: total_passports,
                chats_with_ai_summaries,
                chats_with_model,
                chats_with_timestamps,
            },
        )
    };

    // 7. Providers breakdown
    let providers = {
        let sql = format!(
            "SELECT c.provider,
                    COUNT(DISTINCT c.chat_id),
                    COALESCE(SUM(c.message_count), 0),
                    COALESCE((
                        SELECT SUM(LENGTH(m.content_md))
                        FROM messages m
                        JOIN chats c2 ON c2.chat_id = m.chat_id
                        WHERE c2.provider = c.provider
                    ), 0),
                    COALESCE(SUM(c.attachment_count), 0),
                    COALESCE(SUM(c.widget_count), 0)
             FROM chats c
             {where_sql}
             GROUP BY c.provider
             ORDER BY COUNT(DISTINCT c.chat_id) DESC"
        );
        // Compute exact filtered chars per provider via a separate message query
        let mut provider_chars: HashMap<String, i64> = HashMap::new();
        {
            let char_sql = format!(
                "SELECT c.provider, COALESCE(SUM(LENGTH(m.content_md)), 0)
                 FROM messages m
                 JOIN chats c ON c.chat_id = m.chat_id
                 {where_sql}
                 GROUP BY c.provider"
            );
            let mut cstmt = conn.prepare(&char_sql)?;
            let crows = cstmt.query_map(params_from_iter(where_params.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?;
            for r in crows {
                let (p, ch) = r?;
                provider_chars.insert(p, ch);
            }
        }

        let _ = sql;
        let p_sql = format!(
            "SELECT c.provider,
                    COUNT(*),
                    COALESCE(SUM(c.message_count), 0),
                    COALESCE(SUM(c.attachment_count), 0),
                    COALESCE(SUM(c.widget_count), 0)
             FROM chats c
             {where_sql}
             GROUP BY c.provider
             ORDER BY COUNT(*) DESC"
        );
        let mut stmt = conn.prepare(&p_sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            let provider: String = r.get(0)?;
            let chats: i64 = r.get(1)?;
            let messages: i64 = r.get(2)?;
            let attachments: i64 = r.get(3)?;
            let widgets: i64 = r.get(4)?;
            let p_cost = provider_cost_map.get(&provider).copied().unwrap_or_default();
            Ok(ProviderStat {
                chars: *provider_chars.get(&provider).unwrap_or(&0),
                provider,
                chats,
                messages,
                attachments,
                widgets,
                input_tokens: p_cost.input_tokens,
                output_tokens: p_cost.output_tokens,
                context_input_tokens: p_cost.context_input_tokens,
                cost_direct_usd: p_cost.direct_usd,
                cost_cached_usd: p_cost.cached_usd,
                cost_context_usd: p_cost.context_usd,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out
    };

    // 8. Models breakdown
    let models = {
        let mut model_msg_stats: HashMap<(String, String), (i64, i64, i64, i64)> = HashMap::new();
        {
            let m_sql = format!(
                "SELECT COALESCE(NULLIF(TRIM(c.model), ''), 'unknown') AS model_name,
                        c.provider,
                        COALESCE(SUM(LENGTH(m.content_md)), 0),
                        COALESCE(SUM(CASE WHEN LENGTH(m.thinking) > 0 THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(LENGTH(m.thinking)), 0),
                        COALESCE(SUM(CASE WHEN m.role = 'assistant' THEN LENGTH(m.content_md) ELSE 0 END), 0)
                 FROM messages m
                 JOIN chats c ON c.chat_id = m.chat_id
                 {where_sql}
                 GROUP BY model_name, c.provider"
            );
            let mut mstmt = conn.prepare(&m_sql)?;
            let mrows = mstmt.query_map(params_from_iter(where_params.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?;
            for r in mrows {
                let (model, provider, chars, t_msgs, t_chars, a_chars) = r?;
                model_msg_stats.insert((model, provider), (chars, t_msgs, t_chars, a_chars));
            }
        }

        let sql = format!(
            "SELECT COALESCE(NULLIF(TRIM(c.model), ''), 'unknown') AS model_name,
                    c.provider,
                    COUNT(*),
                    COALESCE(SUM(c.message_count), 0)
             FROM chats c
             {where_sql}
             GROUP BY model_name, c.provider
             ORDER BY COUNT(*) DESC, SUM(c.message_count) DESC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            let model: String = r.get(0)?;
            let provider: String = r.get(1)?;
            let chats: i64 = r.get(2)?;
            let messages: i64 = r.get(3)?;
            let (chars, thinking_messages, thinking_chars, assistant_chars) = model_msg_stats
                .get(&(model.clone(), provider.clone()))
                .copied()
                .unwrap_or((0, 0, 0, 0));
            let (m_cost, m_tier, m_fallback) = model_cost_map
                .get(&(model.clone(), provider.clone()))
                .copied()
                .unwrap_or_else(|| {
                    let p = resolve_model_pricing(&model, &provider);
                    (TokenCostEstimate::default(), p.tier, p.is_fallback)
                });
            let thinking_share_pct = if assistant_chars + thinking_chars > 0 {
                (thinking_chars as f64 / (assistant_chars + thinking_chars) as f64) * 100.0
            } else {
                0.0
            };
            Ok(ModelStat {
                model,
                provider,
                chats,
                messages,
                chars,
                thinking_messages,
                thinking_chars,
                assistant_chars,
                input_tokens: m_cost.input_tokens,
                output_tokens: m_cost.output_tokens,
                context_input_tokens: m_cost.context_input_tokens,
                cost_direct_usd: m_cost.direct_usd,
                cost_cached_usd: m_cost.cached_usd,
                cost_context_usd: m_cost.context_usd,
                pricing_tier: m_tier.to_string(),
                pricing_is_fallback: m_fallback,
                thinking_share_pct,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out
    };

    // 9. Chat length distribution buckets
    let length_buckets = {
        let sql = format!(
            "SELECT
                COALESCE(SUM(CASE WHEN c.message_count BETWEEN 0 AND 2 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN c.message_count BETWEEN 3 AND 5 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN c.message_count BETWEEN 6 AND 10 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN c.message_count BETWEEN 11 AND 20 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN c.message_count BETWEEN 21 AND 50 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN c.message_count > 50 THEN 1 ELSE 0 END), 0)
             FROM chats c
             {where_sql}"
        );
        let counts: (i64, i64, i64, i64, i64, i64) =
            conn.query_row(&sql, params_from_iter(where_params.iter()), |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })?;
        vec![
            LengthBucket {
                label: "1–2".to_string(),
                min_msgs: 0,
                max_msgs: Some(2),
                chats: counts.0,
            },
            LengthBucket {
                label: "3–5".to_string(),
                min_msgs: 3,
                max_msgs: Some(5),
                chats: counts.1,
            },
            LengthBucket {
                label: "6–10".to_string(),
                min_msgs: 6,
                max_msgs: Some(10),
                chats: counts.2,
            },
            LengthBucket {
                label: "11–20".to_string(),
                min_msgs: 11,
                max_msgs: Some(20),
                chats: counts.3,
            },
            LengthBucket {
                label: "21–50".to_string(),
                min_msgs: 21,
                max_msgs: Some(50),
                chats: counts.4,
            },
            LengthBucket {
                label: "50+".to_string(),
                min_msgs: 51,
                max_msgs: None,
                chats: counts.5,
            },
        ]
    };

    // 10. Top chats (messages, chars, branches, media)
    let top_chats_base = |order_expr: &str, filter_expr: &str| -> Result<Vec<TopChatItem>, IndexError> {
        let combined_where = match (where_sql.is_empty(), filter_expr.is_empty()) {
            (true, true) => String::new(),
            (false, true) => where_sql.clone(),
            (true, false) => format!("WHERE {filter_expr}"),
            (false, false) => format!("{where_sql} AND {filter_expr}"),
        };
        let sql = format!(
            "SELECT c.chat_id,
                    c.title,
                    c.custom_title,
                    c.provider,
                    c.model,
                    c.updated_at,
                    c.message_count,
                    COALESCE(SUM(LENGTH(m.content_md)), 0) AS total_chars,
                    COALESCE(SUM(CASE WHEN m.is_active_branch = 0 THEN 1 ELSE 0 END), 0) AS branch_msgs,
                    c.attachment_count,
                    c.widget_count
             FROM chats c
             LEFT JOIN messages m ON m.chat_id = c.chat_id
             {combined_where}
             GROUP BY c.chat_id
             ORDER BY {order_expr} DESC, c.updated_at DESC
             LIMIT 10"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            let chat_id: String = r.get(0)?;
            let cc = chat_costs.get(&chat_id);
            Ok(TopChatItem {
                chat_id,
                title: r.get(1)?,
                custom_title: r.get(2)?,
                provider: r.get(3)?,
                model: r.get(4)?,
                updated_at: r.get(5)?,
                message_count: r.get(6)?,
                total_chars: r.get(7)?,
                branch_messages: r.get(8)?,
                attachment_count: r.get(9)?,
                widget_count: r.get(10)?,
                input_tokens: cc.map(|c| c.estimate.input_tokens).unwrap_or(0),
                output_tokens: cc.map(|c| c.estimate.output_tokens).unwrap_or(0),
                context_input_tokens: cc.map(|c| c.estimate.context_input_tokens).unwrap_or(0),
                cost_direct_usd: cc.map(|c| c.estimate.direct_usd).unwrap_or(0.0),
                cost_cached_usd: cc.map(|c| c.estimate.cached_usd).unwrap_or(0.0),
                cost_context_usd: cc.map(|c| c.estimate.context_usd).unwrap_or(0.0),
                pricing_tier: cc.map(|c| c.pricing_tier.to_string()).unwrap_or_default(),
                pricing_is_fallback: cc.map(|c| c.pricing_is_fallback).unwrap_or(true),
                duration_secs: cc.map(|c| c.duration_secs).unwrap_or(0),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    };

    let top_chats_by_messages = top_chats_base("c.message_count", "")?;
    let top_chats_by_chars = top_chats_base("total_chars", "")?;
    let top_chats_by_branches = top_chats_base("branch_msgs", "c.chat_id IN (SELECT DISTINCT chat_id FROM messages WHERE is_active_branch = 0)")?;
    let top_chats_by_media = top_chats_base("(c.attachment_count + c.widget_count)", "(c.attachment_count + c.widget_count) > 0")?;

    // 11. Top tags
    let top_tags = {
        let sql = format!(
            "SELECT ct.tag,
                    COUNT(DISTINCT c.chat_id) AS chat_cnt,
                    COALESCE(SUM(c.message_count), 0) AS msg_cnt
             FROM chat_tags ct
             JOIN chats c ON c.chat_id = ct.chat_id
             {where_sql}
             GROUP BY ct.tag
             ORDER BY chat_cnt DESC, msg_cnt DESC, ct.tag ASC
             LIMIT 25"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
            let tag: String = r.get(0)?;
            let chats: i64 = r.get(1)?;
            let total_messages: i64 = r.get(2)?;
            let avg_messages = if chats > 0 {
                (total_messages as f64) / (chats as f64)
            } else {
                0.0
            };
            Ok(TagStat {
                tag,
                chats,
                total_messages,
                avg_messages,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out
    };

    // 12. Graph stats & extended graph insights (for chats matching filter)
    let (graph_stats, graph_insights) = {
        let mut chat_providers_map: HashMap<String, String> = HashMap::with_capacity(chat_metas.len());
        let mut chat_titles_map: HashMap<String, (String, Option<String>)> =
            HashMap::with_capacity(chat_metas.len());
        for m in &chat_metas {
            chat_providers_map.insert(m.chat_id.clone(), m.provider.clone());
            chat_titles_map.insert(m.chat_id.clone(), (m.title.clone(), m.custom_title.clone()));
        }

        let mut chat_projects_map: HashMap<String, HashSet<String>> = HashMap::new();
        {
            let sql = format!(
                "SELECT cp.chat_id, cp.project_id
                 FROM chat_projects cp
                 JOIN chats c ON c.chat_id = cp.chat_id
                 {where_sql}"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (cid, pid) = row?;
                chat_projects_map.entry(cid).or_default().insert(pid);
            }
        }

        let mut total_edges = 0i64;
        let mut semantic_edges = 0i64;
        let mut manual_edges = 0i64;
        let mut tag_edges = 0i64;
        let mut degrees: HashMap<String, (i64, i64, i64, i64)> = HashMap::new();
        let mut filtered_edges: Vec<(String, String, String)> = Vec::new();

        {
            let mut stmt = conn.prepare(
                "SELECT source_chat_id, target_chat_id, edge_type FROM graph_edges",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (src, dst, etype) = row?;
                if !chat_providers_map.contains_key(&src) || !chat_providers_map.contains_key(&dst) {
                    continue;
                }
                total_edges += 1;
                match etype.as_str() {
                    "semantic" => semantic_edges += 1,
                    "manual" => manual_edges += 1,
                    "tag" => tag_edges += 1,
                    _ => {}
                }
                for node_id in [&src, &dst] {
                    let entry = degrees.entry(node_id.clone()).or_insert((0, 0, 0, 0));
                    entry.0 += 1;
                    match etype.as_str() {
                        "semantic" => entry.1 += 1,
                        "manual" => entry.2 += 1,
                        "tag" => entry.3 += 1,
                        _ => {}
                    }
                }
                filtered_edges.push((src, dst, etype));
            }
        }

        let insights = compute_graph_insights(
            &filtered_edges,
            &chat_providers_map,
            &chat_projects_map,
            &chat_titles_map,
            &degrees,
        );

        let connected_chats = degrees.len() as i64;
        let isolated_chats = (total_chats - connected_chats).max(0);

        let mut hub_ids: Vec<(String, (i64, i64, i64, i64))> = degrees.into_iter().collect();
        hub_ids.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
        hub_ids.truncate(10);

        let mut top_hubs = Vec::with_capacity(hub_ids.len());
        for (chat_id, (deg, sem_d, man_d, tag_d)) in hub_ids {
            if let (Some((title, custom_title)), Some(provider)) =
                (chat_titles_map.get(&chat_id), chat_providers_map.get(&chat_id))
            {
                top_hubs.push(GraphHubItem {
                    chat_id,
                    title: title.clone(),
                    custom_title: custom_title.clone(),
                    provider: provider.clone(),
                    degree: deg,
                    semantic_degree: sem_d,
                    manual_degree: man_d,
                    tag_degree: tag_d,
                });
            }
        }

        (
            GraphOverviewStats {
                total_edges,
                semantic_edges,
                manual_edges,
                tag_edges,
                connected_chats,
                isolated_chats,
                top_hubs,
            },
            insights,
        )
    };

    let wrapped = compute_wrapped_summary(
        total_chars,
        rhythm_summary.night_share_pct,
        rhythm_summary.peak_hour,
        if total_chats > 0 {
            chats_with_code as f64 / total_chats as f64
        } else {
            0.0
        },
        top_code_languages.len(),
        if total_chats > 0 {
            total_messages as f64 / total_chats as f64
        } else {
            0.0
        },
        if total_chats > 0 {
            (graph_stats.total_edges as f64 * 2.0) / total_chats as f64
        } else {
            0.0
        },
        project_stats.first().map(|p| p.name.clone()),
        top_code_languages.first().map(|l| l.language.clone()),
        providers.first().map(|p| p.provider.clone()),
        models
            .iter()
            .find(|m| m.model != "unknown")
            .map(|m| m.model.clone()),
    );

    let naive_estimated_tokens = total_chars / 4;
    let estimated_tokens = cost_total.input_tokens + cost_total.output_tokens;
    let total_all_chars = (total_cyrillic_chars + total_other_chars).max(0);
    let cyrillic_share_pct = if total_all_chars > 0 {
        (total_cyrillic_chars as f64 / total_all_chars as f64) * 100.0
    } else {
        0.0
    };
    let regeneration_ratio = if active_assistant_msgs > 0 {
        non_active_branch_messages as f64 / active_assistant_msgs as f64
    } else {
        0.0
    };
    let chat_denom = total_chats.max(1) as f64;
    let avg_cost_per_chat_direct_usd = if total_chats > 0 {
        cost_total.direct_usd / chat_denom
    } else {
        0.0
    };
    let avg_cost_per_chat_cached_usd = if total_chats > 0 {
        cost_total.cached_usd / chat_denom
    } else {
        0.0
    };
    let avg_cost_per_chat_context_usd = if total_chats > 0 {
        cost_total.context_usd / chat_denom
    } else {
        0.0
    };

    Ok(ArchiveStats {
        overview: OverviewStats {
            total_chats,
            total_messages,
            user_messages,
            assistant_messages,
            total_chars,
            user_chars,
            assistant_chars,
            total_thinking_chars,
            thinking_messages,
            estimated_tokens,
            naive_estimated_tokens,
            cyrillic_share_pct,
            regeneration_ratio,
            median_chat_messages,
            median_chat_cost_direct_usd,
            median_chat_cost_cached_usd,
            median_chat_cost_context_usd,
            most_expensive_day,
            input_tokens: cost_total.input_tokens,
            output_tokens: cost_total.output_tokens,
            thinking_tokens: cost_total.thinking_tokens,
            context_input_tokens: cost_total.context_input_tokens,
            estimated_cost_direct_usd: cost_total.direct_usd,
            estimated_cost_cached_usd: cost_total.cached_usd,
            estimated_cost_context_usd: cost_total.context_usd,
            avg_cost_per_chat_direct_usd,
            avg_cost_per_chat_cached_usd,
            avg_cost_per_chat_context_usd,
            chats_with_known_model_pricing,
            chats_with_fallback_pricing,
            total_attachments,
            total_widgets,
            branched_chats,
            non_active_branch_messages,
            pinned_chats,
            annotated_chats,
            chats_with_notes,
            chats_with_custom_title,
            chats_with_tags,
            chats_with_code,
            current_streak_days,
            longest_streak_days,
            active_days_count,
            most_productive_day,
        },
        daily_activity,
        monthly_by_provider,
        monthly_by_model,
        monthly_cost,
        hourly_weekday_matrix,
        providers,
        models,
        length_buckets,
        top_chats_by_messages,
        top_chats_by_chars,
        top_chats_by_cost,
        top_chats_by_duration,
        top_chats_by_branches,
        top_chats_by_media,
        top_code_languages,
        accounts,
        project_stats,
        passport_stats,
        prompt_stats,
        duration_stats,
        archive_health,
        style_markers,
        rhythm_summary,
        pace_stats,
        top_keywords,
        what_if_costs,
        model_battle,
        heavy_context_chats,
        top_chats_by_density,
        on_this_day,
        forgotten_gems,
        reentry_chats,
        scatter_points: scatter_candidates,
        graph_insights,
        month_delta,
        exact_usage,
        wrapped,
        top_tags,
        graph_stats,
        available_providers,
        available_accounts,
        available_tags,
    })
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use chrono::DateTime;
    use connectome_core::{
        ArchiveStore, ChatAnnotation, ChatDocument, MessageNode, Provider, Role,
    };

    #[test]
    fn computes_archive_stats_and_filters() {
        let tmp = std::env::temp_dir().join(format!(
            "connectome_stats_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ArchiveStore::new(&tmp);
        store.ensure_layout().unwrap();
        let db = IndexDb::open_in_memory().unwrap();

        let ts1 = DateTime::parse_from_rfc3339("2026-12-10T10:00:00Z")
            .unwrap()
            .into();
        let ts2 = DateTime::parse_from_rfc3339("2026-12-10T10:01:00Z")
            .unwrap()
            .into();
        let ts3 = DateTime::parse_from_rfc3339("2026-12-10T10:02:00Z")
            .unwrap()
            .into();
        let ts_ann = DateTime::parse_from_rfc3339("2026-12-10T10:05:00Z")
            .unwrap()
            .into();

        let mut nodes1 = BTreeMap::new();
        nodes1.insert(
            "n1".to_string(),
            MessageNode {
                id: "n1".to_string(),
                parent_id: None,
                children_ids: vec!["n2".to_string(), "n3".to_string()],
                role: Role::User,
                timestamp: Some(ts1),
                thinking: None,
                content_md: "Hello ```rust\nfn main() {}\n```".to_string(),
                attachments: vec![],
                widgets: vec![],
                metadata: serde_json::Value::Null,
            },
        );
        nodes1.insert(
            "n2".to_string(),
            MessageNode {
                id: "n2".to_string(),
                parent_id: Some("n1".to_string()),
                children_ids: vec![],
                role: Role::Assistant,
                timestamp: Some(ts2),
                thinking: Some("Reasoning step".to_string()),
                content_md: "Hi there!".to_string(),
                attachments: vec![],
                widgets: vec![],
                metadata: serde_json::Value::Null,
            },
        );
        nodes1.insert(
            "n3".to_string(),
            MessageNode {
                id: "n3".to_string(),
                parent_id: Some("n1".to_string()),
                children_ids: vec![],
                role: Role::Assistant,
                timestamp: Some(ts3),
                thinking: None,
                content_md: "Alt branch".to_string(),
                attachments: vec![],
                widgets: vec![],
                metadata: serde_json::Value::Null,
            },
        );

        let mut doc1 = ChatDocument {
            schema_version: 1,
            id: "c1".to_string(),
            external_id: "ext1".to_string(),
            provider: Provider::Gemini,
            title: "Rust chat".to_string(),
            model: Some("gemini-2.5-pro".to_string()),
            created_at: ts1,
            updated_at: ts3,
            source_url: None,
            content_hash: String::new(),
            root_ids: vec!["n1".to_string()],
            active_leaf_id: Some("n2".to_string()),
            nodes: nodes1,
            metadata: serde_json::Value::Null,
            unknown_blocks: vec![],
        };
        doc1.content_hash = doc1.compute_content_hash().unwrap();
        store.write_chat(&doc1).unwrap();

        let ann1 = ChatAnnotation {
            schema_version: 1,
            chat_id: "c1".to_string(),
            custom_title: Some("My Rust".to_string()),
            tags: vec!["rust".to_string()],
            pinned: true,
            remote_pinned: false,
            pinned_node_ids: vec![],
            notes_md: "Notes".to_string(),
            manual_links: vec![],
            updated_at: ts_ann,
        };
        store.write_annotation(&ann1).unwrap();

        crate::sync_from_archive(&db, &store).unwrap();

        let stats = get_archive_stats(&db, &StatsQuery::default()).unwrap();
        assert_eq!(stats.overview.total_chats, 1);
        assert_eq!(stats.overview.total_messages, 3);
        assert_eq!(stats.overview.user_messages, 1);
        assert_eq!(stats.overview.assistant_messages, 2);
        assert_eq!(stats.overview.thinking_messages, 1);
        assert_eq!(stats.overview.non_active_branch_messages, 1);
        assert_eq!(stats.overview.branched_chats, 1);
        assert_eq!(stats.overview.chats_with_code, 1);
        assert_eq!(stats.overview.pinned_chats, 1);
        assert_eq!(stats.overview.chats_with_tags, 1);
        assert_eq!(stats.top_tags.len(), 1);
        assert_eq!(stats.top_tags[0].tag, "rust");
        assert_eq!(stats.providers[0].provider, "gemini");
        assert_eq!(stats.overview.chats_with_known_model_pricing, 1);
        assert_eq!(stats.overview.chats_with_fallback_pricing, 0);
        assert!(stats.overview.estimated_cost_direct_usd > 0.0);
        assert!(stats.overview.estimated_cost_cached_usd >= stats.overview.estimated_cost_direct_usd);
        assert!(stats.overview.estimated_cost_context_usd >= stats.overview.estimated_cost_cached_usd);
        assert_eq!(stats.monthly_cost.len(), 1);
        assert_eq!(stats.monthly_cost[0].month, "2026-12");
        assert_eq!(stats.top_chats_by_cost.len(), 1);
        assert_eq!(stats.top_chats_by_cost[0].pricing_tier, "gemini-2.5-pro");
        assert!(!stats.top_chats_by_cost[0].pricing_is_fallback);
        assert_eq!(stats.top_code_languages.len(), 1);
        assert_eq!(stats.top_code_languages[0].language, "rust");
        assert_eq!(stats.top_code_languages[0].blocks, 1);
        assert!(stats.overview.regeneration_ratio > 0.0);
        assert!(stats.overview.most_expensive_day.is_some());
        assert_eq!(stats.duration_stats.max_duration_secs, 120);
        assert_eq!(stats.passport_stats.inbox_chats, 1);
        assert_eq!(stats.archive_health.chats_with_model, 1);
        assert_eq!(stats.archive_health.chats_with_timestamps, 1);
        assert!(!stats.what_if_costs.is_empty());
        assert_eq!(stats.model_battle.len(), 1);
        assert_eq!(stats.scatter_points.len(), 1);
        assert!(!stats.wrapped.archetype_title.is_empty());
        assert_eq!(stats.exact_usage.chats_with_exact_tokens, 0);

        // Verify exact metadata tokens are persisted into SQLite and picked up by exact_usage.
        let mut nodes2 = BTreeMap::new();
        nodes2.insert(
            "m1".to_string(),
            MessageNode {
                id: "m1".to_string(),
                parent_id: None,
                children_ids: vec![],
                role: Role::Assistant,
                timestamp: Some(ts2),
                thinking: None,
                content_md: "Done".to_string(),
                attachments: vec![],
                widgets: vec![],
                metadata: serde_json::json!({
                    "input_tokens": 1200,
                    "output_tokens": 350,
                    "cache_read_tokens": 800
                }),
            },
        );
        let mut doc2 = ChatDocument {
            schema_version: 1,
            id: "c2".to_string(),
            external_id: "ext2".to_string(),
            provider: Provider::Antigravity,
            title: "Agent run".to_string(),
            model: Some("gemini-3.1-pro".to_string()),
            created_at: ts1,
            updated_at: ts2,
            source_url: None,
            content_hash: String::new(),
            root_ids: vec!["m1".to_string()],
            active_leaf_id: Some("m1".to_string()),
            nodes: nodes2,
            metadata: serde_json::Value::Null,
            unknown_blocks: vec![],
        };
        doc2.content_hash = doc2.compute_content_hash().unwrap();
        store.write_chat(&doc2).unwrap();
        crate::sync_from_archive(&db, &store).unwrap();
        let stats2 = get_archive_stats(&db, &StatsQuery::default()).unwrap();
        assert_eq!(stats2.exact_usage.chats_with_exact_tokens, 1);
        assert_eq!(stats2.exact_usage.messages_with_exact_tokens, 1);
        assert_eq!(stats2.exact_usage.input_tokens, 1200);
        assert_eq!(stats2.exact_usage.output_tokens, 350);
        assert_eq!(stats2.exact_usage.cache_read_tokens, 800);

        let filtered = get_archive_stats(
            &db,
            &StatsQuery {
                provider: Some("claude".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(filtered.overview.total_chats, 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
