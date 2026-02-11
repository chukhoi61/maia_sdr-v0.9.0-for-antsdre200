# 🛰️ Maia SDR - Dual Web Interface

## 🚀 Quick Start

**Chạy cả 2 web interface cùng lúc:**
```bash
./RUN_BOTH_SERVERS.sh
```

Sau đó mở:
- **Rust Web**: http://localhost:8000
- **Node.js Web**: http://localhost:3000/advanced.html

---

## 📖 Documentation

| File | Description |
|------|-------------|
| **[START_HERE.md](START_HERE.md)** | 🎯 **BẮT ĐẦU TỪ ĐÂY** |
| **[PROJECT_OVERVIEW.md](PROJECT_OVERVIEW.md)** | 📊 **Tổng quan toàn bộ project** |
| [QUICK_REFERENCE_SWAP.md](QUICK_REFERENCE_SWAP.md) | ⚡ Quick reference: SD card & swap |
| [SD_CARD_SWAP_AUTO_MOUNT.md](SD_CARD_SWAP_AUTO_MOUNT.md) | 💾 Hướng dẫn chi tiết SD card swap |
| [IMPLEMENTATION_COMPLETE.md](IMPLEMENTATION_COMPLETE.md) | ✅ Tổng hợp những gì đã làm |
| [DUAL_WEB_GUIDE.md](DUAL_WEB_GUIDE.md) | 🌐 Hướng dẫn 2 web server |
| [QUICK_START_NEW_ARCH.md](QUICK_START_NEW_ARCH.md) | ⚡ Quick start Node.js |
| [README_NEW_ARCHITECTURE.md](README_NEW_ARCHITECTURE.md) | 🏗️ Architecture chi tiết |
| [NEW_ARCHITECTURE_SUMMARY.md](NEW_ARCHITECTURE_SUMMARY.md) | 📋 Implementation summary |

---

## 🎯 2 Web Interfaces

### 1. Rust Web (Port 8000) - Original
- Backend: Rust (maia-httpd)
- Frontend: Rust WASM
- Stable, production-ready

### 2. Node.js Web (Port 3000) - New
- Backend: Node.js + Express
- Frontend: HTML + Canvas + JavaScript
- Modern UI, easy to customize

**Both can run simultaneously!**

---

## 📁 Project Structure

```
.
├── maia-sdr/
│   ├── maia-httpd/          # Rust web (port 8000)
│   ├── maia-engine/         # Rust engine (port 8765)
│   └── maia-wasm/           # WASM frontend
│
├── nodejs-backend/          # Node.js web (port 3000)
│   ├── src/                 # Backend
│   └── public/              # Frontend
│
├── RUN_BOTH_SERVERS.sh      # Deploy script
└── *.md                     # Documentation
```

---

## ⚡ Commands

```bash
# Run both servers
./RUN_BOTH_SERVERS.sh

# Run Rust only
cd maia-sdr/maia-httpd && cargo run --release

# Run Node.js only
cd nodejs-backend && npm start
```

---

**📖 Read [START_HERE.md](START_HERE.md) for details!**
