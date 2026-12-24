use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Html,
    routing::{get, post},
    Json, Router,
};
use erp_core::{
    backup::create_verified_snapshot,
    esp32::Esp32Device,
    printer::{build_escpos_receipt, build_tspl_label},
    CreateOrderRequest, ErpDatabase, Product, StockAdjustRequest, VoidOrderRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use tower_http::cors::CorsLayer;

#[derive(Clone)]
pub struct AppState {
    pub db: ErpDatabase,
    pub backup_dir: String,
    pub ui_dir: String,
    pub shop_name: String,
    pub update_base_url: String,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        // 全云端 UI 托管入口（手机/电脑壳子打开自动拉取最新版，免重新编译）
        .route("/", get(serve_cloud_ui))
        .route("/api/v1/ui/version", get(get_ui_version))
        .route("/api/v1/ui/hot-update", post(hot_update_ui))
        .route("/api/v1/ui/rollback", post(rollback_ui))
        .route("/api/v1/label-templates/compile-tspl", post(compile_label_tspl))
        // 核心业务 API
        .route("/api/v1/health", get(health))
        .route("/api/v1/dashboard", get(dashboard))
        .route("/api/v1/products", get(list_products))
        .route("/api/v1/products/batch", post(batch_import_products))
        .route("/api/v1/inventory/adjust", post(adjust_stock))
        .route("/api/v1/inventory/logs", get(list_stock_logs))
        .route("/api/v1/orders", get(list_orders).post(create_order))
        .route("/api/v1/orders/:order_no/void", post(void_order))
        .route("/api/v1/printers/escpos/:order_no", get(preview_escpos))
        .route("/api/v1/printers/tspl/:sku", get(preview_tspl))
        // 内嵌 ESP32 远程针式打印框架
        .route("/api/v1/esp32/devices", get(list_esp32_devices).post(upsert_esp32_device))
        .route("/api/v1/esp32/heartbeat/:device_id", post(esp32_heartbeat))
        .route("/api/v1/esp32/print/:order_no", post(enqueue_esp32_print))
        .route("/api/v1/esp32/poll/:device_id", get(esp32_poll_job))
        .route("/api/v1/esp32/ack/:job_id", post(esp32_ack_job))
        .route("/api/v1/esp32/jobs", get(list_esp32_jobs))
        .route("/api/v1/printers/esp32/:order_no", post(enqueue_esp32_print))
        // 壳子 OTA 原生更新清单 + 容灾快照 + MCP
        .route("/api/v1/updates/:target/:arch/:current_version", get(check_ota_update))
        .route("/api/v1/backup/snapshot", post(trigger_snapshot))
        .route("/mcp", post(mcp_jsonrpc_handler))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn serve_cloud_ui(State(st): State<AppState>) -> Result<Html<String>, (StatusCode, String)> {
    let idx = PathBuf::from(&st.ui_dir).join("index.html");
    let html = std::fs::read_to_string(&idx)
        .map_err(|_| (StatusCode::NOT_FOUND, "云端尚未上传 ui/index.html，请通过热更新接口上传".into()))?;
    Ok(Html(html))
}

async fn get_ui_version(State(st): State<AppState>) -> Json<Value> {
    let meta_path = PathBuf::from(&st.ui_dir).join("ui_meta.json");
    if let Ok(raw) = std::fs::read_to_string(meta_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            return Json(v);
        }
    }
    Json(json!({ "version": "v1.8.1-bento-pro", "updated_at": "initial", "has_hot_update": false, "hot_update_ready": true }))
}

#[derive(Deserialize)]
struct HotUpdateReq {
    html: String,
    version: Option<String>,
}

/// 一键原子热更新云端界面（先写临时文件再原子替换，并自动保留上一版 .bak 随时可回滚）
async fn hot_update_ui(
    State(st): State<AppState>,
    Json(req): Json<HotUpdateReq>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if !req.html.contains("<html") && !req.html.contains("<!DOCTYPE html") {
        return Err((StatusCode::BAD_REQUEST, "上传内容不是有效的 HTML 界面文件".into()));
    }
    let dir = PathBuf::from(&st.ui_dir);
    let _ = std::fs::create_dir_all(&dir);
    let idx = dir.join("index.html");
    let bak = dir.join("index.html.bak");
    let tmp = dir.join("index.html.tmp");

    if idx.exists() {
        let _ = std::fs::copy(&idx, &bak);
    }
    std::fs::write(&tmp, req.html.as_bytes())
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("写入临时界面失败: {}", e)))?;
    std::fs::rename(&tmp, &idx)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("原子替换界面失败: {}", e)))?;

    let ver = req.version.unwrap_or_else(|| format!("hot-{}", chrono::Utc::now().format("%Y%m%d%H%M%S")));
    let now = chrono::Utc::now().to_rfc3339();
    let meta = json!({ "version": ver, "updated_at": now, "bytes": req.html.len(), "hot_update_ready": true });
    let _ = std::fs::write(dir.join("ui_meta.json"), serde_json::to_string_pretty(&meta).unwrap_or_default());
    Ok(Json(json!({ "updated": true, "meta": meta })))
}

async fn rollback_ui(State(st): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let dir = PathBuf::from(&st.ui_dir);
    let idx = dir.join("index.html");
    let bak = dir.join("index.html.bak");
    if !bak.exists() {
        return Err((StatusCode::NOT_FOUND, "暂无可回滚的上一版界面备份".into()));
    }
    std::fs::copy(&bak, &idx)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("回滚失败: {}", e)))?;
    Ok(Json(json!({ "rolled_back": true })))
}

async fn health(State(st): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "engine": "chunjiang-erp-rust",
        "version": "1.5.0",
        "mcp_ready": true,
        "esp32_embedded": true,
        "hot_ui_enabled": true,
        "ota_update_endpoint": format!("{}/api/v1/updates/{{target}}/{{arch}}/{{current_version}}", st.update_base_url)
    }))
}

async fn dashboard(State(st): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let stats = st.db.dashboard_stats().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!(stats)))
}

async fn list_products(State(st): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let items = st.db.list_products().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "count": items.len(), "items": items })))
}

async fn batch_import_products(State(st): State<AppState>, Json(items): Json<Vec<Product>>) -> Result<Json<Value>, (StatusCode, String)> {
    let count = st.db.upsert_products_batch(items).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "imported": count })))
}

async fn adjust_stock(State(st): State<AppState>, Json(req): Json<StockAdjustRequest>) -> Result<Json<Value>, (StatusCode, String)> {
    let entry = st.db.adjust_stock(req).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!(entry)))
}

async fn list_stock_logs(State(st): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let items = st.db.list_stock_logs(100).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "count": items.len(), "items": items })))
}

async fn list_orders(State(st): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let items = st.db.list_orders(100).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "count": items.len(), "items": items })))
}

async fn create_order(State(st): State<AppState>, Json(req): Json<CreateOrderRequest>) -> Result<Json<Value>, (StatusCode, String)> {
    let rec = st.db.create_order(req).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!(rec)))
}

async fn void_order(State(st): State<AppState>, Path(order_no): Path<String>, Json(req): Json<VoidOrderRequest>) -> Result<Json<Value>, (StatusCode, String)> {
    let rev = st.db.void_order(&order_no, req).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!(rev)))
}

async fn preview_escpos(State(st): State<AppState>, Path(order_no): Path<String>) -> Result<Json<Value>, (StatusCode, String)> {
    let orders = st.db.list_orders(200).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let ord = orders.into_iter().find(|o| o.order_no == order_no).ok_or((StatusCode::NOT_FOUND, "订单不存在".into()))?;
    let raw = build_escpos_receipt(&ord, &st.shop_name);
    Ok(Json(json!({ "order_no": order_no, "byte_len": raw.len(), "bytes": raw })))
}

async fn preview_tspl(State(st): State<AppState>, Path(sku): Path<String>) -> Result<Json<Value>, (StatusCode, String)> {
    let prods = st.db.list_products().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let p = prods.into_iter().find(|x| x.sku == sku).ok_or((StatusCode::NOT_FOUND, "商品不存在".into()))?;
    let cmd = build_tspl_label(&p.sku, &p.name, p.retail_price, &p.unit);
    Ok(Json(json!({ "sku": sku, "tspl": cmd })))
}

async fn list_esp32_devices(State(st): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let devices = st.db.list_esp32_devices().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "count": devices.len(), "devices": devices })))
}

async fn upsert_esp32_device(State(st): State<AppState>, Json(dev): Json<Esp32Device>) -> Result<Json<Value>, (StatusCode, String)> {
    let saved = st.db.upsert_esp32_device(dev).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!(saved)))
}

#[derive(Deserialize)]
struct HeartbeatReq { status: Option<String> }

async fn esp32_heartbeat(State(st): State<AppState>, Path(device_id): Path<String>, Json(body): Json<HeartbeatReq>) -> Result<Json<Value>, (StatusCode, String)> {
    let status = body.status.unwrap_or_else(|| "ONLINE".into());
    st.db.esp32_heartbeat(&device_id, &status).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "ok": true, "device_id": device_id, "status": status })))
}

#[derive(Deserialize)]
struct Esp32PrintReq { device_id: Option<String>, copies: Option<i64> }

async fn enqueue_esp32_print(State(st): State<AppState>, Path(order_no): Path<String>, Json(body): Json<Esp32PrintReq>) -> Result<Json<Value>, (StatusCode, String)> {
    let orders = st.db.list_orders(200).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let ord = orders.into_iter().find(|o| o.order_no == order_no).ok_or((StatusCode::NOT_FOUND, "订单不存在".into()))?;
    let dev = body.device_id.unwrap_or_else(|| "ESP32-WAREHOUSE-01".into());
    let job = st.db.enqueue_esp32_job(&dev, &ord, &st.shop_name, body.copies.unwrap_or(3)).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "queued": true, "job": job })))
}

async fn esp32_poll_job(State(st): State<AppState>, Path(device_id): Path<String>) -> Result<Json<Value>, (StatusCode, String)> {
    let _ = st.db.esp32_heartbeat(&device_id, "ONLINE");
    let job = st.db.poll_next_esp32_job(&device_id).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "has_job": job.is_some(), "job": job })))
}

#[derive(Deserialize)]
struct AckReq { ok: bool }

async fn esp32_ack_job(State(st): State<AppState>, Path(job_id): Path<String>, Json(body): Json<AckReq>) -> Result<Json<Value>, (StatusCode, String)> {
    st.db.ack_esp32_job(&job_id, body.ok).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "acked": true, "job_id": job_id, "ok": body.ok })))
}

async fn list_esp32_jobs(State(st): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let jobs = st.db.list_esp32_jobs(50).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "count": jobs.len(), "jobs": jobs })))
}

async fn check_ota_update(State(st): State<AppState>, Path((target, arch, current_version)): Path<(String, String, String)>) -> Result<Json<Value>, StatusCode> {
    let latest_version = std::env::var("ERP_LATEST_VERSION").unwrap_or_else(|_| "1.5.0".into());
    if latest_version == current_version { return Err(StatusCode::NO_CONTENT); }
    let download_url = std::env::var("ERP_UPDATE_DOWNLOAD_URL").unwrap_or_else(|_| format!("{}/releases/chunjiang-erp_{}_{}_{}.msi.zip", st.update_base_url, latest_version, target, arch));
    Ok(Json(json!({ "version": latest_version, "notes": "春江纸品例行更新", "pub_date": chrono::Utc::now().to_rfc3339(), "url": download_url, "signature": std::env::var("ERP_UPDATE_SIGNATURE").unwrap_or_default() })))
}

async fn trigger_snapshot(State(st): State<AppState>) -> Result<Json<Value>, (StatusCode, String)> {
    let rep = create_verified_snapshot(&st.db, &st.backup_dir).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!(rep)))
}

#[derive(Deserialize)]
struct McpRequest { id: Value, method: String, params: Option<Value> }
#[derive(Serialize)]
struct McpResponse { jsonrpc: &'static str, id: Value, result: Value }

async fn mcp_jsonrpc_handler(State(st): State<AppState>, Json(req): Json<McpRequest>) -> Json<McpResponse> {
    let result = match req.method.as_str() {
        "tools/list" => json!({
            "tools": [
                { "name": "erp_dashboard", "description": "获取今日营收、库存预警与同步状态" },
                { "name": "erp_list_products", "description": "列出全部商品与库存" },
                { "name": "erp_esp32_devices", "description": "查看仓库 ESP32 远程针式打印机状态" },
                { "name": "erp_backup_snapshot", "description": "立即执行数据库校验快照备份" }
            ]
        }),
        "tools/call" => {
            let name = req.params.as_ref().and_then(|p| p.get("name")).and_then(|v| v.as_str()).unwrap_or("");
            match name {
                "erp_dashboard" => json!(st.db.dashboard_stats().ok()),
                "erp_list_products" => json!(st.db.list_products().ok()),
                "erp_esp32_devices" => json!(st.db.list_esp32_devices().ok()),
                "erp_backup_snapshot" => json!(create_verified_snapshot(&st.db, &st.backup_dir).ok()),
                _ => json!({ "error": format!("未知工具: {}", name) }),
            }
        }
        _ => json!({ "error": "unsupported_method" }),
    };
    Json(McpResponse { jsonrpc: "2.0", id: req.id, result })
}

async fn compile_label_tspl(
    Json(req): Json<erp_core::label_studio::CompileTsplRequest>,
) -> Json<erp_core::label_studio::CompileTsplResponse> {
    Json(erp_core::label_studio::compile_template_to_tspl(&req))
}
