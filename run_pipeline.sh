#!/bin/bash
# 🚀 Quick Start Script - RF Data Collection & Training Pipeline

echo "========================================"
echo "🚀 RF Data Collection & Training Pipeline"
echo "========================================"

# Step 1: Thu thập dữ liệu từ phần cứng
echo ""
echo "📡 Bước 1: Thu thập dữ liệu RF từ ANTSDR"
echo "----------------------------------------"
read -p "Nhấn Enter để bắt đầu thu thập (hoặc Ctrl+C để bỏ)..."

# Thu thập dữ liệu drone (priority 1)
python3 collect_rf_data_improved.py \
    --device 192.168.1.10 \
    --priority 1 \
    --output drone_real_rf_dataset.hdf5

echo ""
echo "💡 Gợi ý: Nếu có drone thực, hãy để drone phát tín hiệu trong quá trình thu thập!"

# Step 2: Train model
echo ""
echo "🎓 Bước 2: Train model với dữ liệu thực"
echo "----------------------------------------"
read -p "Nhấn Enter để bắt đầu training..."

python3 train_real_rf_improved.py \
    --dataset drone_real_rf_dataset.hdf5 \
    --epochs 50 \
    --batch 128 \
    --output drone_classifier.h5

# Step 3: Đánh giá
echo ""
echo "📊 Bước 3: Đánh giá model"
echo "----------------------------------------"
python3 train_real_rf_improved.py \
    --dataset drone_real_rf_dataset.hdf5 \
    --model drone_classifier.h5 \
    --evaluate

# Step 4: Deploy
echo ""
echo "🚀 Bước 4: Deploy lên ANTSDR"
echo "----------------------------------------"
echo "Sau khi training hoàn tất, chạy các lệnh sau:"

echo ""
echo "# Copy model lên thiết bị:"
echo "scp drone_classifier.onnx root@192.168.1.10:/mnt/sd/"
echo ""
echo "# Hoặc nếu dùng model format khác, kiểm tra trong maia-httpd config"

echo ""
echo "========================================"
echo "✅ Pipeline hoàn tất!"
echo "========================================"