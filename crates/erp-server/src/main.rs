use erp_core::ErpDatabase;
use erp_server::{build_router, AppState};
use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    let db_path = std::env::var("ERP_DB_PATH").unwrap_or_else(|_| "./data/chunjiang_erp.db".into());
    let backup_dir = std::env::var("ERP_BACKUP_DIR").unwrap_or_else(|_| "./data/backups".into());
    let ui_dir = std::env::var("ERP_UI_DIR").unwrap_or_else(|_| "./ui".into());
    let update_base_url = std::env::var("ERP_UPDATE_BASE_URL").unwrap_or_else(|_| "https://your-cloud-server.example.com".into());
    let port: u16 = std::env::var("ERP_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(8787);

    let db = ErpDatabase::open(&db_path).expect("初始化数据库失败");
    let state = AppState { db, backup_dir, ui_dir, shop_name: "春江纸品".into(), update_base_url };
    let app = build_router(state);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    println!("春江纸品云端核心服务已启动: http://{}", addr);
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
