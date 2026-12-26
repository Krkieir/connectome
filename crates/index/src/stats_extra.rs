//! Extended analytics structs and pure helpers for `stats.rs`.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::stats::{GraphHubItem, MonthlyCostPoint};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StyleMarkerStats {
    pub total_user_messages: i64,
    pub polite_messages: i64,
    pub error_fix_messages: i64,
    pub why_messages: i64,
    pub brevity_messages: i64,
    pub shout_caps_messages: i64,
    pub user_code_messages: i64,
    pub latex_messages: i64,
    pub table_messages: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct RhythmSummary {
    pub peak_hour: Option<u8>,
    pub peak_hour_messages: i64,
    pub night_messages: i64,   // 00..05
    pub morning_messages: i64, // 06..11
    pub day_messages: i64,     // 12..17
    pub evening_messages: i64, // 18..23
    pub weekday_messages: i64,
    pub weekend_messages: i64,
    pub night_share_pct: f64,
    pub weekend_share_pct: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct BurstWeekStat {
    pub week: String,
    pub messages: i64,
    pub chats: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PaceStats {
    pub avg_gap_secs: f64,
    pub median_gap_secs: f64,
    pub blitz_gaps: i64,  // < 60s
    pub normal_gaps: i64, // 60s..15m
    pub deep_gaps: i64,   // > 15m
    pub top_burst_weeks: Vec<BurstWeekStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeywordStat {
    pub word: String,
    pub count: i64,
    pub chats: i64,
    /// `"rising"`, `"steady"`, or `"fading"`
    pub trend: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReentryChatItem {
    pub chat_id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub provider: String,
    pub max_gap_days: f64,
    pub gaps_over_7d: i64,
    pub message_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScatterPoint {
    pub chat_id: String,
    pub title: String,
    pub provider: String,
    pub message_count: i64,
    pub cost_direct_usd: f64,
    pub cost_cached_usd: f64,
    pub cost_context_usd: f64,
    pub avg_user_chars: f64,
    pub avg_assistant_chars: f64,
    /// Code chars per 1000 assistant chars
    pub code_density: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderPairStat {
    pub provider_a: String,
    pub provider_b: String,
    pub edges: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GraphInsights {
    pub connected_components: i64,
    pub largest_component_size: i64,
    pub isolated_clusters: i64,
    pub cross_provider_edges: i64,
    pub provider_pairs: Vec<ProviderPairStat>,
    pub top_bridge_chats: Vec<GraphHubItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelBattleStat {
    pub model: String,
    pub provider: String,
    pub chats: i64,
    pub avg_reply_chars: f64,
    /// Code chars per 1000 assistant chars
    pub code_density: f64,
    pub thinking_share_pct: f64,
    pub regen_ratio: f64,
    pub avg_cost_cached_usd: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MonthDeltaStats {
    pub current_month: String,
    pub previous_month: String,
    pub chats_cur: i64,
    pub chats_prev: i64,
    pub cost_cur_cached_usd: f64,
    pub cost_prev_cached_usd: f64,
    pub avg_cost_cur_usd: f64,
    pub avg_cost_prev_usd: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExactUsageStats {
    pub chats_with_exact_tokens: i64,
    pub messages_with_exact_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct WrappedSummary {
    pub archetype_id: String,
    pub archetype_title: String,
    pub archetype_desc: String,
    pub book_pages: i64,
    pub war_and_peace_x: f64,
    pub top_project_name: Option<String>,
    pub top_language: Option<String>,
    pub peak_hour: Option<u8>,
    pub night_share_pct: f64,
    pub favorite_provider: Option<String>,
    pub favorite_model: Option<String>,
}

pub fn compute_month_delta(monthly_cost: &[MonthlyCostPoint]) -> Option<MonthDeltaStats> {
    if monthly_cost.len() < 2 {
        return None;
    }
    let cur = &monthly_cost[monthly_cost.len() - 1];
    let prev = &monthly_cost[monthly_cost.len() - 2];
    Some(MonthDeltaStats {
        current_month: cur.month.clone(),
        previous_month: prev.month.clone(),
        chats_cur: cur.chats,
        chats_prev: prev.chats,
        cost_cur_cached_usd: cur.cached_usd,
        cost_prev_cached_usd: prev.cached_usd,
        avg_cost_cur_usd: if cur.chats > 0 {
            cur.cached_usd / cur.chats as f64
        } else {
            0.0
        },
        avg_cost_prev_usd: if prev.chats > 0 {
            prev.cached_usd / prev.chats as f64
        } else {
            0.0
        },
    })
}

pub fn compute_graph_insights(
    edges: &[(String, String, String)],
    chat_providers: &HashMap<String, String>,
    chat_projects: &HashMap<String, HashSet<String>>,
    chat_titles: &HashMap<String, (String, Option<String>)>,
    degrees: &HashMap<String, (i64, i64, i64, i64)>,
) -> GraphInsights {
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut pair_counts: HashMap<(String, String), i64> = HashMap::new();
    let mut cross_provider_edges = 0i64;

    for (src, dst, _etype) in edges {
        adj.entry(src.as_str()).or_default().push(dst.as_str());
        adj.entry(dst.as_str()).or_default().push(src.as_str());

        if let (Some(pa), Some(pb)) = (chat_providers.get(src), chat_providers.get(dst))
            && pa != pb
        {
            cross_provider_edges += 1;
            let key = if pa < pb {
                (pa.clone(), pb.clone())
            } else {
                (pb.clone(), pa.clone())
            };
            *pair_counts.entry(key).or_insert(0) += 1;
        }
    }

    // Connected components via BFS
    let mut visited: HashSet<&str> = HashSet::new();
    let mut component_sizes: Vec<i64> = Vec::new();
    for &start in adj.keys() {
        if visited.contains(start) {
            continue;
        }
        let mut q = VecDeque::new();
        q.push_back(start);
        visited.insert(start);
        let mut size = 0i64;
        while let Some(node) = q.pop_front() {
            size += 1;
            if let Some(nbrs) = adj.get(node) {
                for &nxt in nbrs {
                    if visited.insert(nxt) {
                        q.push_back(nxt);
                    }
                }
            }
        }
        component_sizes.push(size);
    }
    let connected_components = component_sizes.len() as i64;
    let largest_component_size = component_sizes.iter().copied().max().unwrap_or(0);
    let isolated_clusters = component_sizes.iter().filter(|&&s| s <= 3).count() as i64;

    let mut provider_pairs: Vec<ProviderPairStat> = pair_counts
        .into_iter()
        .map(|((a, b), edges)| ProviderPairStat {
            provider_a: a,
            provider_b: b,
            edges,
        })
        .collect();
    provider_pairs.sort_by(|a, b| b.edges.cmp(&a.edges));
    provider_pairs.truncate(10);

    // Bridge score: chats linking >= 2 projects OR having neighbors across >= 2 distinct providers
    let mut bridge_candidates: Vec<(String, i64)> = Vec::new();
    for (cid, deg_tuple) in degrees {
        let proj_count = chat_projects.get(cid).map(|s| s.len()).unwrap_or(0);
        let mut neighbor_provs: HashSet<&str> = HashSet::new();
        if let Some(nbrs) = adj.get(cid.as_str()) {
            for &nbr in nbrs {
                if let Some(p) = chat_providers.get(nbr) {
                    neighbor_provs.insert(p.as_str());
                }
            }
        }
        if proj_count >= 2 || neighbor_provs.len() >= 2 {
            let score = deg_tuple.0 + (proj_count as i64 * 4) + (neighbor_provs.len() as i64 * 2);
            bridge_candidates.push((cid.clone(), score));
        }
    }
    bridge_candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    bridge_candidates.truncate(8);

    let top_bridge_chats = bridge_candidates
        .into_iter()
        .filter_map(|(cid, _)| {
            let (title, custom_title) = chat_titles.get(&cid)?;
            let provider = chat_providers.get(&cid)?;
            let deg = degrees.get(&cid).copied().unwrap_or((0, 0, 0, 0));
            Some(GraphHubItem {
                chat_id: cid,
                title: title.clone(),
                custom_title: custom_title.clone(),
                provider: provider.clone(),
                degree: deg.0,
                semantic_degree: deg.1,
                manual_degree: deg.2,
                tag_degree: deg.3,
            })
        })
        .collect();

    GraphInsights {
        connected_components,
        largest_component_size,
        isolated_clusters,
        cross_provider_edges,
        provider_pairs,
        top_bridge_chats,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compute_wrapped_summary(
    total_chars: i64,
    night_share_pct: f64,
    peak_hour: Option<u8>,
    code_chats_share: f64,
    distinct_languages: usize,
    avg_chat_msgs: f64,
    graph_density: f64,
    top_project_name: Option<String>,
    top_language: Option<String>,
    favorite_provider: Option<String>,
    favorite_model: Option<String>,
) -> WrappedSummary {
    let book_pages = total_chars / 2_000;
    let war_and_peace_x = total_chars as f64 / 3_100_000.0;

    let (archetype_id, archetype_title, archetype_desc) = if night_share_pct >= 28.0 {
        (
            "night_architect",
            "Ночной архитектор",
            "Самые сильные идеи приходят к тебе после полуночи.",
        )
    } else if distinct_languages >= 5 && code_chats_share >= 0.45 {
        (
            "code_polyglot",
            "Полиглот кода",
            "Свободно переключаешься между языками и стеками в одном архиве.",
        )
    } else if code_chats_share >= 0.55 {
        (
            "code_sprinter",
            "Код-спринтер",
            "Больше половины диалогов — боевой код, отладка и архитектура.",
        )
    } else if avg_chat_msgs >= 18.0 {
        (
            "deep_researcher",
            "Глубокий исследователь",
            "Не ограничиваешься одним вопросом — копаешь до самой сути.",
        )
    } else if graph_density >= 3.0 {
        (
            "graph_weaver",
            "Ткач графа знаний",
            "Твои темы плотно переплетаются в единую систему идей.",
        )
    } else {
        (
            "prompt_master",
            "Мастер промптов",
            "Чёткие вопросы, широкий кругозор и стабильный ритм.",
        )
    };

    WrappedSummary {
        archetype_id: archetype_id.to_string(),
        archetype_title: archetype_title.to_string(),
        archetype_desc: archetype_desc.to_string(),
        book_pages,
        war_and_peace_x,
        top_project_name,
        top_language,
        peak_hour,
        night_share_pct,
        favorite_provider,
        favorite_model,
    }
}
