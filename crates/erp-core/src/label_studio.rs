use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabelElement {
    pub id: String,
    /// Element kind: "text" | "time" | "barcode" | "qrcode" | "image" | "rect" | "hline" | "vline" | "diag" | "table" | "icon"
    pub kind: String,
    pub text: String,
    pub x_mm: f64,
    pub y_mm: f64,
    pub w_mm: f64,
    pub h_mm: f64,
    #[serde(default = "default_font_size")]
    pub font_size: f64,
    #[serde(default)]
    pub bold: bool,
    #[serde(default = "default_border")]
    pub border_px: u32,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub rows: u32,
    #[serde(default)]
    pub cols: u32,
}

fn default_font_size() -> f64 { 12.0 }
fn default_border() -> u32 { 1 }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabelTemplate {
    pub id: String,
    pub name: String,
    pub width_mm: f64,
    pub height_mm: f64,
    #[serde(default = "default_columns")]
    pub columns: u32,
    #[serde(default)]
    pub col_gap_mm: f64,
    #[serde(default)]
    pub elements: Vec<LabelElement>,
    #[serde(default)]
    pub updated_at: String,
}

fn default_columns() -> u32 { 1 }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompileTsplRequest {
    pub template: LabelTemplate,
    #[serde(default = "default_dpi")]
    pub dpi: u32,
    #[serde(default = "default_copies")]
    pub copies: u32,
    #[serde(default)]
    pub vars: HashMap<String, String>,
}

fn default_dpi() -> u32 { 203 }
fn default_copies() -> u32 { 1 }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompileTsplResponse {
    pub app: String,
    pub vendor: String,
    pub dpi: u32,
    pub total_width_mm: f64,
    pub height_mm: f64,
    pub command_count: usize,
    pub tspl: String,
}

fn mm_to_dots(mm: f64, dpi: u32) -> i32 {
    ((mm * (dpi as f64)) / 25.4).round() as i32
}

fn expand_vars(input: &str, vars: &HashMap<String, String>) -> String {
    let mut out = input.to_string();
    let now_str = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    out = out.replace("{{now}}", &now_str);
    out = out.replace("{{date}}", &chrono::Local::now().format("%Y-%m-%d").to_string());
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{}}}}}", k), v);
    }
    out.replace('"', "'")
}

/// Pure Rust millimeter-to-TSPL compiler (supports multi-column labels, rects, lines, tables, barcodes, QR, text).
pub fn compile_template_to_tspl(req: &CompileTsplRequest) -> CompileTsplResponse {
    let tpl = &req.template;
    let dpi = if req.dpi == 300 { 300 } else { 203 };
    let cols = tpl.columns.max(1);
    let col_gap = tpl.col_gap_mm.max(0.0);
    let total_w = tpl.width_mm * (cols as f64) + col_gap * ((cols - 1) as f64);

    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("SIZE {:.1} mm, {:.1} mm", total_w, tpl.height_mm));
    lines.push("GAP 2 mm, 0 mm".to_string());
    lines.push("DIRECTION 1,0".to_string());
    lines.push("CLS".to_string());

    for col_idx in 0..cols {
        let x_offset_mm = (col_idx as f64) * (tpl.width_mm + col_gap);
        for el in &tpl.elements {
            let x = mm_to_dots(el.x_mm + x_offset_mm, dpi).max(0);
            let y = mm_to_dots(el.y_mm, dpi).max(0);
            let w = mm_to_dots(el.w_mm, dpi).max(4);
            let h = mm_to_dots(el.h_mm, dpi).max(4);
            let content = expand_vars(&el.text, &req.vars);

            match el.kind.as_str() {
                "text" | "time" | "icon" => {
                    let scale = if el.font_size >= 20.0 { 2 } else { 1 };
                    for (line_idx, seg) in content.split('\n').enumerate() {
                        let ly = y + (line_idx as i32) * mm_to_dots((el.font_size * 0.42).max(3.5), dpi);
                        lines.push(format!("TEXT {},{},\"TSS24.BF2\",0,{},{},\"{}\"", x, ly, scale, scale, seg));
                    }
                }
                "barcode" => {
                    lines.push(format!("BARCODE {},{},\"128\",{},1,0,2,2,\"{}\"", x, y, h.max(36), content));
                }
                "qrcode" => {
                    let cell = (w / 29).clamp(2, 8);
                    lines.push(format!("QRCODE {},{},M,{},A,0,\"{}\"", x, y, cell, content));
                }
                "rect" => {
                    let thick = el.border_px.clamp(1, 8);
                    lines.push(format!("BOX {},{},{},{},{}", x, y, x + w, y + h, thick));
                }
                "hline" => {
                    let thick = el.border_px.clamp(1, 8);
                    lines.push(format!("BAR {},{},{},{}", x, y, w, thick));
                }
                "vline" => {
                    let thick = el.border_px.clamp(1, 8);
                    lines.push(format!("BAR {},{},{},{}", x, y, thick, h));
                }
                "diag" => {
                    let thick = el.border_px.clamp(1, 8);
                    lines.push(format!("DIAGONAL {},{},{},{},{}", x, y, x + w, y + h, thick));
                }
                "table" => {
                    let r_cnt = el.rows.max(1);
                    let c_cnt = el.cols.max(1);
                    let thick = el.border_px.clamp(1, 4);
                    lines.push(format!("BOX {},{},{},{},{}", x, y, x + w, y + h, thick));
                    for r in 1..r_cnt {
                        let ry = y + (h * (r as i32)) / (r_cnt as i32);
                        lines.push(format!("BAR {},{},{},{}", x, ry, w, thick));
                    }
                    for c in 1..c_cnt {
                        let cx = x + (w * (c as i32)) / (c_cnt as i32);
                        lines.push(format!("BAR {},{},{},{}", cx, y, thick, h));
                    }
                }
                _ => {
                    lines.push(format!("; [{}] at ({},{}) {}x{}", el.kind, x, y, w, h));
                }
            }
        }
    }

    lines.push(format!("PRINT {},1", req.copies.max(1)));
    let command_count = lines.len();
    CompileTsplResponse {
        app: "财易开".to_string(),
        vendor: "威森科技".to_string(),
        dpi,
        total_width_mm: total_w,
        height_mm: tpl.height_mm,
        command_count,
        tspl: lines.join("\n"),
    }
}
