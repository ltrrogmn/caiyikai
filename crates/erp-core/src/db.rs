use crate::models::*;
use chrono::Local;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::{Arc, Mutex};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ErpError {
    #[error("数据库错误: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("序列化错误: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("业务校验失败: {0}")]
    Validation(String),
    #[error("记录不存在: {0}")]
    NotFound(String),
}

#[derive(Clone)]
pub struct ErpDatabase {
    conn: Arc<Mutex<Connection>>,
    db_path: String,
}

impl ErpDatabase {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, ErpError> {
        let path_str = path.as_ref().to_string_lossy().to_string();
        if let Some(parent) = path.as_ref().parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = FULL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;
            ",
        )?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: path_str,
        };
        db.init_schema()?;
        db.init_esp32_schema()?;
        db.seed_defaults_if_empty()?;
        Ok(db)
    }

    pub(crate) fn conn_lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap()
    }

    pub fn db_path(&self) -> &str {
        &self.db_path
    }

    fn init_schema(&self) -> Result<(), ErpError> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS products (
                sku TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                category TEXT NOT NULL,
                unit TEXT NOT NULL,
                wholesale_price REAL NOT NULL,
                retail_price REAL NOT NULL,
                stock INTEGER NOT NULL DEFAULT 0,
                min_stock INTEGER NOT NULL DEFAULT 50,
                main_image TEXT,
                detail_images_json TEXT NOT NULL DEFAULT '[]',
                updated_at TEXT NOT NULL
            );

            -- 每日流水号序列表：生成 CJZP + YYYYMMDD + 3位流水号 (001~999)
            CREATE TABLE IF NOT EXISTS daily_order_seq (
                date_key TEXT PRIMARY KEY,
                seq INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS orders (
                order_no TEXT PRIMARY KEY,
                idempotency_key TEXT UNIQUE NOT NULL,
                customer_name TEXT NOT NULL,
                customer_category TEXT NOT NULL DEFAULT '档口散客',
                operator TEXT NOT NULL DEFAULT '店老板',
                payment_status TEXT NOT NULL DEFAULT '已结清',
                price_tier TEXT NOT NULL,
                raw_total REAL NOT NULL,
                discount_rate REAL NOT NULL,
                round_off REAL NOT NULL,
                final_amount REAL NOT NULL,
                status TEXT NOT NULL,
                ref_order_no TEXT,
                items_json TEXT NOT NULL,
                note TEXT NOT NULL DEFAULT '',
                source TEXT NOT NULL DEFAULT 'desktop',
                sync_state TEXT NOT NULL DEFAULT 'PENDING_CLOUD',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS stock_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                sku TEXT NOT NULL,
                product_name TEXT NOT NULL,
                delta INTEGER NOT NULL,
                after_stock INTEGER NOT NULL,
                reason TEXT NOT NULL,
                operator TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS sync_outbox (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                entity_type TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                retry_count INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'PENDING',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS audit_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                actor TEXT NOT NULL,
                action TEXT NOT NULL,
                detail TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            ",
        )?;
        Ok(())
    }

    fn seed_defaults_if_empty(&self) -> Result<(), ErpError> {
        let count: i64 = {
            let conn = self.conn.lock().unwrap();
            conn.query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))?
        };
        if count > 0 {
            return Ok(());
        }
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let presets = vec![
            ("CL-180-BF", "1.8米黑粉春联", "春联", "副", 12.0, 18.0, 620, 100),
            ("CL-220-QC", "2.2米七彩金春联", "春联", "副", 18.0, 26.0, 410, 80),
            ("FZ-SY-JC", "双鱼金葱福字贴", "福字", "张", 3.5, 6.0, 2400, 300),
            ("LSF-KT-01", "卡通利是封", "利是封", "包", 5.0, 8.0, 1500, 200),
            ("BJ-ZCM-TY", "太阳能招财猫", "摆件", "个", 28.0, 42.0, 42, 50),
            ("BJ-CS-3H", "三连盒财神摆件", "摆件", "套", 35.0, 52.0, 96, 40),
            ("ZGJ-ZR-L", "大号植绒中国结", "摆件", "个", 25.0, 38.0, 310, 60),
        ];
        let conn = self.conn.lock().unwrap();
        for (sku, name, cat, unit, wp, rp, stock, min_s) in presets {
            conn.execute(
                "INSERT INTO products (sku, name, category, unit, wholesale_price, retail_price, stock, min_stock, main_image, detail_images_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, '[]', ?9)",
                params![sku, name, cat, unit, wp, rp, stock, min_s, now],
            )?;
        }
        Ok(())
    }

    pub fn list_products(&self) -> Result<Vec<Product>, ErpError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT sku, name, category, unit, wholesale_price, retail_price, stock, min_stock, main_image, detail_images_json, updated_at
             FROM products ORDER BY category, sku",
        )?;
        let rows = stmt.query_map([], |row| {
            let imgs_str: String = row.get(9)?;
            let detail_images: Vec<String> = serde_json::from_str(&imgs_str).unwrap_or_default();
            Ok(Product {
                sku: row.get(0)?,
                name: row.get(1)?,
                category: row.get(2)?,
                unit: row.get(3)?,
                wholesale_price: row.get(4)?,
                retail_price: row.get(5)?,
                stock: row.get(6)?,
                min_stock: row.get(7)?,
                main_image: row.get(8)?,
                detail_images,
                updated_at: row.get(10)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_products_batch(&self, items: Vec<Product>) -> Result<usize, ErpError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let mut count = 0;
        for p in items {
            let detail_json = serde_json::to_string(&p.detail_images)?;
            let min_s = if p.min_stock <= 0 { 50 } else { p.min_stock };
            tx.execute(
                "INSERT INTO products (sku, name, category, unit, wholesale_price, retail_price, stock, min_stock, main_image, detail_images_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(sku) DO UPDATE SET
                   name=excluded.name,
                   category=excluded.category,
                   unit=excluded.unit,
                   wholesale_price=excluded.wholesale_price,
                   retail_price=excluded.retail_price,
                   stock=excluded.stock,
                   min_stock=excluded.min_stock,
                   main_image=COALESCE(excluded.main_image, products.main_image),
                   detail_images_json=excluded.detail_images_json,
                   updated_at=excluded.updated_at",
                params![p.sku, p.name, p.category, p.unit, p.wholesale_price, p.retail_price, p.stock, min_s, p.main_image, detail_json, now],
            )?;
            count += 1;
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn adjust_stock(&self, req: StockAdjustRequest) -> Result<StockLogEntry, ErpError> {
        let mut conn = self.conn.lock().unwrap();
        let (name, current): (String, i64) = conn
            .query_row("SELECT name, stock FROM products WHERE sku = ?1", params![req.sku], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .ok_or_else(|| ErpError::NotFound(format!("商品 {} 不存在", req.sku)))?;

        let after_stock = current + req.delta;
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let op = req.operator.unwrap_or_else(|| "店老板".into());

        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE products SET stock = ?1, updated_at = ?2 WHERE sku = ?3",
            params![after_stock, now, req.sku],
        )?;
        tx.execute(
            "INSERT INTO stock_logs (sku, product_name, delta, after_stock, reason, operator, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![req.sku, name, req.delta, after_stock, req.reason, op, now],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;

        Ok(StockLogEntry {
            id,
            sku: req.sku,
            product_name: name,
            delta: req.delta,
            after_stock,
            reason: req.reason,
            operator: op,
            created_at: now,
        })
    }

    pub fn list_stock_logs(&self, limit: i64) -> Result<Vec<StockLogEntry>, ErpError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, sku, product_name, delta, after_stock, reason, operator, created_at
             FROM stock_logs ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(StockLogEntry {
                id: r.get(0)?,
                sku: r.get(1)?,
                product_name: r.get(2)?,
                delta: r.get(3)?,
                after_stock: r.get(4)?,
                reason: r.get(5)?,
                operator: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 幂等开单：按 CJZP + YYYYMMDD + 3位流水号（如 CJZP20261223001）自动顺序编号
    pub fn create_order(&self, req: CreateOrderRequest) -> Result<OrderRecord, ErpError> {
        if req.items.is_empty() {
            return Err(ErpError::Validation("订单明细不能为空".into()));
        }
        let mut conn = self.conn.lock().unwrap();
        let existing: Option<OrderRecord> = conn
            .query_row(
                "SELECT order_no, idempotency_key, customer_name, customer_category, operator, payment_status, price_tier, raw_total, discount_rate, round_off, final_amount, status, ref_order_no, items_json, note, source, sync_state, created_at
                 FROM orders WHERE idempotency_key = ?1",
                params![req.idempotency_key],
                Self::map_order_row,
            )
            .optional()?;
        if let Some(ord) = existing {
            return Ok(ord);
        }

        let now = Local::now();
        let date_key = now.format("%Y%m%d").to_string();
        let created_at = now.format("%Y-%m-%d %H:%M:%S").to_string();

        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO daily_order_seq (date_key, seq) VALUES (?1, 1)
             ON CONFLICT(date_key) DO UPDATE SET seq = seq + 1",
            params![date_key],
        )?;
        let seq: i64 = tx.query_row(
            "SELECT seq FROM daily_order_seq WHERE date_key = ?1",
            params![date_key],
            |r| r.get(0),
        )?;
        let order_no = format!("CJZP{}{:03}", date_key, seq);

        let raw_total: f64 = req.items.iter().map(|i| i.unit_price * (i.qty as f64)).sum();
        let discount = if req.discount_rate <= 0.0 || req.discount_rate > 1.0 { 1.0 } else { req.discount_rate };
        let final_amount = (((raw_total * discount) - req.round_off).max(0.0) * 100.0).round() / 100.0;
        let items_json = serde_json::to_string(&req.items)?;
        let customer_category = req.customer_category.unwrap_or_else(|| "档口散客".into());
        let operator = req.operator.unwrap_or_else(|| "店老板".into());
        let payment_status = req.payment_status.unwrap_or_else(|| "已结清".into());
        let source = req.source.unwrap_or_else(|| "desktop".into());
        let note = req.note.unwrap_or_default();

        for item in &req.items {
            tx.execute(
                "UPDATE products SET stock = stock - ?1, updated_at = ?2 WHERE sku = ?3",
                params![item.qty, created_at, item.sku],
            )?;
            let after: i64 = tx
                .query_row("SELECT stock FROM products WHERE sku = ?1", params![item.sku], |r| r.get(0))
                .unwrap_or(0);
            tx.execute(
                "INSERT INTO stock_logs (sku, product_name, delta, after_stock, reason, operator, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![item.sku, item.name, -item.qty, after, format!("销售出库 {}", order_no), operator, created_at],
            )?;
        }

        tx.execute(
            "INSERT INTO orders (order_no, idempotency_key, customer_name, customer_category, operator, payment_status, price_tier, raw_total, discount_rate, round_off, final_amount, status, ref_order_no, items_json, note, source, sync_state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'ACTIVE', NULL, ?12, ?13, ?14, 'PENDING_CLOUD', ?15)",
            params![
                order_no, req.idempotency_key, req.customer_name, customer_category, operator,
                payment_status, req.price_tier, raw_total, discount, req.round_off, final_amount,
                items_json, note, source, created_at
            ],
        )?;

        let record = OrderRecord {
            order_no: order_no.clone(),
            idempotency_key: req.idempotency_key,
            customer_name: req.customer_name,
            customer_category,
            operator,
            payment_status,
            price_tier: req.price_tier,
            raw_total,
            discount_rate: discount,
            round_off: req.round_off,
            final_amount,
            status: "ACTIVE".into(),
            ref_order_no: None,
            items: req.items,
            note,
            source,
            sync_state: "PENDING_CLOUD".into(),
            created_at: created_at.clone(),
        };

        let outbox_payload = serde_json::to_string(&record)?;
        tx.execute(
            "INSERT INTO sync_outbox (entity_type, entity_id, payload_json, status, created_at)
             VALUES ('ORDER', ?1, ?2, 'PENDING', ?3)",
            params![order_no, outbox_payload, created_at],
        )?;
        tx.commit()?;
        Ok(record)
    }

    pub fn void_order(&self, order_no: &str, req: VoidOrderRequest) -> Result<OrderRecord, ErpError> {
        let mut conn = self.conn.lock().unwrap();
        let orig: OrderRecord = conn
            .query_row(
                "SELECT order_no, idempotency_key, customer_name, customer_category, operator, payment_status, price_tier, raw_total, discount_rate, round_off, final_amount, status, ref_order_no, items_json, note, source, sync_state, created_at
                 FROM orders WHERE order_no = ?1",
                params![order_no],
                Self::map_order_row,
            )
            .optional()?
            .ok_or_else(|| ErpError::NotFound(format!("订单 {} 不存在", order_no)))?;

        if orig.status != "ACTIVE" {
            return Err(ErpError::Validation("该订单已红冲或不可重复冲销".into()));
        }

        let created_at = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let rev_no = format!("{}-REV", orig.order_no);
        let rev_idem = format!("void-{}", orig.idempotency_key);
        let op = req.operator.unwrap_or_else(|| "店老板".into());
        let note = format!("红冲原因: {} (操作人: {})", req.reason, op);

        let tx = conn.transaction()?;
        tx.execute("UPDATE orders SET status = 'VOIDED', payment_status = '已红冲' WHERE order_no = ?1", params![orig.order_no])?;
        for item in &orig.items {
            tx.execute("UPDATE products SET stock = stock + ?1, updated_at = ?2 WHERE sku = ?3", params![item.qty, created_at, item.sku])?;
            let after: i64 = tx.query_row("SELECT stock FROM products WHERE sku = ?1", params![item.sku], |r| r.get(0)).unwrap_or(0);
            tx.execute(
                "INSERT INTO stock_logs (sku, product_name, delta, after_stock, reason, operator, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![item.sku, item.name, item.qty, after, format!("红冲回库 {}", orig.order_no), op, created_at],
            )?;
        }
        let items_json = serde_json::to_string(&orig.items)?;
        tx.execute(
            "INSERT INTO orders (order_no, idempotency_key, customer_name, customer_category, operator, payment_status, price_tier, raw_total, discount_rate, round_off, final_amount, status, ref_order_no, items_json, note, source, sync_state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '已红冲', ?6, ?7, ?8, ?9, ?10, 'VOID_REVERSAL', ?11, ?12, ?13, 'red_ink_void', 'PENDING_CLOUD', ?14)",
            params![
                rev_no, rev_idem, orig.customer_name, orig.customer_category, op, orig.price_tier,
                -orig.raw_total, orig.discount_rate, -orig.round_off, -orig.final_amount,
                orig.order_no, items_json, note, created_at
            ],
        )?;
        tx.commit()?;

        Ok(OrderRecord {
            order_no: rev_no,
            idempotency_key: rev_idem,
            customer_name: orig.customer_name,
            customer_category: orig.customer_category,
            operator: op,
            payment_status: "已红冲".into(),
            price_tier: orig.price_tier,
            raw_total: -orig.raw_total,
            discount_rate: orig.discount_rate,
            round_off: -orig.round_off,
            final_amount: -orig.final_amount,
            status: "VOID_REVERSAL".into(),
            ref_order_no: Some(orig.order_no),
            items: orig.items,
            note,
            source: "red_ink_void".into(),
            sync_state: "PENDING_CLOUD".into(),
            created_at,
        })
    }

    pub fn list_orders(&self, limit: i64) -> Result<Vec<OrderRecord>, ErpError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT order_no, idempotency_key, customer_name, customer_category, operator, payment_status, price_tier, raw_total, discount_rate, round_off, final_amount, status, ref_order_no, items_json, note, source, sync_state, created_at
             FROM orders ORDER BY created_at DESC, order_no DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], Self::map_order_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn dashboard_stats(&self) -> Result<DashboardStats, ErpError> {
        let conn = self.conn.lock().unwrap();
        let today_revenue: f64 = conn.query_row(
            "SELECT COALESCE(SUM(final_amount), 0.0) FROM orders WHERE status IN ('ACTIVE', 'VOID_REVERSAL')",
            [],
            |r| r.get(0),
        )?;
        let today_order_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM orders WHERE status = 'ACTIVE'",
            [],
            |r| r.get(0),
        )?;
        let pending_sync_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sync_outbox WHERE status = 'PENDING'",
            [],
            |r| r.get(0),
        )?;
        let total_skus: i64 = conn.query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))?;
        let low_stock_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM products WHERE stock < min_stock",
            [],
            |r| r.get(0),
        )?;
        Ok(DashboardStats {
            today_revenue,
            today_order_count,
            pending_sync_count,
            total_skus,
            low_stock_count,
        })
    }

    fn map_order_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OrderRecord> {
        let items_json: String = row.get(13)?;
        let items: Vec<OrderItem> = serde_json::from_str(&items_json).unwrap_or_default();
        Ok(OrderRecord {
            order_no: row.get(0)?,
            idempotency_key: row.get(1)?,
            customer_name: row.get(2)?,
            customer_category: row.get(3)?,
            operator: row.get(4)?,
            payment_status: row.get(5)?,
            price_tier: row.get(6)?,
            raw_total: row.get(7)?,
            discount_rate: row.get(8)?,
            round_off: row.get(9)?,
            final_amount: row.get(10)?,
            status: row.get(11)?,
            ref_order_no: row.get(12)?,
            items,
            note: row.get(14)?,
            source: row.get(15)?,
            sync_state: row.get(16)?,
            created_at: row.get(17)?,
        })
    }
}
