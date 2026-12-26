#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let Some(cache_dir) = connectome_ai::agent_gateway_request() {
        if let Err(e) =
            tauri::async_runtime::block_on(connectome_ai::run_agent_gateway(cache_dir))
        {
            eprintln!("Agent MCP gateway error: {e}");
            std::process::exit(1);
        }
        return;
    }

    connectome_desktop_lib::run();
}
