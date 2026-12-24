"""自检脚本：验证 Python Agent SDK 全链路（订单、红冲、内嵌 ESP32 远程打印队列、OTA 更新、MCP）。"""
import json
import threading
import tempfile
from http.server import BaseHTTPRequestHandler, HTTPServer
from chunjiang_sdk import ERPClient

STATE = {"products": [], "orders": {}, "esp32_devices": [], "esp32_jobs": []}

class ContractHandler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def _send(self, code, obj=None):
        self.send_response(code)
        if obj is None:
            self.end_headers()
            return
        body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/api/v1/health":
            self._send(200, {"status": "ok", "engine": "chunjiang-erp-rust", "mcp_ready": True, "esp32_embedded": True})
        elif self.path == "/api/v1/products":
            self._send(200, {"count": len(STATE["products"]), "items": STATE["products"]})
        elif self.path == "/api/v1/esp32/devices":
            self._send(200, {"count": len(STATE["esp32_devices"]), "devices": STATE["esp32_devices"]})
        elif self.path.startswith("/api/v1/esp32/poll/"):
            job = STATE["esp32_jobs"].pop(0) if STATE["esp32_jobs"] else None
            self._send(200, {"has_job": job is not None, "job": job})
        elif self.path.startswith("/api/v1/updates/"):
            if self.path.endswith("/1.0.0"):
                self._send(204, None)
            else:
                self._send(200, {"version": "1.0.0", "url": "https://example.com/update.msi.zip", "signature": "sig"})
        else:
            self._send(404, {"error": "not_found"})

    def do_POST(self):
        n = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(n).decode("utf-8")) if n else {}
        if self.path == "/api/v1/products/batch":
            STATE["products"] = body
            self._send(200, {"imported": len(body)})
        elif self.path == "/api/v1/orders":
            idem = body["idempotency_key"]
            if idem in STATE["orders"]:
                self._send(200, STATE["orders"][idem])
                return
            rec = {"order_no": "CJ20261222-TEST", "idempotency_key": idem, "customer_name": body["customer_name"], "final_amount": 18000.0, "status": "ACTIVE"}
            STATE["orders"][idem] = rec
            self._send(200, rec)
        elif self.path.endswith("/void"):
            self._send(200, {"order_no": "CJ20261222-TEST-REV", "status": "VOID_REVERSAL", "final_amount": -18000.0})
        elif self.path == "/api/v1/esp32/devices":
            STATE["esp32_devices"].append(body)
            self._send(200, body)
        elif self.path.startswith("/api/v1/esp32/print/"):
            job = {"job_id": "JOB-001", "device_id": body.get("device_id"), "escp_base64": "G0A=", "status": "QUEUED"}
            STATE["esp32_jobs"].append(job)
            self._send(200, {"queued": True, "job": job})
        elif self.path.startswith("/api/v1/esp32/ack/"):
            self._send(200, {"acked": True, "ok": body.get("ok")})
        elif self.path == "/api/v1/backup/snapshot":
            self._send(200, {"snapshot_path": "chunjiang_snapshot.db", "sha256": "abc123"})
        elif self.path == "/mcp":
            self._send(200, {"jsonrpc": "2.0", "id": body["id"], "result": {"tools": [{"name": "erp_esp32_devices"}]}})
        else:
            self._send(404, {"error": "not_found"})

def main():
    srv = HTTPServer(("127.0.0.1", 0), ContractHandler)
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()

    client = ERPClient(f"http://127.0.0.1:{port}")
    h = client.health()
    assert h["mcp_ready"] is True and h["esp32_embedded"] is True

    with tempfile.NamedTemporaryFile("w", suffix=".csv", delete=False, encoding="utf-8-sig") as f:
        f.write("货号,商品名称,分类,单位,批发价,零售价,库存\nCL-180,1.8米黑粉春联,春联,副,12,18,620\n")
        csv_path = f.name
    assert client.import_catalog_csv(csv_path)["imported"] == 1

    o1 = client.create_order("佛山陈老板", [{"sku": "CL-180", "name": "1.8米黑粉春联", "unit": "副", "qty": 1500, "unit_price": 12.0, "subtotal": 18000.0}], idempotency_key="idem-18000")
    assert client.create_order("佛山陈老板", [{"sku": "CL-180", "name": "1.8米黑粉春联", "unit": "副", "qty": 1500, "unit_price": 12.0, "subtotal": 18000.0}], idempotency_key="idem-18000")["order_no"] == o1["order_no"]

    # ESP32 embedded device -> enqueue -> poll -> ack
    client.register_esp32_device("ESP32-WAREHOUSE-01", "仓库一号三联针打")
    assert len(client.list_esp32_devices()) == 1
    queued = client.print_esp32_dotmatrix(o1["order_no"], "ESP32-WAREHOUSE-01", copies=3)
    assert queued["queued"] is True
    polled = client.esp32_poll_next("ESP32-WAREHOUSE-01")
    assert polled["has_job"] is True and polled["job"]["job_id"] == "JOB-001"
    assert client.esp32_ack("JOB-001", ok=True)["acked"] is True

    # OTA Update check (current=1.0.0 -> None/204; old=0.9.0 -> update available)
    assert client.check_update("windows", "x86_64", "1.0.0") is None
    upd = client.check_update("windows", "x86_64", "0.9.0")
    assert upd is not None and upd["version"] == "1.0.0"

    assert client.void_order(o1["order_no"], "测试红冲")["status"] == "VOID_REVERSAL"
    assert "sha256" in client.trigger_backup()
    assert len(client.mcp_call("tools/list")["result"]["tools"]) >= 1

    srv.shutdown()
    print("PYTHON_SDK_V2_SELF_TEST_OK: all 11 ERP + ESP32 + OTA + MCP checks passed.")

if __name__ == "__main__":
    main()
