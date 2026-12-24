use erp_core::ErpDatabase;
use erp_server::{build_router, AppState};
use std::net::SocketAddr;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }

    builder
        .setup(|app| {
            let data_dir = app.path().app_data_dir().unwrap_or_else(|_| std::path::PathBuf::from("./data"));
            let db_path = data_dir.join("chunjiang_erp.db");
            let backup_dir = data_dir.join("backups").to_string_lossy().to_string();
            let ui_dir = data_dir.join("cached_ui").to_string_lossy().to_string();
            let db = ErpDatabase::open(&db_path).expect("初始化本地数据库失败");

            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().unwrap();
                rt.block_on(async move {
                    let state = AppState {
                        db,
                        backup_dir,
                        ui_dir,
                        shop_name: "春江纸品".into(),
                        update_base_url: std::env::var("ERP_UPDATE_BASE_URL")
                            .unwrap_or_else(|_| "https://your-cloud-server.example.com".into()),
                    };
                    let app = build_router(state);
                    let addr = SocketAddr::from(([127, 0, 0, 1], 8787));
                    if let Ok(listener) = tokio::net::TcpListener::bind(addr).await {
                        let _ = axum::serve(listener, app).await;
                    }
                });
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("启动春江纸品客户端失败");
}
