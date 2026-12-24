use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::params_from_iter;
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderStat {
    pub provider: String,
    pub chats: i64,
    pub messages: i64,
    pub chars: i64,
    pub attachments: i64,
    pub widgets: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelStat {
    pub model: String,
    pub provider: String,
    pub chats: i64,
    pub messages: i64,
    pub chars: i64,
    pub thinking_messages: i64,
    pub thinking_chars: i64,
    pub assistant_chars: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LengthBucket {
    pub label: String,
    pub min_msgs: i64,
    pub max_msgs: Option<i64>,
    pub chats: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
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
    pub hourly_weekday_matrix: Vec<HourWeekdayCell>,
    pub providers: Vec<ProviderStat>,
    pub models: Vec<ModelStat>,
    pub length_buckets: Vec<LengthBucket>,
    pub top_chats_by_messages: Vec<TopChatItem>,
    pub top_chats_by_chars: Vec<TopChatItem>,
    pub top_chats_by_branches: Vec<TopChatItem>,
    pub top_chats_by_media: Vec<TopChatItem>,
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
            Ok(ProviderStat {
                chars: *provider_chars.get(&provider).unwrap_or(&0),
                provider,
                chats,
                messages,
                attachments,
                widgets,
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
            Ok(ModelStat {
                model,
                provider,
                chats,
                messages,
                chars,
                thinking_messages,
                thinking_chars,
                assistant_chars,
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
            Ok(TopChatItem {
                chat_id: r.get(0)?,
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

    // 12. Graph stats (for chats matching filter)
    let graph_stats = {
        let filtered_ids: HashSet<String> = {
            let sql = format!("SELECT c.chat_id FROM chats c {where_sql}");
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(where_params.iter()), |r| {
                r.get::<_, String>(0)
            })?;
            let mut set = HashSet::new();
            for row in rows {
                set.insert(row?);
            }
            set
        };

        let mut total_edges = 0i64;
        let mut semantic_edges = 0i64;
        let mut manual_edges = 0i64;
        let mut tag_edges = 0i64;
        let mut degrees: HashMap<String, (i64, i64, i64, i64)> = HashMap::new();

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
                if !filtered_ids.contains(&src) || !filtered_ids.contains(&dst) {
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
            }
        }

        let connected_chats = degrees.len() as i64;
        let isolated_chats = (total_chats - connected_chats).max(0);

        let mut hub_ids: Vec<(String, (i64, i64, i64, i64))> = degrees.into_iter().collect();
        hub_ids.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
        hub_ids.truncate(10);

        let mut top_hubs = Vec::with_capacity(hub_ids.len());
        for (chat_id, (deg, sem_d, man_d, tag_d)) in hub_ids {
            if let Ok((title, custom_title, provider)) = conn.query_row(
                "SELECT title, custom_title, provider FROM chats WHERE chat_id = ?1",
                [&chat_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            ) {
                top_hubs.push(GraphHubItem {
                    chat_id,
                    title,
                    custom_title,
                    provider,
                    degree: deg,
                    semantic_degree: sem_d,
                    manual_degree: man_d,
                    tag_degree: tag_d,
                });
            }
        }

        GraphOverviewStats {
            total_edges,
            semantic_edges,
            manual_edges,
            tag_edges,
            connected_chats,
            isolated_chats,
            top_hubs,
        }
    };

    let estimated_tokens = total_chars / 4;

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
        hourly_weekday_matrix,
        providers,
        models,
        length_buckets,
        top_chats_by_messages,
        top_chats_by_chars,
        top_chats_by_branches,
        top_chats_by_media,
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
