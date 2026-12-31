#[cfg(target_os = "android")]
mod android_linux;
#[cfg(target_os = "android")]
mod android_login;
mod audio_pulse;
mod cloud_sync_commands;
mod commands;
mod commands_ext;
#[cfg(not(mobile))]
mod gemini_pane;
#[cfg(mobile)]
#[path = "gemini_pane_mobile.rs"]
mod gemini_pane;
mod projects_commands;
mod state;
mod sync_notify;
mod updater;

use std::fs;
use tauri::Manager;
#[cfg(mobile)]
use tauri::{Emitter, RunEvent};
use tauri::http::Response;
use tracing::warn;

use crate::state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,connectome_desktop=debug".into()),
        )
        .try_init();

    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(android_login::plugin())
        .plugin(android_linux::plugin())
        .plugin(audio_pulse::plugin())
        .plugin(gemini_pane::plugin())
        .plugin(updater::plugin());

    builder
        .register_uri_scheme_protocol("archive-media", |ctx, request| {
            let app_handle = ctx.app_handle();
            let raw_path = request.uri().path().trim_start_matches('/');
            let decoded = percent_decode(raw_path);

            if !decoded.starts_with("assets/media/") {
                return Response::builder()
                    .status(403)
                    .body(Vec::new())
                    .unwrap_or_default();
            }

            let Some(state) = app_handle.try_state::<AppState>() else {
                return Response::builder()
                    .status(503)
                    .body(Vec::new())
                    .unwrap_or_default();
            };
            let store_opt = state.media_store.read().ok().and_then(|g| g.clone());

            let Some(store) = store_opt else {
                return Response::builder()
                    .status(404)
                    .body(Vec::new())
                    .unwrap_or_default();
            };

            let Ok(file_path) = store.resolve_safe(&decoded) else {
                return Response::builder()
                    .status(403)
                    .body(Vec::new())
                    .unwrap_or_default();
            };

            let Ok(bytes) = fs::read(&file_path) else {
                return Response::builder()
                    .status(404)
                    .body(Vec::new())
                    .unwrap_or_default();
            };

            let mime = guess_media_mime(&decoded);
            let total = bytes.len();
            if let Some(range_hdr) = request
                .headers()
                .get("range")
                .and_then(|v| v.to_str().ok())
                && let Some((start, end)) = parse_byte_range(range_hdr, total)
            {
                let slice = bytes[start..=end].to_vec();
                return Response::builder()
                    .status(206)
                    .header("Content-Type", mime)
                    .header("Accept-Ranges", "bytes")
                    .header("Content-Range", format!("bytes {start}-{end}/{total}"))
                    .header("Content-Length", slice.len().to_string())
                    .header("X-Content-Type-Options", "nosniff")
                    .body(slice)
                    .unwrap_or_default();
            }

            Response::builder()
                .status(200)
                .header("Content-Type", mime)
                .header("Accept-Ranges", "bytes")
                .header("Content-Length", total.to_string())
                .header("X-Content-Type-Options", "nosniff")
                .body(bytes)
                .unwrap_or_default()
        })
        .setup(|app| {
            #[cfg(mobile)]
            let local_cache_dir = app
                .path()
                .app_local_data_dir()
                .map_err(|e| format!("Failed to resolve app_local_data_dir: {e}"))?;
            #[cfg(not(mobile))]
            let local_cache_dir = state::default_local_cache_dir();

            let app_state = AppState::init(local_cache_dir.clone())
                .map_err(|err| format!("Failed to initialize AppState: {err}"))?;
            app.manage(app_state);
            app.manage(gemini_pane::GeminiPane::default());

            gemini_pane::save_on_exit(app.handle());
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                #[cfg(target_os = "android")]
                android_linux::init_runtime(&handle).await;
                let state = handle.state::<AppState>();
                let saved_dir = state.runtime.read().await.archive_dir.clone();
                #[cfg(mobile)]
                let target_dir = saved_dir.or_else(|| Some(local_cache_dir.join("archive")));
                #[cfg(not(mobile))]
                let target_dir = saved_dir;

                if let Some(dir) = target_dir
                    && (cfg!(mobile) || dir.exists())
                    && let Err(err) = state.activate_archive(dir, &handle).await
                {
                    warn!("Failed to auto-activate archive_dir: {err}");
                }
                commands::spawn_auto_sync_scheduler(handle.clone());
                cloud_sync_commands::spawn_cloud_sync_scheduler(handle.clone());
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_config,
            commands::set_archive_dir,
            commands::rebuild_index,
            commands::run_archive_doctor_cmd,
            commands::import_gemini_fixture,
            commands::list_chats,
            commands::search_archive,
            commands::get_chat,
            commands::save_annotation,
            commands::list_tags,
            commands::export_chat_markdown,
            commands::get_widget_source,
            commands::get_graph,
            commands::get_archive_stats_cmd,
            commands::rebuild_graph,
            commands::list_media,
            commands::open_gemini_login,
            gemini_pane::gemini_open,
            gemini_pane::gemini_set_bounds,
            gemini_pane::gemini_set_covered,
            gemini_pane::gemini_set_holes,
            gemini_pane::gemini_set_view,
            gemini_pane::gemini_leave,
            gemini_pane::gemini_save,
            gemini_pane::set_window_theme,
            commands::check_gemini_auth,
            commands::set_gemini_manual_cookies,
            commands::list_google_accounts,
            commands::switch_google_account,
            commands::remove_google_account,
            commands::rename_google_account,
            commands::logout_gemini,
            commands::start_gemini_sync,
            commands::start_myactivity_sync,
            commands::cancel_gemini_sync,
            commands::open_chatgpt_login,
            commands::check_chatgpt_auth,
            commands::set_chatgpt_manual_auth,
            commands::logout_chatgpt,
            commands::start_chatgpt_sync,
            commands::cancel_chatgpt_sync,
            commands_ext::open_deepseek_login,
            commands_ext::check_deepseek_auth,
            commands_ext::set_deepseek_manual_auth,
            commands_ext::logout_deepseek,
            commands_ext::start_deepseek_sync,
            commands_ext::cancel_deepseek_sync,
            commands_ext::open_perplexity_login,
            commands_ext::check_perplexity_auth,
            commands_ext::set_perplexity_manual_auth,
            commands_ext::logout_perplexity,
            commands_ext::start_perplexity_sync,
            commands_ext::cancel_perplexity_sync,
            commands_ext::open_grok_login,
            commands_ext::check_grok_auth,
            commands_ext::set_grok_manual_auth,
            commands_ext::logout_grok,
            commands_ext::start_grok_sync,
            commands_ext::cancel_grok_sync,
            commands::import_chatgpt_json,
            commands::import_chatgpt_zip,
            commands::import_chatgpt_file,
            commands::import_deepseek_json,
            commands::import_perplexity_json,
            commands::import_grok_json,
            commands::import_grok_zip,
            commands::import_grok_file,
            commands::list_providers,
            commands::check_providers_health,
            commands_ext::list_provider_accounts_cmd,
            commands_ext::upsert_provider_account_cmd,
            commands_ext::set_active_provider_account_cmd,
            commands_ext::rename_provider_account_cmd,
            commands_ext::remove_provider_account_cmd,
            commands::open_provider_login,
            commands::start_provider_sync,
            commands::start_antigravity_sync,
            commands::cancel_provider_sync,
            commands::get_auto_sync_status,
            commands::save_auto_sync_config_cmd,
            commands::trigger_auto_sync_now,
            cloud_sync_commands::get_cloud_sync_snapshot,
            cloud_sync_commands::save_cloud_sync_config_cmd,
            cloud_sync_commands::filen_sign_in_cmd,
            cloud_sync_commands::webdav_sign_in_cmd,
            cloud_sync_commands::seafile_sign_in_cmd,
            cloud_sync_commands::cloud_oauth_start_cmd,
            cloud_sync_commands::cloud_oauth_complete_cmd,
            cloud_sync_commands::cloud_sign_out_cmd,
            cloud_sync_commands::cloud_list_folders_cmd,
            cloud_sync_commands::cloud_create_folder_cmd,
            cloud_sync_commands::cloud_sync_now_cmd,
            cloud_sync_commands::cloud_cancel_sync_cmd,
            commands::toggle_pin_chat,
            commands::get_ai_config,
            commands::save_ai_config,
            commands::list_ai_models,
            commands::get_mcp_servers,
            commands::save_mcp_servers,
            commands::probe_mcp_server,
            commands::get_cli_agents,
            commands::install_cli_agent,
            commands::login_cli_agent,
            commands::logout_cli_agent,
            commands::remove_cli_account_data,
            commands::cli_agent_chat,
            commands::ai_agent,
            commands::ai_ask,
            commands::ai_synthesize,
            commands::ai_batch_tag_preview,
            commands::ai_batch_tag_apply,
            commands::ai_chat_action,
            commands::fork_chat_cmd,
            commands::ai_continue_chat,
            commands::ai_embedding_status,
            commands::ai_rebuild_embeddings,
            commands::reharvest_chat_widgets,
            commands::refetch_chat_video,
            commands::get_map_route,
            commands::get_map_tile_data_url,
            projects_commands::list_projects_cmd,
            projects_commands::get_project_cmd,
            projects_commands::list_project_chats_cmd,
            projects_commands::export_project_obsidian_zip_cmd,
            projects_commands::create_project_cmd,
            projects_commands::update_project_cmd,
            projects_commands::delete_project_cmd,
            projects_commands::merge_projects_cmd,
            projects_commands::pin_chat_to_project_cmd,
            projects_commands::unpin_chat_from_project_cmd,
            projects_commands::get_chat_project_context_cmd,
            projects_commands::list_inbox_chats_cmd,
            projects_commands::ai_extract_passports_cmd,
            projects_commands::ai_synthesize_projects_preview_cmd,
            projects_commands::ai_synthesize_projects_apply_cmd,
            projects_commands::ai_route_chat_to_project_cmd,
            updater::get_app_version,
            updater::check_app_update,
            updater::download_and_install_update,
            updater::open_release_url,
            audio_pulse::set_audio_pulse_enabled,
        ])
        .build(tauri::generate_context!())
        .unwrap_or_else(|err| {
            eprintln!("error while building tauri application: {err}");
            std::process::exit(1);
        })
        .run(|app_handle, event| {
            #[cfg(mobile)]
            if matches!(event, RunEvent::Resumed) {
                let handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    use std::sync::atomic::Ordering;
                    let Some(state) = handle.try_state::<AppState>() else {
                        return;
                    };
                    if state.sync_in_progress.load(Ordering::Acquire)
                        || state.cloud_sync_in_progress.load(Ordering::Acquire)
                    {
                        return;
                    }
                    let (db, store_opt) = {
                        let rt = state.runtime.read().await;
                        (rt.db.clone(), rt.store.clone())
                    };
                    let Some(store) = store_opt else {
                        return;
                    };
                    let res = tokio::task::spawn_blocking(move || {
                        let report = connectome_index::sync_from_archive(&db, &store)?;
                        let has_changes = !report.added_or_updated_chats.is_empty()
                            || !report.removed_chats.is_empty()
                            || !report.updated_annotations.is_empty();
                        if has_changes {
                            let _ = connectome_index::rebuild_graph_edges(
                                &db,
                                &store,
                                &connectome_index::GraphConfig::default(),
                            );
                        }
                        Ok::<_, connectome_index::IndexError>((has_changes, report))
                    })
                    .await;
                    if let Ok(Ok((true, report))) = res {
                        let _ = handle.emit(
                            "archive-updated",
                            connectome_index::IndexUpdateEvent {
                                updated_chat_ids: report.added_or_updated_chats,
                                removed_chat_ids: report.removed_chats,
                                updated_annotation_chat_ids: report.updated_annotations,
                            },
                        );
                    }
                });
            }
            #[cfg(not(mobile))]
            if matches!(event, tauri::RunEvent::Exit) {
                audio_pulse::shutdown();
            }
            #[cfg(not(mobile))]
            let _ = app_handle;
        });
}

fn parse_byte_range(header: &str, total: usize) -> Option<(usize, usize)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let (start_s, end_s) = spec.split(',').next()?.trim().split_once('-')?;
    if start_s.is_empty() {
        let suffix: usize = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: usize = start_s.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.is_empty() {
        total - 1
    } else {
        end_s.parse::<usize>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn guess_media_mime(path: &str) -> &'static str {
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex_str, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}
