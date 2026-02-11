---
description: Tích hợp DroneID Detection vào Maia SDR (Rust Native)
---

# 🎯 Kế Hoạch Tích Hợp DroneID Detection vào Maia SDR

## 📋 Tổng Quan

Tích hợp chức năng phát hiện drone DJI (DroneID OcuSync 2.0) vào Maia SDR backend (Rust) để chạy trên ARM embedded system.

## 🏗️ Kiến Trúc Tích Hợp

```
┌─────────────────────────────────────────────────────────┐
│                    Maia SDR (Rust)                      │
├─────────────────────────────────────────────────────────┤
│                                                         │
│  ┌──────────────┐      ┌──────────────────┐           │
│  │   IQ Buffer  │─────▶│  DroneID Module  │           │
│  │  (existing)  │      │     (new)        │           │
│  └──────────────┘      └──────────────────┘           │
│                               │                         │
│                               ▼                         │
│                    ┌─────────────────────┐             │
│                    │  Signal Detection   │             │
│                    │  - Packet Detection │             │
│                    │  - ZC Sequence      │             │
│                    │  - OFDM Demod       │             │
│                    └─────────────────────┘             │
│                               │                         │
│                               ▼                         │
│                    ┌─────────────────────┐             │
│                    │   QPSK Decoder      │             │
│                    │   Turbo Decoder     │             │
│                    └─────────────────────┘             │
│                               │                         │
│                               ▼                         │
│                    ┌─────────────────────┐             │
│                    │  DroneID Parser     │             │
│                    │  - GPS coords       │             │
│                    │  - Serial number    │             │
│                    │  - Altitude/Speed   │             │
│                    └─────────────────────┘             │
│                               │                         │
│                               ▼                         │
│                    ┌─────────────────────┐             │
│                    │   WebSocket API     │             │
│                    │  (real-time stream) │             │
│                    └─────────────────────┘             │
└─────────────────────────────────────────────────────────┘
```

## 📝 Implementation Steps

### Phase 1: Phân Tích & Chuẩn Bị (1-2 ngày)

1. **Phân tích Python code của DroneSecurity**
   - Hiểu thuật toán packet detection
   - Hiểu OFDM demodulation
   - Hiểu QPSK decoding và turbo code
   - Hiểu DroneID packet structure

2. **Xác định Rust crates cần thiết**
   - `rustfft` - FFT operations
   - `num-complex` - Complex number operations
   - `ndarray` - Array operations (tương tự NumPy)
   - `serde` - Serialization cho DroneID packets
   - Có thể cần: `reed-solomon`, custom turbo decoder

3. **Thiết kế module structure**
   ```
   maia-httpd/src/
   ├── droneid/
   │   ├── mod.rs              # Module root
   │   ├── detector.rs         # Packet detection
   │   ├── packet.rs           # Packet processing
   │   ├── ofdm.rs            # OFDM demodulation
   │   ├── qpsk.rs            # QPSK decoder
   │   ├── turbo.rs           # Turbo decoder
   │   ├── zc_sequence.rs     # Zadoff-Chu sequences
   │   ├── parser.rs          # DroneID packet parser
   │   └── types.rs           # Data structures
   ```

### Phase 2: Core Implementation (3-5 ngày)

4. **Implement Zadoff-Chu Sequence Detection**
   - Port `zcsequence.py` sang Rust
   - Correlation-based detection

5. **Implement Packet Detection**
   - Port `SpectrumCapture.py` logic
   - Energy-based detection
   - CFO (Carrier Frequency Offset) estimation

6. **Implement OFDM Demodulation**
   - Port `Packet.py` logic
   - FFT-based symbol extraction
   - Time/frequency synchronization

7. **Implement QPSK Decoder**
   - Port `qpsk.py`
   - Symbol demapping
   - Phase correction

8. **Implement Turbo Decoder**
   - Đây là phần phức tạp nhất
   - Có thể dùng existing Rust crate hoặc port từ Python
   - Descrambling logic

9. **Implement DroneID Packet Parser**
   - Port `droneid_packet.py`
   - Parse GPS, serial number, altitude, etc.
   - CRC validation

### Phase 3: Integration vào Maia SDR (2-3 ngày)

10. **Tạo DroneID Service**
    - Tương tự như `audio_streamer.rs`
    - Subscribe vào IQ buffer
    - Process samples in background thread

11. **Tạo REST API Endpoints**
    - `POST /api/droneid/start` - Start detection
    - `POST /api/droneid/stop` - Stop detection
    - `GET /api/droneid/status` - Get status
    - `GET /api/droneid/config` - Get/set config

12. **Tạo WebSocket Stream**
    - Stream detected drone info real-time
    - Tương tự waterfall WebSocket

13. **Update Frontend**
    - Thêm DroneID panel vào UI
    - Hiển thị detected drones
    - Map view (nếu có)

### Phase 4: Testing & Optimization (2-3 ngày)

14. **Unit Tests**
    - Test từng component riêng lẻ
    - Dùng sample files từ DroneSecurity

15. **Integration Tests**
    - Test với real hardware
    - Test với recorded IQ samples

16. **Performance Optimization**
    - Profile code trên ARM
    - Optimize hot paths
    - Reduce memory allocations

17. **Documentation**
    - API documentation
    - User guide
    - Configuration guide

## 🔧 Technical Challenges & Solutions

### Challenge 1: Turbo Decoder
**Problem**: Python dùng `commpy` library, không có equivalent trực tiếp trong Rust

**Solutions**:
- Option A: Dùng FFI call Python code (không ideal cho ARM)
- Option B: Port turbo decoder sang Rust (recommended)
- Option C: Dùng existing Rust FEC library và adapt

### Challenge 2: NumPy Operations
**Problem**: Python code dùng NumPy extensively

**Solution**: Dùng `ndarray` crate - tương tự NumPy trong Rust

### Challenge 3: Performance trên ARM
**Problem**: ARM có ít resources hơn x86

**Solutions**:
- Dùng SIMD instructions (NEON trên ARM)
- Optimize FFT operations
- Reduce memory allocations
- Use fixed-point arithmetic where possible

### Challenge 4: Real-time Processing
**Problem**: Phải process samples real-time

**Solutions**:
- Multi-threaded processing
- Ring buffer cho IQ samples
- Adaptive processing (skip frames nếu CPU quá tải)

## 📦 Cargo Dependencies Cần Thêm

```toml
[dependencies]
# Existing dependencies...

# DroneID Detection
rustfft = "6.1"
num-complex = "0.4"
ndarray = "0.15"
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"

# Optional: FEC/Error correction
# reed-solomon = "0.2"
# fec = "0.1"
```

## 🎯 Milestones

- **Week 1**: Phase 1 + Phase 2 (items 4-6) - Basic detection working
- **Week 2**: Phase 2 (items 7-9) - Full decoding pipeline
- **Week 3**: Phase 3 - Integration vào Maia SDR
- **Week 4**: Phase 4 - Testing & optimization

## 📊 Success Criteria

1. ✅ Detect DJI drone packets từ IQ stream
2. ✅ Decode DroneID information (GPS, serial, etc.)
3. ✅ CRC validation success rate > 80%
4. ✅ Real-time processing trên ARM (< 100ms latency)
5. ✅ WebSocket stream drone info tới frontend
6. ✅ Memory usage < 50MB
7. ✅ CPU usage < 30% khi không có drone

## 🚀 Quick Start Commands

```bash
# 1. Analyze Python code
cd DroneSecurity
python3 -m venv .venv
source .venv/bin/activate
pip install -r requirements.txt
./src/droneid_receiver_offline.py -i samples/mini2_sm --debug

# 2. Create Rust module structure
cd ../maia-sdr/maia-httpd
mkdir -p src/droneid

# 3. Add dependencies to Cargo.toml
# (edit manually)

# 4. Build and test
cargo build --release
cargo test

# 5. Deploy to ARM device
# (use existing deployment script)
```

## 📚 References

- DroneSecurity Paper: https://www.ndss-symposium.org/wp-content/uploads/2023/02/ndss2023_f217_paper.pdf
- DJI OcuSync 2.0 Protocol Documentation
- Maia SDR Architecture: README_NEW_ARCHITECTURE.md

## ⚠️ Important Notes

1. **Frequency Range**: DJI DroneID hoạt động ở 2.4 GHz và 5.8 GHz
   - Cần configure Maia SDR để tune vào đúng frequency
   - Sample rate: 15.36 MHz hoặc 50 MHz (tùy bandwidth)

2. **Legal Considerations**: 
   - Chỉ dùng cho mục đích nghiên cứu/security
   - Tuân thủ luật địa phương về RF monitoring

3. **Hardware Requirements**:
   - ARM board phải đủ mạnh (ít nhất Cortex-A9 hoặc tốt hơn)
   - Ít nhất 512MB RAM
   - SDR phải support 2.4/5.8 GHz

---

**Next Steps**: Bắt đầu với Phase 1 - Phân tích Python code và thiết kế Rust modules
