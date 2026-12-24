//! PDF Studio desktop application (Tauri 2).

mod availability;
mod commands;
mod commit;
#[cfg(feature = "e2e")]
mod e2e;
mod error;
mod grants;
mod jobs;
#[cfg(test)]
mod pipeline_tests;
mod state;
mod storage;
mod tools;
mod updates;

use std::sync::Arc;

use tauri::{DragDropEvent, Emitter, Manager, WindowEvent};

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .with_target(false)
        .init();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // Command-line paths from a second instance are ignored (no implicit grants).
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .setup(|app| {
            let resolver = app.path();
            let data = resolver.app_local_data_dir()?;
            let cache = resolver.app_cache_dir()?;
            let resources = resolver.resource_dir()?.join("resources");
            let paths = state::AppPaths { jobs: data.join("jobs"), data, cache, resources };
            let st =
                state::AppState::new(paths).map_err(|e| Box::new(std::io::Error::other(e.code.clone())) as Box<dyn std::error::Error>)?;
            app.manage(Arc::new(st));
            Ok(())
        })
        .on_window_event(|window, event| {
            // Native drop handler: dropped paths become read grants (trusted source).
            if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
                let app = window.app_handle();
                let st = commands::app_handle_state(app);
                let files: Vec<_> = paths.iter().filter(|p| p.is_file()).cloned().collect();
                match commands::grant_paths(&st, &files) {
                    Ok(refs) => {
                        let _ = window.emit("files-dropped", refs);
                    }
                    Err(e) => {
                        let _ = window.emit("files-drop-error", e);
                    }
                }
            }
        });
    #[cfg(feature = "e2e")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        commands::select_input_files,
        commands::select_output_file,
        commands::select_output_folder,
        commands::release_file_grant,
        commands::refresh_file_grant,
        commands::get_pdf_info,
        commands::get_pdf_thumbnail,
        commands::read_granted_file,
        commands::get_form_fields,
        commands::compare_pdfs,
        commands::verify_signatures,
        commands::list_text_runs,
        commands::list_tables,
        commands::start_job,
        commands::get_job,
        commands::list_jobs,
        commands::cancel_job,
        commands::get_retry_request,
        commands::open_result,
        commands::reveal_result,
        commands::grant_result,
        commands::list_engines,
        commands::tool_availability,
        commands::choose_engine_path,
        commands::engine_install_plans,
        commands::install_engine,
        commands::cancel_engine_install,
        commands::remove_engine,
        commands::get_settings,
        commands::update_settings,
        commands::choose_default_output_folder,
        commands::clear_cache,
        commands::list_history,
        commands::clear_history,
        commands::open_history_output,
        commands::list_recent_files,
        commands::open_recent_file,
        commands::clear_recent_files,
        commands::list_favorites,
        commands::set_favorites,
        commands::get_app_info,
        commands::open_external_url,
        updates::check_update,
        updates::install_update,
        updates::cancel_update,
        e2e::e2e_drop_files,
        e2e::e2e_next_output,
        e2e::e2e_next_folder,
        e2e::e2e_next_input,
    ]);
    #[cfg(not(feature = "e2e"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        commands::select_input_files,
        commands::select_output_file,
        commands::select_output_folder,
        commands::release_file_grant,
        commands::refresh_file_grant,
        commands::get_pdf_info,
        commands::get_pdf_thumbnail,
        commands::read_granted_file,
        commands::get_form_fields,
        commands::compare_pdfs,
        commands::verify_signatures,
        commands::list_text_runs,
        commands::list_tables,
        commands::start_job,
        commands::get_job,
        commands::list_jobs,
        commands::cancel_job,
        commands::get_retry_request,
        commands::open_result,
        commands::reveal_result,
        commands::grant_result,
        commands::list_engines,
        commands::tool_availability,
        commands::choose_engine_path,
        commands::engine_install_plans,
        commands::install_engine,
        commands::cancel_engine_install,
        commands::remove_engine,
        commands::get_settings,
        commands::update_settings,
        commands::choose_default_output_folder,
        commands::clear_cache,
        commands::list_history,
        commands::clear_history,
        commands::open_history_output,
        commands::list_recent_files,
        commands::open_recent_file,
        commands::clear_recent_files,
        commands::list_favorites,
        commands::set_favorites,
        commands::get_app_info,
        commands::open_external_url,
        updates::check_update,
        updates::install_update,
        updates::cancel_update,
    ]);
    builder.run(tauri::generate_context!()).expect("error while running PDF Studio");
}
