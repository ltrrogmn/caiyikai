"""
春江进销存 · Python Agent Harness SDK（零第三方依赖）
支持：商品无损导入、幂等开单、红冲冲销、内嵌 ESP32 远程针打管理/轮询、在线更新检查、MCP 调用。
"""

from __future__ import annotations
import csv
import json
import uuid
import urllib.request
import urllib.error
from typing import Any, Dict, List, Optional


class ERPClient:
    def __init__(self, base_url: str = "http://127.0.0.1:8787", token: Optional[str] = None, timeout: int = 15):
        self.base_url = base_url.rstrip("/")
        self.token = token
        self.timeout = timeout

    def _request(self, method: str, path: str, payload: Any = None) -> Any:
        url = f"{self.base_url}{path}"
        headers = {"Content-Type": "application/json", "Accept": "application/json"}
        if self.token:
            headers["Authorization"] = f"Bearer {self.token}"
        data = json.dumps(payload, ensure_ascii=False).encode("utf-8") if payload is not None else None
        req = urllib.request.Request(url, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, timeout=self.timeout) as resp:
                if resp.status == 204:
                    return None
                raw = resp.read().decode("utf-8")
                return json.loads(raw) if raw else None
        except urllib.error.HTTPError as e:
            err_body = e.read().decode("utf-8", errors="replace")
            raise RuntimeError(f"ERP API 错误 {e.code}: {err_body}") from e

    def health(self) -> Dict[str, Any]:
        return self._request("GET", "/api/v1/health")

    def dashboard(self) -> Dict[str, Any]:
        return self._request("GET", "/api/v1/dashboard")

    def list_products(self) -> List[Dict[str, Any]]:
        return self._request("GET", "/api/v1/products").get("items", [])

    def batch_import_products(self, products: List[Dict[str, Any]]) -> Dict[str, Any]:
        return self._request("POST", "/api/v1/products/batch", products)

    def import_catalog_csv(self, csv_path: str) -> Dict[str, Any]:
        raw = open(csv_path, "rb").read()
        for enc in ("utf-8-sig", "gb18030"):
            try:
                text = raw.decode(enc)
                break
            except UnicodeDecodeError:
                continue
        else:
            text = raw.decode("utf-8", errors="replace")

        reader = csv.DictReader(text.splitlines())
        products = []
        for idx, row in enumerate(reader, 1):
            name = (row.get("商品名称") or row.get("name") or "").strip()
            if not name:
                continue
            sku = (row.get("货号") or row.get("SKU") or row.get("sku") or f"SKU-{idx:04d}").strip()
            products.append({
                "sku": sku,
                "name": name,
                "category": (row.get("分类") or row.get("category") or "年货").strip(),
                "unit": (row.get("单位") or row.get("unit") or "件").strip(),
                "wholesale_price": float(row.get("批发价") or row.get("wholesale_price") or 0),
                "retail_price": float(row.get("零售价") or row.get("retail_price") or 0),
                "stock": int(float(row.get("库存") or row.get("stock") or 0)),
                "main_image": row.get("主图") or row.get("main_image") or None,
                "detail_images": [],
                "updated_at": "",
            })
        return self.batch_import_products(products)

    def create_order(
        self,
        customer_name: str,
        items: List[Dict[str, Any]],
        price_tier: str = "wholesale",
        discount_rate: float = 1.0,
        round_off: float = 0.0,
        note: str = "",
        idempotency_key: Optional[str] = None,
    ) -> Dict[str, Any]:
        payload = {
            "idempotency_key": idempotency_key or str(uuid.uuid4()),
            "customer_name": customer_name,
            "price_tier": price_tier,
            "discount_rate": discount_rate,
            "round_off": round_off,
            "items": items,
            "note": note,
            "source": "python_agent",
        }
        return self._request("POST", "/api/v1/orders", payload)

    def void_order(self, order_no: str, reason: str, operator: str = "python_agent") -> Dict[str, Any]:
        return self._request("POST", f"/api/v1/orders/{order_no}/void", {"reason": reason, "operator": operator})

    # ----- 内嵌 ESP32 远程针式打印机管理 -----
    def list_esp32_devices(self) -> List[Dict[str, Any]]:
        return self._request("GET", "/api/v1/esp32/devices").get("devices", [])

    def register_esp32_device(
        self,
        device_id: str,
        name: str,
        mode: str = "CLOUD_POLL",
        lan_url: Optional[str] = None,
        copies: int = 3,
        auth_token: str = "cj-esp32-secret",
    ) -> Dict[str, Any]:
        return self._request("POST", "/api/v1/esp32/devices", {
            "device_id": device_id,
            "name": name,
            "mode": mode,
            "lan_url": lan_url,
            "auth_token": auth_token,
            "copies": copies,
            "status": "ONLINE",
            "last_heartbeat": None,
        })

    def print_esp32_dotmatrix(self, order_no: str, device_id: str = "ESP32-WAREHOUSE-01", copies: int = 3) -> Dict[str, Any]:
        return self._request("POST", f"/api/v1/esp32/print/{order_no}", {"device_id": device_id, "copies": copies})

    def esp32_poll_next(self, device_id: str = "ESP32-WAREHOUSE-01") -> Dict[str, Any]:
        return self._request("GET", f"/api/v1/esp32/poll/{device_id}")

    def esp32_ack(self, job_id: str, ok: bool = True) -> Dict[str, Any]:
        return self._request("POST", f"/api/v1/esp32/ack/{job_id}", {"ok": ok})

    # ----- 在线更新（OTA）预留接口 -----
    def check_update(self, target: str = "windows", arch: str = "x86_64", current_version: str = "1.0.0") -> Optional[Dict[str, Any]]:
        return self._request("GET", f"/api/v1/updates/{target}/{arch}/{current_version}")

    def trigger_backup(self) -> Dict[str, Any]:
        return self._request("POST", "/api/v1/backup/snapshot", {})

    def mcp_call(self, method: str, params: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        return self._request("POST", "/mcp", {"id": 1, "method": method, "params": params or {}})
