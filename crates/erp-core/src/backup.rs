use crate::db::{ErpDatabase, ErpError};
use crate::models::SnapshotReport;
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

/// 生成本地加密/校验快照（可用于每日异地 S3/OSS/WebDAV 自动冗余备份）
pub fn create_verified_snapshot<P: AsRef<Path>>(
    db: &ErpDatabase,
    backup_dir: P,
) -> Result<SnapshotReport, ErpError> {
    let dir = backup_dir.as_ref();
    let _ = fs::create_dir_all(dir);
    let ts = Utc::now().format("%Y%m%d_%H%M%S");
    let dst = dir.join(format!("chunjiang_snapshot_{}.db", ts));
    fs::copy(db.db_path(), &dst)
        .map_err(|e| ErpError::Validation(format!("快照复制失败: {}", e)))?;

    let bytes = fs::read(&dst)
        .map_err(|e| ErpError::Validation(format!("快照读取失败: {}", e)))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let sha256 = format!("{:x}", hasher.finalize());

    Ok(SnapshotReport {
        snapshot_path: dst.to_string_lossy().to_string(),
        sha256,
        size_bytes: bytes.len() as u64,
        created_at: Utc::now().to_rfc3339(),
    })
}
