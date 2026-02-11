---
description: /imgtoascii [image_path]
type: "manual"
---

# Image to ASCII Table Conversion Workflow

Workflow này dùng để phân tích ảnh chụp bảng từ Word/Excel và chuyển đổi thành bảng ASCII art trong file .txt, đảm bảo giữ nguyên cấu trúc merged cells phức tạp.

**REMINDER**: Sử dụng model **Gemini 3 Pro** để đạt kết quả tốt nhất. Model này có khả năng phân tích ảnh và nhận diện cấu trúc bảng phức tạp chính xác hơn các model khác.

## Quy trình thực hiện

### Bước 1: Phân tích ảnh đầu vào

1. Sử dụng tool `view_file` để đọc file ảnh được cung cấp
2. Phân tích kỹ lưỡng cấu trúc bảng:
    - Đếm số lượng cột chính xác
    - Xác định các ô được merge (gộp) theo chiều ngang và dọc
    - Nhận diện các nhóm header có nhiều tầng (multi-level headers)
    - Ghi nhận độ rộng tương đối của từng cột

### Bước 2: Lập bản đồ cấu trúc bảng

1. Vẽ sơ đồ cấu trúc merged cells:

    ```
    Ví dụ structure map:
    Row 1: [Col1-4 merged: "Tháng năm"] [Col5: "Chức vụ"] [Col6-9 merged: "Ô nhập"]
    Row 2: [Col1: "Nhập ngũ"] [Col2: "LĐHĐ"] [Col3: "Tuyển"] [Col4: "Chuyên"]...
    ```

2. Xác định:
    - Header có bao nhiêu dòng (thường 3-5 dòng cho bảng phức tạp)
    - Cột nào có nội dung xuống dòng (multi-line cell content)
    - Alignment của từng cột (left, center, right)

### Bước 3: Tính toán độ rộng cột

1. Xác định độ rộng tối thiểu cho mỗi cột dựa trên:

    - Nội dung header dài nhất
    - Nội dung data dài nhất trong cột đó
    - Khoảng padding (thường 1-2 ký tự mỗi bên)

2. Công thức tính độ rộng nhóm merged:
    ```
    merged_width = sum(child_column_widths) + (number_of_children - 1)
    ```
    (Cộng thêm số ký tự `|` phân cách bên trong)

### Bước 4: Vẽ bảng ASCII

1. **Ký tự sử dụng:**

    - `+` : Điểm giao của đường kẻ
    - `-` : Đường kẻ ngang
    - `|` : Đường kẻ dọc
    - ` ` : Khoảng trống padding

2. **Cấu trúc cơ bản:**

    ```
    +-----+-----+-----+     <- Top border
    | Hdr | Hdr | Hdr |     <- Header row
    +-----+-----+-----+     <- Header separator
    | Data| Data| Data|     <- Data rows
    +-----+-----+-----+     <- Bottom border
    ```

3. **Xử lý merged cells trong header:**

    - Merged ngang: Bỏ ký tự `|` giữa các cột con, thay bằng space
    - Dòng tiếp theo dưới merged: Vẽ `+` và `-` để phân tách cột con

    ```
    |     Tháng năm (merged 4 cột)    |
    |----+----+----+----|             <- Sub-dividers
    |Col1|Col2|Col3|Col4|
    ```

4. **Xử lý multi-line cell content:**
    - Tách nội dung thành nhiều dòng
    - Các cột khác trong cùng row để trống ở dòng tiếp theo
    ```
    | NV Văn thư |  c110  |
    |   lưu trữ  |        |   <- Dòng 2, cột 2 để trống
    ```

### Bước 5: Căn chỉnh nội dung

1. **Center alignment (cho số, mã code):**

    ```python
    def center(text, width):
        pad = width - len(text)
        left = pad // 2
        right = pad - left
        return ' ' * left + text + ' ' * right
    ```

2. **Left alignment (cho text dài):**
    ```python
    def left_align(text, width):
        return text + ' ' * (width - len(text))
    ```

### Bước 6: Kiểm tra và sửa lỗi

1. Đảm bảo tất cả các dòng có cùng độ dài tổng
2. Kiểm tra các ký tự `|` thẳng hàng từ trên xuống dưới
3. Kiểm tra các ký tự `+` nằm đúng vị trí giao cắt

### Bước 7: Lưu file kết quả

1. Tạo file `.txt` với tên mô tả nội dung
2. Đặt encoding UTF-8 để hỗ trợ tiếng Việt
3. Thêm số trang ở cuối nếu có (căn phải)

## Lưu ý quan trọng

-   **Độ chính xác dữ liệu**: Đọc kỹ từng ô, đặc biệt với số và mã code
-   **Ký tự đặc biệt tiếng Việt**: Sử dụng đúng dấu (ă, â, ê, ô, ơ, ư, đ...)
-   **Merged cells phức tạp**: Vẽ sơ đồ trước khi code để tránh lệch
-   **Kiểm tra bằng mắt**: So sánh kết quả với ảnh gốc, đặc biệt phần header

## Ví dụ output

```
+---+---------------+------------+--------+----------------------------------------+
|   |               |            |        |                Tháng năm               |
|STT|   Họ và tên   |    Tên     |Năm sinh|----------+-------+-----------+---------|
|   |               |            |        |Nhập ngũ, | LĐHĐ  |   Tuyển   | Chuyên  |
|   |               |            |        |tuyển dụng|       |   CNVQP   | QNCN    |
+---+---------------+------------+--------+----------+-------+-----------+---------+
| 1 | Hà Thị        |   Thuyết   |  1970  |  3/1988  |       |   4/1992  | 01/2005 |
+---+---------------+------------+--------+----------+-------+-----------+---------+
```

## Troubleshooting

| Vấn đề          | Nguyên nhân                 | Giải pháp                                   |
| --------------- | --------------------------- | ------------------------------------------- |
| Header lệch cột | Độ rộng merged không khớp   | Tính lại: merged_w = sum(cols) + separators |
| Dữ liệu tràn ô  | Cột quá hẹp                 | Tăng độ rộng hoặc wrap text                 |
| Ký tự lạ        | Encoding sai                | Đảm bảo UTF-8                               |
| `+` không thẳng | Thiếu/thừa ký tự trong dòng | Đếm lại tổng ký tự mỗi dòng                 |