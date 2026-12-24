use crate::db::{ErpDatabase, ErpError};
use crate::models::OrderRecord;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Esp32Device {
    pub device_id: String,
    pub name: String,
    pub mode: String, // "CLOUD_POLL" (免公网IP穿透) | "LAN_PUSH"
    pub lan_url: Option<String>,
    pub auth_token: String,
    pub copies: i64,
    pub status: String, // "ONLINE" | "OFFLINE" | "PAPER_OUT"
    pub last_heartbeat: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Esp32PrintJob {
    pub job_id: String,
    pub device_id: String,
    pub order_no: String,
    pub copies: i64,
    pub escp_base64: String,
    pub plain_preview: String,
    pub status: String, // "QUEUED" | "DISPATCHED" | "PRINTED" | "FAILED"
    pub created_at: String,
}

/// 生成标准 Epson/OKI 针式打印机 ESC/P 控制指令流（三联无碳复写纸专用）
pub fn encode_escp_dotmatrix(order: &OrderRecord, shop_name: &str, copies: i64) -> (Vec<u8>, String) {
    let mut raw: Vec<u8> = Vec::new();
    let mut preview = String::new();

    // ESC @ 初始化针式打印机
    raw.extend_from_slice(&[0x1B, 0x40]);
    // 设置 1/6 英寸行距 (ESC 2)
    raw.extend_from_slice(&[0x1B, 0x32]);

    let header = format!(
        "================ {} · 送货单（{}联针打） ================\r\n",
        shop_name, copies
    );
    let meta = format!(
        "单号: {}    客户: {}    时间: {}\r\n",
        order.order_no,
        order.customer_name,
        order.created_at.chars().take(19).collect::<String>()
    );
    let sep = "----------------------------------------------------------------\r\n";
    let cols = "品名                        数量      单价        小计\r\n";

    for part in [&header, &meta, sep, cols, sep] {
        raw.extend_from_slice(part.as_bytes());
        preview.push_str(part);
    }

    for item in &order.items {
        let line = format!(
            "{:<24} {:>5}{}  {:>8.2}  {:>10.2}\r\n",
            item.name, item.qty, item.unit, item.unit_price, item.subtotal
        );
        raw.extend_from_slice(line.as_bytes());
        preview.push_str(&line);
    }

    let footer = format!(
        "{}抹零优惠: -{:.2}    实收合计: RMB {:.2}\r\n签收人: ________________      发货仓: 春江总仓\r\n",
        sep, order.round_off, order.final_amount
    );
    raw.extend_from_slice(footer.as_bytes());
    preview.push_str(&footer);

    // FF (0x0C) 换页并自动走纸到撕纸位
    raw.push(0x0C);

    (raw, preview)
}

impl ErpDatabase {
    pub fn init_esp32_schema(&self) -> Result<(), ErpError> {
        let conn = self.conn_lock();
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS esp32_devices (
                device_id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                mode TEXT NOT NULL DEFAULT 'CLOUD_POLL',
                lan_url TEXT,
                auth_token TEXT NOT NULL,
                copies INTEGER NOT NULL DEFAULT 3,
                status TEXT NOT NULL DEFAULT 'OFFLINE',
                last_heartbeat TEXT
            );

            CREATE TABLE IF NOT EXISTS esp32_print_jobs (
                job_id TEXT PRIMARY KEY,
                device_id TEXT NOT NULL,
                order_no TEXT NOT NULL,
                copies INTEGER NOT NULL DEFAULT 3,
                escp_base64 TEXT NOT NULL,
                plain_preview TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'QUEUED',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS app_update_config (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                update_endpoint TEXT NOT NULL,
                channel TEXT NOT NULL DEFAULT 'stable',
                auto_check INTEGER NOT NULL DEFAULT 1,
                latest_version TEXT NOT NULL DEFAULT '1.0.0',
                download_url TEXT NOT NULL DEFAULT '',
                signature TEXT NOT NULL DEFAULT '',
                notes TEXT NOT NULL DEFAULT '春江进销存 v1.0.0 正式版'
            );
            ",
        )?;

        // 预置默认仓库 ESP32 模组与在线更新预留配置
        conn.execute(
            "INSERT OR IGNORE INTO esp32_devices (device_id, name, mode, lan_url, auth_token, copies, status, last_heartbeat)
             VALUES ('ESP32-WAREHOUSE-01', '仓库一号三联针式打印机', 'CLOUD_POLL', 'http://192.168.1.188/print', 'cj-esp32-secret', 3, 'ONLINE', ?1)",
            params![Utc::now().to_rfc3339()],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO app_update_config (id, update_endpoint, channel, auto_check, latest_version, download_url, signature, notes)
             VALUES (1, 'https://your-cloud-server.example.com/api/v1/updates/{{target}}/{{arch}}/{{current_version}}', 'stable', 1, '1.0.0', '', '', '已预留在线更新通道，部署云端域名后即可全端一键热更新')",
            [],
        )?;
        Ok(())
    }

    pub fn list_esp32_devices(&self) -> Result<Vec<Esp32Device>, ErpError> {
        let conn = self.conn_lock();
        let mut stmt = conn.prepare(
            "SELECT device_id, name, mode, lan_url, auth_token, copies, status, last_heartbeat FROM esp32_devices ORDER BY device_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Esp32Device {
                device_id: r.get(0)?,
                name: r.get(1)?,
                mode: r.get(2)?,
                lan_url: r.get(3)?,
                auth_token: r.get(4)?,
                copies: r.get(5)?,
                status: r.get(6)?,
                last_heartbeat: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_esp32_device(&self, dev: Esp32Device) -> Result<Esp32Device, ErpError> {
        let conn = self.conn_lock();
        conn.execute(
            "INSERT INTO esp32_devices (device_id, name, mode, lan_url, auth_token, copies, status, last_heartbeat)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(device_id) DO UPDATE SET
               name=excluded.name,
               mode=excluded.mode,
               lan_url=excluded.lan_url,
               auth_token=excluded.auth_token,
               copies=excluded.copies",
            params![
                dev.device_id,
                dev.name,
                dev.mode,
                dev.lan_url,
                dev.auth_token,
                dev.copies,
                dev.status,
                dev.last_heartbeat
            ],
        )?;
        Ok(dev)
    }

    pub fn esp32_heartbeat(&self, device_id: &str, status: &str) -> Result<(), ErpError> {
        let conn = self.conn_lock();
        conn.execute(
            "UPDATE esp32_devices SET status = ?1, last_heartbeat = ?2 WHERE device_id = ?3",
            params![status, Utc::now().to_rfc3339(), device_id],
        )?;
        Ok(())
    }

    pub fn enqueue_esp32_job(
        &self,
        device_id: &str,
        order: &OrderRecord,
        shop_name: &str,
        copies: i64,
    ) -> Result<Esp32PrintJob, ErpError> {
        let (raw, preview) = encode_escp_dotmatrix(order, shop_name, copies);
        let job = Esp32PrintJob {
            job_id: format!("JOB-{}", &Uuid::new_v4().to_string()[..8].to_uppercase()),
            device_id: device_id.to_string(),
            order_no: order.order_no.clone(),
            copies,
            escp_base64: B64.encode(raw),
            plain_preview: preview,
            status: "QUEUED".into(),
            created_at: Utc::now().to_rfc3339(),
        };
        let conn = self.conn_lock();
        conn.execute(
            "INSERT INTO esp32_print_jobs (job_id, device_id, order_no, copies, escp_base64, plain_preview, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                job.job_id,
                job.device_id,
                job.order_no,
                job.copies,
                job.escp_base64,
                job.plain_preview,
                job.status,
                job.created_at
            ],
        )?;
        Ok(job)
    }

    /// 供仓库 ESP32 模组主动拉取待打印任务（无需公网固定 IP / 路由器端口映射）
    pub fn poll_next_esp32_job(&self, device_id: &str) -> Result<Option<Esp32PrintJob>, ErpError> {
        let conn = self.conn_lock();
        let job: Option<Esp32PrintJob> = conn
            .query_row(
                "SELECT job_id, device_id, order_no, copies, escp_base64, plain_preview, status, created_at
                 FROM esp32_print_jobs
                 WHERE device_id = ?1 AND status = 'QUEUED'
                 ORDER BY created_at ASC LIMIT 1",
                params![device_id],
                |r| {
                    Ok(Esp32PrintJob {
                        job_id: r.get(0)?,
                        device_id: r.get(1)?,
                        order_no: r.get(2)?,
                        copies: r.get(3)?,
                        escp_base64: r.get(4)?,
                        plain_preview: r.get(5)?,
                        status: r.get(6)?,
                        created_at: r.get(7)?,
                    })
                },
            )
            .optional()?;
        if let Some(ref j) = job {
            conn.execute(
                "UPDATE esp32_print_jobs SET status = 'DISPATCHED' WHERE job_id = ?1",
                params![j.job_id],
            )?;
        }
        Ok(job)
    }

    pub fn ack_esp32_job(&self, job_id: &str, ok: bool) -> Result<(), ErpError> {
        let conn = self.conn_lock();
        let status = if ok { "PRINTED" } else { "FAILED" };
        conn.execute(
            "UPDATE esp32_print_jobs SET status = ?1 WHERE job_id = ?2",
            params![status, job_id],
        )?;
        Ok(())
    }

    pub fn list_esp32_jobs(&self, limit: i64) -> Result<Vec<Esp32PrintJob>, ErpError> {
        let conn = self.conn_lock();
        let mut stmt = conn.prepare(
            "SELECT job_id, device_id, order_no, copies, escp_base64, plain_preview, status, created_at
             FROM esp32_print_jobs ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(Esp32PrintJob {
                job_id: r.get(0)?,
                device_id: r.get(1)?,
                order_no: r.get(2)?,
                copies: r.get(3)?,
                escp_base64: r.get(4)?,
                plain_preview: r.get(5)?,
                status: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}
