//! Unified Android foreground notification controller for chat and cloud (Filen) syncs.

use connectome_core::cloud::{CloudSyncProgress, CloudSyncSummary};
use tauri::AppHandle;

use crate::commands::GeminiSyncProgress;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncSlot {
    Chats,
    Cloud,
}

#[cfg(target_os = "android")]
mod imp {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use tauri::AppHandle;

    use super::SyncSlot;
    use crate::android_linux::SyncNotificationPayload;

    const THROTTLE: Duration = Duration::from_millis(450);
    const RESULT_ID_CHATS: i32 = 4203;
    const RESULT_ID_CLOUD: i32 = 4204;

    pub const CHAT_STAGES: &[&str] = &["Вход", "Список", "Чаты", "Индекс"];
    pub const CHAT_WEIGHTS: &[usize] = &[10, 15, 63, 12];
    pub const CLOUD_STAGES: &[&str] = &["Архив", "Filen", "Папки", "Обмен"];
    pub const CLOUD_WEIGHTS: &[usize] = &[15, 20, 10, 55];

    #[derive(Clone)]
    pub struct SlotState {
        pub title: String,
        pub text: String,
        pub badge: String,
        pub stage_label: String,
        pub progress: usize,
        pub max: usize,
        pub indeterminate: bool,
        pub stages: Vec<String>,
        pub stage_weights: Vec<usize>,
        pub stage_index: usize,
    }

    #[derive(Default)]
    struct Hub {
        chats: Option<SlotState>,
        cloud: Option<SlotState>,
        last_push: Option<Instant>,
        last_phase: Option<String>,
    }

    fn hub() -> &'static Mutex<Hub> {
        static HUB: OnceLock<Mutex<Hub>> = OnceLock::new();
        HUB.get_or_init(|| Mutex::new(Hub::default()))
    }

    fn snapshot_payload(state: &Hub) -> SyncNotificationPayload {
        match (&state.chats, &state.cloud) {
            (None, None) => SyncNotificationPayload {
                active: false,
                title: String::new(),
                text: String::new(),
                badge: String::new(),
                stage_label: String::new(),
                lines: Vec::new(),
                progress: 0,
                max: 100,
                indeterminate: false,
                stages: Vec::new(),
                stage_weights: Vec::new(),
                stage_index: 0,
            },
            (Some(c), None) => SyncNotificationPayload {
                active: true,
                title: c.title.clone(),
                text: c.text.clone(),
                badge: c.badge.clone(),
                stage_label: c.stage_label.clone(),
                lines: vec![c.text.clone()],
                progress: c.progress,
                max: c.max,
                indeterminate: c.indeterminate,
                stages: c.stages.clone(),
                stage_weights: c.stage_weights.clone(),
                stage_index: c.stage_index,
            },
            (None, Some(f)) => SyncNotificationPayload {
                active: true,
                title: f.title.clone(),
                text: f.text.clone(),
                badge: f.badge.clone(),
                stage_label: f.stage_label.clone(),
                lines: vec![f.text.clone()],
                progress: f.progress,
                max: f.max,
                indeterminate: f.indeterminate,
                stages: f.stages.clone(),
                stage_weights: f.stage_weights.clone(),
                stage_index: f.stage_index,
            },
            (Some(c), Some(f)) => {
                let chat_line = format!("Чаты: {}", c.text);
                let cloud_line = format!("Filen: {}", f.text);
                let c_pct = if c.max > 0 {
                    (c.progress * 100) / c.max
                } else {
                    0
                }
                .min(100);
                let f_pct = if f.max > 0 {
                    (f.progress * 100) / f.max
                } else {
                    0
                }
                .min(100);
                let combined = (c_pct + f_pct) / 2;
                let stage_index = if c_pct < 100 { 0 } else { 1 };
                SyncNotificationPayload {
                    active: true,
                    title: "Синхронизация Connectome".to_string(),
                    text: format!("{chat_line} · {cloud_line}"),
                    badge: format!("{combined}%"),
                    stage_label: "Чаты и Filen одновременно".to_string(),
                    lines: vec![chat_line, cloud_line],
                    progress: combined,
                    max: 100,
                    indeterminate: c.indeterminate && f.indeterminate,
                    stages: vec!["Чаты".to_string(), "Filen".to_string()],
                    stage_weights: vec![50, 50],
                    stage_index,
                }
            }
        }
    }

    fn push_now(app: &AppHandle, payload: SyncNotificationPayload) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            crate::android_linux::update_sync_notification(&app, payload).await;
        });
    }

    pub fn set_slot(
        app: &AppHandle,
        slot: SyncSlot,
        entry: SlotState,
        phase: Option<&str>,
        force: bool,
    ) {
        let payload = {
            let Ok(mut g) = hub().lock() else {
                return;
            };
            match slot {
                SyncSlot::Chats => g.chats = Some(entry),
                SyncSlot::Cloud => g.cloud = Some(entry),
            }
            let phase_changed = phase.is_some_and(|p| g.last_phase.as_deref() != Some(p));
            if let Some(p) = phase {
                g.last_phase = Some(p.to_string());
            }
            let due = g.last_push.is_none_or(|t| t.elapsed() >= THROTTLE);
            if !force && !phase_changed && !due {
                return;
            }
            g.last_push = Some(Instant::now());
            snapshot_payload(&g)
        };
        push_now(app, payload);
    }

    pub fn update_slot_if_active(
        app: &AppHandle,
        slot: SyncSlot,
        entry: SlotState,
        phase: Option<&str>,
        force: bool,
    ) {
        let payload = {
            let Ok(mut g) = hub().lock() else {
                return;
            };
            let target = match slot {
                SyncSlot::Chats => &mut g.chats,
                SyncSlot::Cloud => &mut g.cloud,
            };
            if target.is_none() {
                return;
            }
            *target = Some(entry);
            let phase_changed = phase.is_some_and(|p| g.last_phase.as_deref() != Some(p));
            if let Some(p) = phase {
                g.last_phase = Some(p.to_string());
            }
            let due = g.last_push.is_none_or(|t| t.elapsed() >= THROTTLE);
            if !force && !phase_changed && !due {
                return;
            }
            g.last_push = Some(Instant::now());
            snapshot_payload(&g)
        };
        push_now(app, payload);
    }

    pub fn clear_slot(app: &AppHandle, slot: SyncSlot, result: Option<(String, String, bool)>) {
        let payload = {
            let Ok(mut g) = hub().lock() else {
                return;
            };
            match slot {
                SyncSlot::Chats => g.chats = None,
                SyncSlot::Cloud => g.cloud = None,
            }
            g.last_push = Some(Instant::now());
            if g.chats.is_none() && g.cloud.is_none() {
                g.last_phase = None;
            }
            snapshot_payload(&g)
        };
        push_now(app, payload);
        if let Some((title, text, is_error)) = result {
            let id = match slot {
                SyncSlot::Chats => RESULT_ID_CHATS,
                SyncSlot::Cloud => RESULT_ID_CLOUD,
            };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                crate::android_linux::show_sync_result(&app, id, &title, &text, is_error).await;
            });
        }
    }
}

#[cfg(not(target_os = "android"))]
mod imp_desktop {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use tauri::window::{ProgressBarState, ProgressBarStatus};
    use tauri::{AppHandle, Manager};

    use super::SyncSlot;

    const THROTTLE: Duration = Duration::from_millis(350);

    #[derive(Clone, Copy)]
    struct DesktopSlot {
        progress: u64,
        indeterminate: bool,
    }

    #[derive(Default)]
    struct Hub {
        chats: Option<DesktopSlot>,
        cloud: Option<DesktopSlot>,
        last_push: Option<Instant>,
    }

    fn hub() -> &'static Mutex<Hub> {
        static HUB: OnceLock<Mutex<Hub>> = OnceLock::new();
        HUB.get_or_init(|| Mutex::new(Hub::default()))
    }

    fn apply_state(app: &AppHandle, state: &Hub) {
        // Use `get_window` (not `get_webview_window`) because the Gemini child webview may be open.
        let Some(win) = app.get_window("main") else {
            return;
        };
        let bar = match (state.chats, state.cloud) {
            (None, None) => ProgressBarState {
                status: Some(ProgressBarStatus::None),
                progress: None,
            },
            (Some(c), None) => ProgressBarState {
                status: Some(if c.indeterminate {
                    ProgressBarStatus::Indeterminate
                } else {
                    ProgressBarStatus::Normal
                }),
                progress: (!c.indeterminate).then_some(c.progress.min(100)),
            },
            (None, Some(f)) => ProgressBarState {
                status: Some(if f.indeterminate {
                    ProgressBarStatus::Indeterminate
                } else {
                    ProgressBarStatus::Normal
                }),
                progress: (!f.indeterminate).then_some(f.progress.min(100)),
            },
            (Some(c), Some(f)) => {
                let both_indet = c.indeterminate && f.indeterminate;
                let avg = ((c.progress + f.progress) / 2).min(100);
                ProgressBarState {
                    status: Some(if both_indet {
                        ProgressBarStatus::Indeterminate
                    } else {
                        ProgressBarStatus::Normal
                    }),
                    progress: (!both_indet).then_some(avg),
                }
            }
        };
        let _ = win.set_progress_bar(bar);
    }

    pub fn set_slot(app: &AppHandle, slot: SyncSlot, progress: u64, indeterminate: bool) {
        if let Ok(mut g) = hub().lock() {
            let entry = Some(DesktopSlot {
                progress,
                indeterminate,
            });
            match slot {
                SyncSlot::Chats => g.chats = entry,
                SyncSlot::Cloud => g.cloud = entry,
            }
            g.last_push = Some(Instant::now());
            apply_state(app, &g);
        }
    }

    pub fn update_slot_if_active(
        app: &AppHandle,
        slot: SyncSlot,
        progress: u64,
        indeterminate: bool,
        force: bool,
    ) {
        if let Ok(mut g) = hub().lock() {
            let target = match slot {
                SyncSlot::Chats => &mut g.chats,
                SyncSlot::Cloud => &mut g.cloud,
            };
            if target.is_none() {
                return;
            }
            *target = Some(DesktopSlot {
                progress,
                indeterminate,
            });
            let due = g.last_push.is_none_or(|t| t.elapsed() >= THROTTLE);
            if !force && !due {
                return;
            }
            g.last_push = Some(Instant::now());
            apply_state(app, &g);
        }
    }

    pub fn clear_slot(app: &AppHandle, slot: SyncSlot) {
        if let Ok(mut g) = hub().lock() {
            match slot {
                SyncSlot::Chats => g.chats = None,
                SyncSlot::Cloud => g.cloud = None,
            }
            g.last_push = Some(Instant::now());
            apply_state(app, &g);
        }
    }
}

pub struct SyncNotifyGuard {
    app: AppHandle,
    slot: SyncSlot,
    result: Option<(String, String, bool)>,
}

impl SyncNotifyGuard {
    pub fn start(app: &AppHandle, slot: SyncSlot, title: &str, text: &str) -> Self {
        #[cfg(target_os = "android")]
        {
            let (stages, weights, stage_label) = match slot {
                SyncSlot::Chats => (imp::CHAT_STAGES, imp::CHAT_WEIGHTS, "Этап 1 из 4 · Вход"),
                SyncSlot::Cloud => (imp::CLOUD_STAGES, imp::CLOUD_WEIGHTS, "Этап 1 из 4 · Архив"),
            };
            imp::set_slot(
                app,
                slot,
                imp::SlotState {
                    title: title.to_string(),
                    text: text.to_string(),
                    badge: "5%".to_string(),
                    stage_label: stage_label.to_string(),
                    progress: 5,
                    max: 100,
                    indeterminate: false,
                    stages: stages.iter().map(|s| (*s).to_string()).collect(),
                    stage_weights: weights.to_vec(),
                    stage_index: 0,
                },
                Some("start"),
                true,
            );
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (title, text);
            imp_desktop::set_slot(app, slot, 5, true);
        }

        Self {
            app: app.clone(),
            slot,
            result: None,
        }
    }

    pub fn set_result(&mut self, title: impl Into<String>, text: impl Into<String>, is_error: bool) {
        self.result = Some((title.into(), text.into(), is_error));
    }
}

impl Drop for SyncNotifyGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "android")]
        imp::clear_slot(&self.app, self.slot, self.result.take());
        #[cfg(not(target_os = "android"))]
        {
            let _ = self.result.take();
            imp_desktop::clear_slot(&self.app, self.slot);
        }
    }
}

fn provider_title(provider: Option<&str>) -> &'static str {
    match provider {
        Some("gemini") => "Синхронизация Gemini",
        Some("chatgpt") => "Синхронизация ChatGPT",
        Some("deepseek") => "Синхронизация DeepSeek",
        Some("perplexity") => "Синхронизация Perplexity",
        Some("antigravity") => "Синхронизация Antigravity",
        _ => "Синхронизация чатов",
    }
}

pub fn report_chat_progress(app: &AppHandle, p: &GeminiSyncProgress) {
    #[cfg(target_os = "android")]
    {
        let title = provider_title(p.provider.as_deref());
        let (stage_index, progress, stage_label, text) = match p.phase.as_str() {
            "auth" => (0, 5, "Этап 1 из 4 · Вход", "Проверка авторизации…".to_string()),
            "listing" => (
                1,
                18,
                "Этап 2 из 4 · Список",
                p.chat_title
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Загрузка списка чатов…")
                    .to_string(),
            ),
            "myactivity" => (
                2,
                55,
                "Этап 3 из 4 · Чаты",
                p.chat_title
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Загрузка MyActivity…")
                    .to_string(),
            ),
            "syncing" => {
                let name = p.chat_title.as_deref().unwrap_or("").trim();
                let pct = if p.total > 0 {
                    25 + (63 * p.current.min(p.total)) / p.total
                } else {
                    45
                };
                let label = if p.total > 0 {
                    if name.is_empty() {
                        format!("{} / {}", p.current, p.total)
                    } else {
                        format!("{} / {} · {}", p.current, p.total, name)
                    }
                } else if !name.is_empty() {
                    name.to_string()
                } else {
                    "Загрузка чатов…".to_string()
                };
                (2, pct, "Этап 3 из 4 · Чаты", label)
            }
            "indexing" => (3, 93, "Этап 4 из 4 · Индекс", "Индексация архива…".to_string()),
            "done" => (
                3,
                100,
                "Готово",
                format!("Готово: +{}, обновлено {}", p.imported, p.updated),
            ),
            "cancelled" => (2, 0, "Отменено", "Синхронизация отменена".to_string()),
            "error" => (
                2,
                0,
                "Ошибка",
                p.last_error
                    .as_deref()
                    .unwrap_or("Ошибка синхронизации")
                    .to_string(),
            ),
            _ => (2, 50, "Синхронизация", "Синхронизация чатов…".to_string()),
        };
        let force = matches!(p.phase.as_str(), "done" | "cancelled" | "error" | "indexing");
        imp::update_slot_if_active(
            app,
            SyncSlot::Chats,
            imp::SlotState {
                title: title.to_string(),
                text,
                badge: format!("{progress}%"),
                stage_label: stage_label.to_string(),
                progress,
                max: 100,
                indeterminate: false,
                stages: imp::CHAT_STAGES.iter().map(|s| (*s).to_string()).collect(),
                stage_weights: imp::CHAT_WEIGHTS.to_vec(),
                stage_index,
            },
            Some(&p.phase),
            force,
        );
    }
    #[cfg(not(target_os = "android"))]
    {
        let (progress, indeterminate, force) = match p.phase.as_str() {
            "auth" => (5u64, true, true),
            "listing" => (18u64, true, true),
            "myactivity" => (55u64, false, false),
            "syncing" => {
                let pct = if p.total > 0 {
                    25 + (63 * p.current.min(p.total)) / p.total
                } else {
                    45
                };
                (pct as u64, p.total == 0, false)
            }
            "indexing" => (93u64, true, true),
            "done" => (100u64, false, true),
            "cancelled" | "error" => (0u64, false, true),
            _ => (50u64, false, false),
        };
        imp_desktop::update_slot_if_active(app, SyncSlot::Chats, progress, indeterminate, force);
    }
}

pub fn report_cloud_progress(app: &AppHandle, p: &CloudSyncProgress) {
    #[cfg(target_os = "android")]
    {
        let (stage_index, progress, stage_label, text) = match p.phase.as_str() {
            "listing_local" => (
                0,
                8,
                "Этап 1 из 4 · Архив",
                "Сканирование локального архива…".to_string(),
            ),
            "listing_remote" => (
                1,
                25,
                "Этап 2 из 4 · Filen",
                "Чтение списка файлов в Filen…".to_string(),
            ),
            "folders" => (
                2,
                40,
                "Этап 3 из 4 · Папки",
                "Подготовка папок в Filen…".to_string(),
            ),
            "syncing" => {
                let file = p.current_path.as_deref().unwrap_or("").trim();
                let short = file.rsplit('/').next().unwrap_or(file);
                let pct = if p.total > 0 {
                    45 + (55 * p.done.min(p.total)) / p.total
                } else {
                    68
                };
                let label = if p.total > 0 {
                    if short.is_empty() {
                        format!("{} / {}", p.done, p.total)
                    } else {
                        format!("{} / {} · {}", p.done, p.total, short)
                    }
                } else if !short.is_empty() {
                    short.to_string()
                } else {
                    "Обмен файлами…".to_string()
                };
                (3, pct, "Этап 4 из 4 · Обмен", label)
            }
            "done" => (3, 100, "Готово", "Синхронизация Filen завершена".to_string()),
            "error" => (
                3,
                0,
                "Ошибка",
                p.current_path
                    .as_deref()
                    .unwrap_or("Ошибка синхронизации Filen")
                    .to_string(),
            ),
            _ => (3, 50, "Синхронизация", "Синхронизация Filen…".to_string()),
        };
        let force = matches!(p.phase.as_str(), "done" | "error" | "listing_local" | "listing_remote");
        imp::update_slot_if_active(
            app,
            SyncSlot::Cloud,
            imp::SlotState {
                title: "Синхронизация Filen".to_string(),
                text,
                badge: format!("{progress}%"),
                stage_label: stage_label.to_string(),
                progress,
                max: 100,
                indeterminate: false,
                stages: imp::CLOUD_STAGES.iter().map(|s| (*s).to_string()).collect(),
                stage_weights: imp::CLOUD_WEIGHTS.to_vec(),
                stage_index,
            },
            Some(&p.phase),
            force,
        );
    }
    #[cfg(not(target_os = "android"))]
    {
        let (progress, indeterminate, force) = match p.phase.as_str() {
            "listing_local" => (8u64, true, true),
            "listing_remote" => (25u64, true, true),
            "folders" => (40u64, true, true),
            "syncing" => {
                let pct = if p.total > 0 {
                    45 + (55 * p.done.min(p.total)) / p.total
                } else {
                    68
                };
                (pct as u64, p.total == 0, false)
            }
            "done" => (100u64, false, true),
            "error" => (0u64, false, true),
            _ => (50u64, false, false),
        };
        imp_desktop::update_slot_if_active(app, SyncSlot::Cloud, progress, indeterminate, force);
    }
}

pub fn format_chat_result(p: &GeminiSyncProgress) -> (String, String, bool) {
    let title = provider_title(p.provider.as_deref()).to_string();
    if p.phase == "cancelled" {
        return (title, "Синхронизация отменена".to_string(), false);
    }
    if p.phase == "error" {
        let msg = p
            .last_error
            .as_deref()
            .unwrap_or("Ошибка синхронизации")
            .to_string();
        return (title, msg, true);
    }
    let mut parts = Vec::new();
    parts.push(format!("+{} новых", p.imported));
    if p.updated > 0 {
        parts.push(format!("обновлено: {}", p.updated));
    }
    if p.errors > 0 {
        parts.push(format!("ошибок: {}", p.errors));
    }
    (title, parts.join(" · "), p.errors > 0 && p.imported == 0 && p.updated == 0)
}

pub fn format_cloud_result(summary: &CloudSyncSummary) -> (String, String, bool) {
    let title = "Синхронизация Filen".to_string();
    let mut parts = Vec::new();
    if summary.uploaded > 0 {
        parts.push(format!("↑ {}", summary.uploaded));
    }
    if summary.downloaded > 0 {
        parts.push(format!("↓ {}", summary.downloaded));
    }
    if summary.merged > 0 {
        parts.push(format!("объединено: {}", summary.merged));
    }
    if summary.conflicts > 0 {
        parts.push(format!("конфликтов: {}", summary.conflicts));
    }
    if summary.deleted > 0 {
        parts.push(format!("удалено: {}", summary.deleted));
    }
    if !summary.errors.is_empty() {
        parts.push(format!("ошибок: {}", summary.errors.len()));
    }
    let text = if parts.is_empty() {
        "Изменений нет".to_string()
    } else {
        parts.join(" · ")
    };
    let is_error = !summary.errors.is_empty() && summary.uploaded == 0 && summary.downloaded == 0;
    (title, text, is_error)
}
