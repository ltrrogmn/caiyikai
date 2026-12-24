/**
 * 春江进销存 · 仓库 ESP32 远程针式打印机固件（免公网 IP 云轮询版）
 * 接线：ESP32 UART2 (TX=GPIO17, RX=GPIO16) -> MAX3232/TTL转串口 -> 针式打印机串口
 * 工作原理：ESP32 连上仓库 Wi-Fi 后每 2 秒向云端/局域网 Rust 核心拉取 ESC/P 任务并直接打出三联送货单。
 */
#include <Arduino.h>
#include <WiFi.h>
#include <HTTPClient.h>
#include <ArduinoJson.h>
#include <mbedtls/base64.h>

// ====== 按你的仓库环境修改以下 4 项 ======
const char* WIFI_SSID     = "YOUR_WAREHOUSE_WIFI";
const char* WIFI_PASSWORD = "YOUR_WIFI_PASSWORD";
const char* ERP_API_BASE  = "http://your-cloud-server.example.com:8787";
const char* DEVICE_ID     = "ESP32-WAREHOUSE-01";
// =========================================

HardwareSerial PrinterSerial(2); // GPIO16=RX, GPIO17=TX

void sendAck(const String& jobId, bool ok) {
  HTTPClient http;
  String url = String(ERP_API_BASE) + "/api/v1/esp32/ack/" + jobId;
  http.begin(url);
  http.addHeader("Content-Type", "application/json");
  http.POST(ok ? "{\"ok\":true}" : "{\"ok\":false}");
  http.end();
}

void setup() {
  Serial.begin(115200);
  PrinterSerial.begin(9600, SERIAL_8N1, 16, 17);
  WiFi.begin(WIFI_SSID, WIFI_PASSWORD);
  Serial.print("正在连接仓库 Wi-Fi");
  while (WiFi.status() != WL_CONNECTED) {
    delay(500);
    Serial.print(".");
  }
  Serial.println("\nESP32 远程针打模组已上线: " + WiFi.localIP().toString());
}

void loop() {
  if (WiFi.status() == WL_CONNECTED) {
    HTTPClient http;
    String pollUrl = String(ERP_API_BASE) + "/api/v1/esp32/poll/" + DEVICE_ID;
    http.begin(pollUrl);
    int code = http.GET();
    if (code == 200) {
      String payload = http.getString();
      JsonDocument doc;
      if (!deserializeJson(doc, payload) && doc["has_job"].as<bool>()) {
        String jobId = doc["job"]["job_id"].as<String>();
        String b64   = doc["job"]["escp_base64"].as<String>();
        size_t outLen = 0;
        size_t maxLen = (b64.length() * 3) / 4 + 16;
        uint8_t* rawBuf = (uint8_t*)malloc(maxLen);
        if (rawBuf && mbedtls_base64_decode(rawBuf, maxLen, &outLen,
            (const unsigned char*)b64.c_str(), b64.length()) == 0) {
          PrinterSerial.write(rawBuf, outLen);
          PrinterSerial.flush();
          sendAck(jobId, true);
          Serial.println("三联针打完成: " + jobId);
        } else {
          sendAck(jobId, false);
        }
        if (rawBuf) free(rawBuf);
      }
    }
    http.end();
  }
  delay(2000);
}
