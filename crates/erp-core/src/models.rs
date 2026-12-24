use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Product {
    pub sku: String,
    pub name: String,
    pub category: String,
    pub unit: String,
    pub wholesale_price: f64,
    pub retail_price: f64,
    pub stock: i64,
    pub min_stock: i64,
    pub main_image: Option<String>,
    pub detail_images: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderItem {
    pub sku: String,
    pub name: String,
    pub unit: String,
    pub qty: i64,
    pub unit_price: f64,
    pub subtotal: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateOrderRequest {
    pub idempotency_key: String,
    pub customer_name: String,
    pub customer_category: Option<String>, // "批发大客户" | "经销商" | "老客户" | "档口散客"
    pub operator: Option<String>,          // 开单人（如 "店老板"）
    pub payment_status: Option<String>,    // "已结清" | "挂账待收"
    pub price_tier: String,                // "wholesale" | "retail"
    pub discount_rate: f64,
    pub round_off: f64,
    pub items: Vec<OrderItem>,
    pub note: Option<String>,
    pub source: Option<String>,            // "desktop" | "android" | "ai_voice" | "python_agent"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderRecord {
    /// 自动规则：CJZP + YYYYMMDD + 3位日流水号（例：CJZP20261223001）
    pub order_no: String,
    pub idempotency_key: String,
    pub customer_name: String,
    pub customer_category: String,
    pub operator: String,
    pub payment_status: String,
    pub price_tier: String,
    pub raw_total: f64,
    pub discount_rate: f64,
    pub round_off: f64,
    pub final_amount: f64,
    pub status: String, // "ACTIVE" | "VOIDED" | "VOID_REVERSAL"
    pub ref_order_no: Option<String>,
    pub items: Vec<OrderItem>,
    pub note: String,
    pub source: String,
    pub sync_state: String,
    pub created_at: String, // 精确到秒 YYYY-MM-DD HH:MM:SS
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoidOrderRequest {
    pub reason: String,
    pub operator: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockAdjustRequest {
    pub sku: String,
    pub delta: i64,
    pub reason: String,
    pub operator: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StockLogEntry {
    pub id: i64,
    pub sku: String,
    pub product_name: String,
    pub delta: i64,
    pub after_stock: i64,
    pub reason: String,
    pub operator: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardStats {
    pub today_revenue: f64,
    pub today_order_count: i64,
    pub pending_sync_count: i64,
    pub total_skus: i64,
    pub low_stock_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotReport {
    pub snapshot_path: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub created_at: String,
}
