mod claude_plugin;
mod commands;
mod config;
mod i18n;
#[cfg(target_os = "macos")]
mod mac_instance;
mod mcp;
#[allow(dead_code)]
mod monitor;
mod paths;
mod platform;
mod qwen_plugin;
mod session;
mod session_monitor;
mod skill;
mod state;
mod switch;
mod sync;
mod trash;
mod tray;
mod win_console;
mod zcode_plugin;

use state::AppState;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Atomic flag used to signal the resumable updater to abort the current
/// download. Set by `cancel_update_download`, checked in the download loop.
pub type UpdateCancelFlag = std::sync::atomic::AtomicBool;

pub fn try_handle_hook_event() -> bool {
    session_monitor::try_capture_hook_event()
}

/// Red traffic-light / window X must not destroy `main` while the tray keeps
/// the process alive: Dock reopen and tray "Check for Updates" both look up
/// the window by label. Hide instead so Mission Control / Dock can bring it
/// back.
fn attach_main_window_lifecycle(window: &WebviewWindow) {
    let win = window.clone();
    window.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = win.hide();
        }
        tauri::WindowEvent::Focused(false) => {
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            {
                let app = win.app_handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                    if crate::tray::is_tray_blur_suppressed() {
                        return;
                    }
                    use tauri::Manager;
                    if let Some(usage) = app.get_webview_window("codex-usage") {
                        if usage.is_focused().unwrap_or(false) {
                            return;
                        }
                        if crate::tray::tray_docked() {
                            return;
                        }
                        use tauri::Emitter;
                        let _ = usage.emit("usage-tray-closed", ());
                        let _ = usage.hide();
                    }
                });
            }
        }
        _ => {}
    });
}

/// Build a replacement `main` window matching `tauri.conf.json` when the
/// previous one was destroyed (older builds, or any path that skipped hide).
fn recreate_main_window(app: &AppHandle) -> Option<WebviewWindow> {
    let title = app
        .try_state::<std::sync::Mutex<crate::state::AppState>>()
        .and_then(|state| state.lock().ok().map(|s| s.locale.tag().to_string()))
        .map(|tag| {
            if tag.to_ascii_lowercase().starts_with("zh") {
                "智能体中枢"
            } else {
                "Agent Hub"
            }
        })
        .unwrap_or("智能体中枢");
    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title(title)
        .inner_size(1024.0, 768.0)
        .min_inner_size(800.0, 600.0)
        .resizable(true)
        .fullscreen(false);

    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true)
            .traffic_light_position(tauri::LogicalPosition::new(12.0, 20.0));
    }

    #[cfg(target_os = "windows")]
    {
        builder = builder.decorations(false);
    }

    match builder.build() {
        Ok(window) => {
            attach_main_window_lifecycle(&window);
            Some(window)
        }
        Err(error) => {
            eprintln!("agent-hub: failed to recreate main window: {error}");
            None
        }
    }
}

/// Surface the main UI: unhide the app (macOS Cmd+H), recreate main if it was
/// destroyed, then show / unminimize / focus. Shared by repeat launches,
/// Dock reopen and tray menu actions.
pub fn show_main_window(app: &AppHandle) {
    // Cmd+H hides the *application*. Showing a window alone is not enough;
    // NSApp must be unhidden first or Dock clicks appear to do nothing.
    #[cfg(target_os = "macos")]
    {
        let _ = app.show();
    }

    let window = match app.get_webview_window("main") {
        Some(window) => window,
        None => match recreate_main_window(app) {
            Some(window) => window,
            None => return,
        },
    };
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();

    #[cfg(target_os = "windows")]
    {
        let win = window.clone();
        std::thread::spawn(move || {
            // Windows async window state update: retry set_focus after a short delay
            // in case the window was unminimizing or becoming visible.
            std::thread::sleep(std::time::Duration::from_millis(60));
            let _ = win.unminimize();
            let _ = win.set_focus();
        });
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Hook mode has already returned in main(). Elect the GUI owner before
    // Tauri, the configured window, the tray or any watchers can start.
    #[cfg(target_os = "macos")]
    let (instance, wakeups) = match mac_instance::claim() {
        Ok(Some(owner)) => owner,
        Ok(None) => return,
        Err(error) => {
            eprintln!("agent-hub: cannot establish single instance: {error}");
            std::process::exit(1);
        }
    };

    #[cfg(target_os = "macos")]
    let mut instance = Some(instance);
    let builder = tauri::Builder::default();
    // Keep this plugin first. Hook invocations already returned in main().
    #[cfg(all(desktop, not(target_os = "macos")))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        // During cold start Tauri may still be creating the configured main
        // window. Don't race it by creating a replacement with the same label.
        if app.try_state::<state::SafeState>().is_some() {
            show_main_window(app);
        }
    }));

    builder
        .setup(move |app| {
            // Only the primary instance should load config and discover agents.
            app.manage(std::sync::Mutex::new(AppState::new()));
            app.manage(UpdateCancelFlag::new(false));

            #[cfg(desktop)]
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_process::init())?;
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_shell::init())?;
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_dialog::init())?;
            // Watch Agent Hub's own small hook-event inbox. No agent session
            // directories are scanned and no processes are polled.
            app.manage(std::sync::Arc::new(
                session_monitor::SessionMonitorService::new(app.handle().clone()),
            ));

            #[cfg(desktop)]
            tray::setup(app)?;

            // macOS uses the overlay title bar (see tauri.conf.json), so the
            // traffic lights stay native. Windows has no equivalent, so drop
            // the native frame and let the toolbar render its own controls.
            if let Some(window) = app.get_webview_window("main") {
                let initial_title = app
                    .try_state::<std::sync::Mutex<crate::state::AppState>>()
                    .and_then(|state| state.lock().ok().map(|s| s.locale.tag().to_string()))
                    .map(|tag| {
                        if tag.to_ascii_lowercase().starts_with("zh") {
                            "智能体中枢"
                        } else {
                            "Agent Hub"
                        }
                    })
                    .unwrap_or("智能体中枢");
                let _ = window.set_title(initial_title);

                #[cfg(target_os = "windows")]
                {
                    let _ = window.set_decorations(false);
                }
                // Tray keeps the process alive after the last UI close; hide
                // main instead of destroying it so Dock / tray can reopen it.
                attach_main_window_lifecycle(&window);
            }

            // The OS queues repeat launches even while setup is running.
            // Dispatch to AppKit only after the original main window is ready.
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                mac_instance::listen(wakeups, move || {
                    let app = handle.clone();
                    handle
                        .run_on_main_thread(move || show_main_window(&app))
                        .is_ok()
                })?;
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_platforms,
            commands::get_supported_agents,
            commands::set_enabled_agents,
            commands::get_platform_skills,
            commands::get_skill_detail,
            commands::open_skill_folder,
            commands::get_sync_targets,
            commands::sync_skill_cmd,
            commands::sync_folder_cmd,
            commands::refresh_platforms,
            commands::refresh_platform_skills,
            commands::get_locale,
            commands::set_locale,
            commands::search_skills,
            commands::search_plugins,
            commands::read_skill_file,
            commands::delete_skill_cmd,
            commands::list_mcp_platforms,
            commands::get_mcp_servers,
            commands::get_mcp_server,
            commands::save_mcp_server_cmd,
            commands::delete_mcp_server_cmd,
            commands::import_mcp_server_cmd,
            commands::list_trash_cmd,
            commands::restore_trash_item_cmd,
            commands::permanently_delete_trash_item_cmd,
            commands::empty_trash_cmd,
            commands::get_app_version,
            commands::download_and_install_update_resumable,
            commands::cancel_update_download,
            commands::list_session_platforms,
            commands::list_sessions,
            commands::list_session_terminals,
            commands::resume_session,
            commands::get_session_resume_preview,
            commands::get_session_messages,
            commands::locate_claude_transcript,
            commands::search_session_messages,
            commands::cancel_session_search,
            commands::get_session_message_stats,
            commands::get_session_stats,
            commands::delete_session,
            commands::delete_sessions,
            commands::export_sessions_html,
            commands::mark_session_monitor_session_read,
            commands::get_codex_session_monitor_snapshot,
            commands::delete_codex_session_monitor_session,
            commands::get_codex_hook_status,
            commands::preview_codex_hook_change,
            commands::apply_codex_hook_change,
            commands::get_claude_session_monitor_snapshot,
            commands::delete_claude_session_monitor_session,
            commands::get_claude_hook_status,
            commands::preview_claude_hook_change,
            commands::apply_claude_hook_change,
            commands::get_cursor_session_monitor_snapshot,
            commands::delete_cursor_session_monitor_session,
            commands::get_cursor_hook_status,
            commands::preview_cursor_hook_change,
            commands::apply_cursor_hook_change,
            commands::get_grok_session_monitor_snapshot,
            commands::delete_grok_session_monitor_session,
            commands::get_grok_hook_status,
            commands::preview_grok_hook_change,
            commands::apply_grok_hook_change,
            commands::get_kimi_session_monitor_snapshot,
            commands::delete_kimi_session_monitor_session,
            commands::get_kimi_hook_status,
            commands::preview_kimi_hook_change,
            commands::apply_kimi_hook_change,
            commands::get_qwen_session_monitor_snapshot,
            commands::delete_qwen_session_monitor_session,
            commands::get_qwen_hook_status,
            commands::preview_qwen_hook_change,
            commands::apply_qwen_hook_change,
            commands::get_zcode_session_monitor_snapshot,
            commands::delete_zcode_session_monitor_session,
            commands::get_zcode_hook_status,
            commands::preview_zcode_hook_change,
            commands::apply_zcode_hook_change,
            commands::get_antigravity_session_monitor_snapshot,
            commands::delete_antigravity_session_monitor_session,
            commands::get_antigravity_hook_status,
            commands::preview_antigravity_hook_change,
            commands::apply_antigravity_hook_change,
            commands::get_kiro_session_monitor_snapshot,
            commands::delete_kiro_session_monitor_session,
            commands::get_kiro_hook_status,
            commands::preview_kiro_hook_change,
            commands::apply_kiro_hook_change,
            commands::get_workbuddy_session_monitor_snapshot,
            commands::delete_workbuddy_session_monitor_session,
            commands::get_workbuddy_hook_status,
            commands::preview_workbuddy_hook_change,
            commands::apply_workbuddy_hook_change,
            commands::get_dsh_session_monitor_snapshot,
            commands::delete_dsh_session_monitor_session,
            commands::get_dsh_hook_status,
            commands::preview_dsh_hook_change,
            commands::apply_dsh_hook_change,
            commands::get_pi_session_monitor_snapshot,
            commands::delete_pi_session_monitor_session,
            commands::get_pi_hook_status,
            commands::preview_pi_hook_change,
            commands::apply_pi_hook_change,
            commands::get_omp_session_monitor_snapshot,
            commands::delete_omp_session_monitor_session,
            commands::get_omp_hook_status,
            commands::preview_omp_hook_change,
            commands::apply_omp_hook_change,
            commands::get_opencode_session_monitor_snapshot,
            commands::delete_opencode_session_monitor_session,
            commands::get_opencode_hook_status,
            commands::preview_opencode_hook_change,
            commands::apply_opencode_hook_change,
            commands::get_dsh_web_status,
            commands::start_dsh_web,
            commands::stop_dsh_web,
            commands::list_available_monitor_agents,
            claude_plugin::list_claude_plugins,
            claude_plugin::set_claude_plugin_enabled,
            commands::get_zcode_plugins,
            commands::get_qwen_plugins,
            commands::locate_monitor_session,
            commands::take_pending_locate_session,
            switch::commands::list_switch_profiles,
            switch::commands::save_current_auth_profile,
            switch::commands::add_auth_profile,
            switch::commands::switch_auth_profile,
            switch::commands::update_auth_profile_note,
            switch::commands::delete_auth_profile,
            switch::commands::get_auth_profile_content,
            switch::commands::update_auth_profile_content,
            switch::commands::clear_active_auth,
            switch::commands::delete_active_auth,
            switch::commands::get_codex_usage,
            switch::commands::get_codex_tray_usage,
            switch::commands::get_usage_provider_availability,
            switch::deepseek::get_deepseek_settings,
            switch::deepseek::get_deepseek_usage,
            switch::monitor_settings::get_usage_monitor_settings,
            switch::monitor_settings::set_usage_refresh_minutes,
            switch::monitor_settings::set_usage_monitor_limit,
            switch::monitor_settings::set_usage_selected_agent,
            switch::monitor_settings::set_usage_agent_listening,
            tray::resize_usage_tray,
            tray::resize_usage_tray_dock,
            tray::close_usage_tray,
            tray::expand_usage_tray,
            tray::collapse_usage_tray,
            tray::set_usage_tray_hovered,
            tray::set_usage_tray_overlay,
            tray::open_usage_tray,
        ])
        .build(tauri::generate_context!())
        .expect("error while building agent-hub")
        .run(move |handle, event| {
            // Tauri spawns the replacement before process exit. Only hand
            // off on the final Exit, never on a cancellable ExitRequested.
            #[cfg(target_os = "macos")]
            if matches!(event, tauri::RunEvent::Exit) {
                if let Some(owner) = instance.take() {
                    if let Err(error) = owner.release() {
                        eprintln!("agent-hub: failed to release instance lock: {error}");
                    }
                }
            }
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                // Dock-icon click. Tray popup / edge strip counts as a
                // "visible window" for hasVisibleWindows, so macOS default
                // reopen is a no-op — always surface main ourselves.
                // Also covers: main was hide-on-close'd, Cmd+H, or destroyed
                // on older builds (recreate path).
                show_main_window(handle);
            }
        });
}
