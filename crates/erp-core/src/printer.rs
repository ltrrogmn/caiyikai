use crate::models::OrderRecord;
use serde::{Deserialize, Serialize};

/// 纯 Rust 硬件打印指令生成器（无第三方 GPL 驱动依赖）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Esp32DotMatrixJob {
    pub device_id: String,
    pub order_no: String,
    pub customer_name: String,
    pub lines: Vec<String>,
    pub total_amount: f64,
    pub copies: u8,
}

/// 生成蓝牙小票机 ESC/POS 原始字节流（58mm / 80mm 通用）
pub fn build_escpos_receipt(order: &OrderRecord, shop_name: &str) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();
    // ESC @ 初始化打印机
    buf.extend_from_slice(&[0x1B, 0x40]);
    // 居中对齐 + 倍高倍宽标题
    buf.extend_from_slice(&[0x1B, 0x61, 0x01, 0x1D, 0x21, 0x11]);
    buf.extend_from_slice(format!("{}\n", shop_name).as_bytes());
    // 恢复正常字体 + 左对齐
    buf.extend_from_slice(&[0x1D, 0x21, 0x00, 0x1B, 0x61, 0x00]);
    buf.extend_from_slice(format!("单号: {}\n", order.order_no).as_bytes());
    buf.extend_from_slice(format!("客户: {}\n", order.customer_name).as_bytes());
    buf.extend_from_slice("--------------------------------\n".as_bytes());
    for item in &order.items {
        buf.extend_from_slice(
            format!("{} x{}  {:.2}\n", item.name, item.qty, item.subtotal).as_bytes(),
        );
    }
    buf.extend_from_slice("--------------------------------\n".as_bytes());
    buf.extend_from_slice(format!("抹零优惠: -{:.2}\n", order.round_off).as_bytes());
    buf.extend_from_slice(format!("实收金额: RMB {:.2}\n\n\n", order.final_amount).as_bytes());
    // GS V 1 半切纸
    buf.extend_from_slice(&[0x1D, 0x56, 0x42, 0x00]);
    buf
}

/// 生成蓝牙标签机 TSPL 指令文本（适用于箱贴 / 价格标签）
pub fn build_tspl_label(sku: &str, name: &str, price: f64, unit: &str) -> String {
    format!(
        "SIZE 40 mm, 30 mm\r\nGAP 2 mm, 0 mm\r\nDIRECTION 1\r\nCLS\r\n         TEXT 20,20,\"TSS24.BF2\",0,1,1,\"{}\"\r\n         TEXT 20,65,\"TSS24.BF2\",0,2,2,\"RMB {:.2}/{}\"\r\n         BARCODE 20,130,\"128\",48,1,0,2,2,\"{}\"\r\n         PRINT 1,1\r\n",
        name, price, unit, sku
    )
}

/// 生成远程 ESP32 针式打印机三联送货单 JSON 载荷（经 MQTT / HTTP 推送至 ESP32）
pub fn build_esp32_dotmatrix_job(order: &OrderRecord, device_id: &str) -> Esp32DotMatrixJob {
    let mut lines = vec![
        format!("=== 送货单（三联针打） {} ===", order.order_no),
        format!("客户: {}    时间: {}", order.customer_name, &order.created_at[..19]),
        "品名                      数量     单价      小计".to_string(),
        "--------------------------------------------------".to_string(),
    ];
    for item in &order.items {
        lines.push(format!(
            "{:<20} {:>5}{}  {:>7.2}  {:>8.2}",
            item.name, item.qty, item.unit, item.unit_price, item.subtotal
        ));
    }
    lines.push("--------------------------------------------------".to_string());
    lines.push(format!("实收合计: RMB {:.2}", order.final_amount));
    Esp32DotMatrixJob {
        device_id: device_id.to_string(),
        order_no: order.order_no.clone(),
        customer_name: order.customer_name.clone(),
        lines,
        total_amount: order.final_amount,
        copies: 3,
    }
}
